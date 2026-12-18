use std::{
    collections::HashSet,
    sync::{Arc, Mutex, OnceLock},
};

use core_env::DesktopEnv;
use stremio_core::{
    models::{
        addon_details::{AddonDetails, Selected as AddonDetailsSelected},
        catalog_with_filters::CatalogWithFilters,
        common::Loadable,
    },
    runtime::{
        Env, Runtime, RuntimeAction,
        msg::{Action, ActionCatalogWithFilters, ActionCtx, ActionLoad},
    },
    types::addon::Descriptor,
};
use url::Url;

use crate::{
    app_model::{AppModel, AppModelField},
    models::{
        Fingerprint, SyncFingerprint,
        pagination::{PaginationIdentity, PaginationScope, gate as pagination_gate},
        sync_fingerprint_changed,
    },
    navigation::{NavigationController, NavigationIntent},
    ui::{AddonDetailsSyncView, AddonItemView, UiEvent, UiHandle},
    ui_state::AppUiState,
};

static LAST_SYNC_STATE: OnceLock<Mutex<Option<SyncFingerprint>>> = OnceLock::new();
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddonInstallation {
    Installed,
    Available,
}

/// Whether an addon configuration page may be opened in the system
/// browser: HTTPS anywhere, or plain HTTP only on a loopback host
/// (locally served addons). This `url` version reports the IPv6
/// loopback host bracketed (`[::1]`), as in `is_embedded_url`.
fn is_trusted_configuration_url(url: &Url) -> bool {
    (url.scheme() == "https" && url.host_str().is_some())
        || (url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
}

/// Why a remote manifest fetch failed, with the user-facing message
/// the install paths have always shown for each case.
#[derive(Debug)]
pub(crate) enum FetchManifestError {
    InvalidUrl,
    UnsupportedScheme,
    FetchFailed(String),
}

impl std::fmt::Display for FetchManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUrl => write!(f, "Invalid URL format"),
            Self::UnsupportedScheme => {
                write!(f, "Invalid URL format: manifest URL must use http or https")
            }
            Self::FetchFailed(message) => write!(f, "Failed to fetch manifest: {message}"),
        }
    }
}

/// Fetches a remote manifest as an installable descriptor. Only
/// http(s) manifest URLs with a host may be fetched: `file:`,
/// `javascript:`, scheme-relative and hostless URLs must never reach
/// the fetcher, whatever the user pasted into the install dialog.
pub(crate) async fn fetch_manifest_descriptor(
    manifest_url: &str,
) -> Result<Descriptor, FetchManifestError> {
    let normalized = normalize_manifest_url(manifest_url);
    let url = match Url::parse(&normalized) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() => url,
        Ok(url) => {
            tracing::warn!(
                "Rejected manifest URL with unsupported scheme or no host: {}",
                core_env::sanitized_url_for_log(url.as_str())
            );
            return Err(FetchManifestError::UnsupportedScheme);
        }
        Err(error) => {
            tracing::warn!("Invalid manifest URL: {error}");
            return Err(FetchManifestError::InvalidUrl);
        }
    };
    let request = http::Request::get(url.as_str())
        .body(())
        .expect("request builder failed");
    match DesktopEnv::fetch::<(), stremio_core::types::addon::Manifest>(request).await {
        Ok(manifest) => Ok(Descriptor {
            manifest,
            transport_url: url,
            flags: stremio_core::types::addon::DescriptorFlags::default(),
        }),
        Err(error) => {
            tracing::error!("Failed to fetch manifest: {error}");
            Err(FetchManifestError::FetchFailed(error.to_string()))
        }
    }
}

fn normalize_manifest_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("stremio://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    }
}

fn hash_addon(
    fingerprint: &mut Fingerprint,
    descriptor: &Descriptor,
    installation: AddonInstallation,
) {
    fingerprint.bool(matches!(installation, AddonInstallation::Installed));
    fingerprint.str(&descriptor.manifest.id);
    fingerprint.str(&descriptor.manifest.name);
    fingerprint.u64(descriptor.manifest.version.major);
    fingerprint.u64(descriptor.manifest.version.minor);
    fingerprint.u64(descriptor.manifest.version.patch);
    fingerprint.str(descriptor.manifest.version.pre.as_str());
    fingerprint.str(descriptor.manifest.version.build.as_str());
    fingerprint.optional_str(descriptor.manifest.description.as_deref());
    fingerprint.optional_str(descriptor.manifest.logo.as_ref().map(Url::as_str));
    fingerprint.optional_str(descriptor.manifest.background.as_ref().map(Url::as_str));
    fingerprint.str(descriptor.transport_url.as_str());
    for addon_type in &descriptor.manifest.types {
        fingerprint.str(addon_type);
    }
    // Include the rest of the manifest surface the UI projects or
    // routes on: an installed add-on whose resources, catalogs, or
    // id prefixes changed under the same version must still refresh
    // the list instead of being fingerprinted as unchanged.
    for resource in &descriptor.manifest.resources {
        use stremio_core::types::addon::ManifestResource;
        match resource {
            ManifestResource::Short(name) => {
                fingerprint.str("short");
                fingerprint.str(name);
            }
            ManifestResource::Full {
                name,
                types,
                id_prefixes,
            } => {
                fingerprint.str("full");
                fingerprint.str(name);
                fingerprint.usize(types.as_ref().map_or(0, Vec::len));
                if let Some(types) = types {
                    for resource_type in types {
                        fingerprint.str(resource_type);
                    }
                }
                fingerprint.usize(id_prefixes.as_ref().map_or(0, Vec::len));
                if let Some(prefixes) = id_prefixes {
                    for prefix in prefixes {
                        fingerprint.str(prefix);
                    }
                }
            }
        }
    }
    fingerprint.usize(descriptor.manifest.id_prefixes.as_ref().map_or(0, Vec::len));
    if let Some(prefixes) = &descriptor.manifest.id_prefixes {
        for prefix in prefixes {
            fingerprint.str(prefix);
        }
    }
    for catalog in &descriptor.manifest.catalogs {
        fingerprint.str(&catalog.id);
        fingerprint.str(&catalog.r#type);
        fingerprint.optional_str(catalog.name.as_deref());
    }
    for catalog in &descriptor.manifest.addon_catalogs {
        fingerprint.str(&catalog.id);
        fingerprint.str(&catalog.r#type);
        fingerprint.optional_str(catalog.name.as_deref());
    }
    fingerprint.bool(descriptor.manifest.behavior_hints.configurable);
    fingerprint.bool(descriptor.manifest.behavior_hints.configuration_required);
    fingerprint.bool(descriptor.manifest.behavior_hints.adult);
    fingerprint.bool(descriptor.manifest.behavior_hints.p2p);
    fingerprint.bool(descriptor.flags.official);
    fingerprint.bool(descriptor.flags.protected);
}

fn addon_types_label(descriptor: &Descriptor) -> String {
    let types = &descriptor.manifest.types;
    match types.as_slice() {
        [] => "Other".to_owned(),
        [only] => title_case_type(only),
        many => {
            let labels = many
                .iter()
                .map(|value| title_case_type(value))
                .collect::<Vec<_>>();
            format!(
                "{} & {}",
                labels[..labels.len() - 1].join(", "),
                labels.last().expect("non-empty types")
            )
        }
    }
}

fn title_case_type(value: &str) -> String {
    match value {
        "movie" => "Movie".to_owned(),
        "series" => "Series".to_owned(),
        "channel" | "tv" => "TV Channel".to_owned(),
        "anime" => "Anime".to_owned(),
        other => {
            let mut result = other.to_owned();
            if let Some(first) = result.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            result
        }
    }
}

/// Derives the addon configuration page URL from its transport
/// (manifest) URL: the final `manifest.json` path segment is
/// replaced by `configure`, otherwise `configure` is appended as a
/// new final segment. A plain string replacement would also rewrite
/// `manifest.json` appearing in earlier segments or the query.
fn addon_configuration_url(transport_url: &Url) -> String {
    let mut url = transport_url.clone();
    if let Some(segments) = url.path_segments() {
        let mut segments: Vec<&str> = segments.collect();
        // Drop a trailing `manifest.json` (the manifest document
        // itself) or the empty segment of a trailing slash; the
        // configure page sits beside them in both cases.
        if let Some(last) = segments.last()
            && (*last == "manifest.json" || last.is_empty())
        {
            segments.pop();
        }
        segments.push("configure");
        let path = format!("/{}", segments.join("/"));
        url.set_path(&path);
    }
    url.to_string()
}

#[must_use]
pub fn project_addon(descriptor: &Descriptor, installation: AddonInstallation) -> AddonItemView {
    let supports = |kind: &str| {
        descriptor
            .manifest
            .types
            .iter()
            .any(|value| value.eq_ignore_ascii_case(kind))
    };
    AddonItemView {
        id: descriptor.manifest.id.clone(),
        name: descriptor.manifest.name.clone(),
        version: format!("v.{}", descriptor.manifest.version),
        description: descriptor.manifest.description.clone().unwrap_or_default(),
        logo_url: descriptor
            .manifest
            .logo
            .as_ref()
            .map(Url::to_string)
            .unwrap_or_default(),
        is_installed: matches!(installation, AddonInstallation::Installed),
        transport_url: descriptor.transport_url.to_string(),
        configuration_url: addon_configuration_url(&descriptor.transport_url),
        types_label: addon_types_label(descriptor),
        configurable: descriptor.manifest.behavior_hints.configurable,
        configuration_required: descriptor.manifest.behavior_hints.configuration_required,
        supports_movie: supports("movie"),
        supports_series: supports("series"),
        supports_anime: supports("anime"),
        supports_tv: supports("channel") || supports("tv"),
        background_url: descriptor
            .manifest
            .background
            .as_ref()
            .map(Url::to_string)
            .unwrap_or_default(),
        adult: descriptor.manifest.behavior_hints.adult,
        p2p: descriptor.manifest.behavior_hints.p2p,
        official: descriptor.flags.official,
        protected: descriptor.flags.protected,
    }
}

#[derive(Clone)]
pub struct AddonsController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: NavigationController,
    ui: UiHandle,
    ui_state: Arc<AppUiState>,
}

impl_opaque_debug!(AddonsController);

impl AddonsController {
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        navigation: NavigationController,
        ui: UiHandle,
        ui_state: Arc<AppUiState>,
    ) -> Self {
        Self {
            runtime,
            navigation,
            ui,
            ui_state,
        }
    }

    /// Whether the active profile may currently mutate add-ons.
    /// Upstream gates this on `addons_locked` and the profile's
    /// `can_manage_addons` permission; the UI mirrors the same flags
    /// via `UiEvent::AddonPermissionsUpdated`.
    fn mutations_allowed(&self) -> bool {
        Self::mutations_allowed_for(self.runtime.model().ok().as_deref())
    }

    /// Fail closed: when the model cannot be read (runtime gone), mutations
    /// are denied rather than permitted for a possibly locked profile.
    fn mutations_allowed_for(model: Option<&AppModel>) -> bool {
        model.is_some_and(|model| {
            crate::models::profiles_manager::can_mutate_addons(
                &crate::models::profiles_manager::project_snapshot(model),
            )
        })
    }

    /// Whether the identity a mutation was started under is still the
    /// live profile and still permitted to mutate add-ons. Install,
    /// uninstall, and upgrade all span async work (manifest fetches)
    /// during which a profile switch, logout, or login can install a
    /// different profile; dispatching then would mutate the incoming
    /// profile with an action meant for the outgoing one.
    fn dispatch_identity_current(
        runtime: &Runtime<DesktopEnv, AppModel>,
        expected_uid: &stremio_core::types::profile::UID,
    ) -> bool {
        runtime.model().is_ok_and(|model| {
            model.ctx.profile.uid() == *expected_uid && Self::mutations_allowed_for(Some(&model))
        })
    }

    fn current_uid(runtime: &Runtime<DesktopEnv, AppModel>) -> stremio_core::types::profile::UID {
        runtime
            .model()
            .ok()
            .and_then(|model| model.ctx.profile.uid())
    }

    pub fn load_next_page(&self) {
        let identity = self.runtime.model().ok().and_then(|model| {
            model
                .remote_addons
                .selectable
                .next_page
                .as_ref()
                .and_then(|next_page| {
                    PaginationIdentity::new(
                        PaginationScope::Addons,
                        model
                            .remote_addons
                            .selected
                            .as_ref()
                            .map(|selected| &selected.request),
                        &next_page.request,
                    )
                })
        });
        if pagination_gate().try_begin(identity) {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::RemoteAddons),
                action: Action::CatalogWithFilters(ActionCatalogWithFilters::LoadNextPage),
            });
        }
    }

    pub fn install_addon(&self, manifest_url: String) {
        if !self.mutations_allowed() {
            self.ui.emit(UiEvent::ErrorMessage(
                "This profile cannot manage add-ons.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::Loading(true));
        let expected_uid = Self::current_uid(&self.runtime);
        let rt = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        tokio::spawn(async move {
            match fetch_manifest_descriptor(&manifest_url).await {
                Ok(descriptor) => {
                    if !AddonsController::dispatch_identity_current(&rt, &expected_uid) {
                        ui.emit(UiEvent::Loading(false));
                        ui.emit(UiEvent::ErrorMessage(
                            "Your profile changed before the add-on could be installed. Please try again."
                                .to_owned(),
                        ));
                        return;
                    }
                    rt.dispatch(RuntimeAction {
                        field: None,
                        action: Action::Ctx(ActionCtx::InstallAddon(descriptor)),
                    });
                    // Clear the spinner on dispatch: if core
                    // rejects the install asynchronously (a
                    // duplicate, a configuration-required
                    // manifest), no profile change follows to
                    // clear it, and the error event reports
                    // the rejection separately.
                    ui.emit(UiEvent::Loading(false));
                }
                Err(error) => {
                    ui.emit(UiEvent::Loading(false));
                    ui.emit(UiEvent::ErrorMessage(error.to_string()));
                }
            }
        });
    }

    /// Whether the active account is the master account, which alone
    /// may install/uninstall add-ons across all profiles upstream.
    fn is_master_account(&self) -> bool {
        self.runtime.model().is_ok_and(|model| {
            crate::models::profiles_manager::project_snapshot(&model).is_master_account
        })
    }

    /// Installs an add-on for every profile on the master account
    /// (upstream `ActionCtx::InstallAddonAllProfiles`). Refused for
    /// sub-profiles and guests before any fetch happens.
    pub fn install_addon_all_profiles(&self, manifest_url: String) {
        if !self.mutations_allowed() {
            self.ui.emit(UiEvent::ErrorMessage(
                "This profile cannot manage add-ons.".to_owned(),
            ));
            return;
        }
        if !self.is_master_account() {
            self.ui.emit(UiEvent::ErrorMessage(
                "Only the master account can install add-ons for all profiles.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::Loading(true));
        let expected_uid = Self::current_uid(&self.runtime);
        let rt = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        tokio::spawn(async move {
            match fetch_manifest_descriptor(&manifest_url).await {
                Ok(descriptor) => {
                    if !AddonsController::dispatch_identity_current(&rt, &expected_uid) {
                        ui.emit(UiEvent::Loading(false));
                        ui.emit(UiEvent::ErrorMessage(
                            "Your profile changed before the add-on could be installed. Please try again."
                                .to_owned(),
                        ));
                        return;
                    }
                    rt.dispatch(RuntimeAction {
                        field: None,
                        action: Action::Ctx(ActionCtx::InstallAddonAllProfiles(descriptor)),
                    });
                    ui.emit(UiEvent::Loading(false));
                }
                Err(error) => {
                    ui.emit(UiEvent::Loading(false));
                    ui.emit(UiEvent::ErrorMessage(error.to_string()));
                }
            }
        });
    }

    /// Removes an add-on from every profile on the master account
    /// (upstream `ActionCtx::UninstallAddonAllProfiles`). The
    /// descriptor is taken from the active (master) profile's list,
    /// matching the transport URL.
    pub fn uninstall_addon_all_profiles(&self, transport_url: String) {
        if !self.mutations_allowed() {
            self.ui.emit(UiEvent::ErrorMessage(
                "This profile cannot manage add-ons.".to_owned(),
            ));
            return;
        }
        if !self.is_master_account() {
            self.ui.emit(UiEvent::ErrorMessage(
                "Only the master account can remove add-ons for all profiles.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::Loading(true));
        let expected_uid = Self::current_uid(&self.runtime);
        let rt = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        tokio::spawn(async move {
            let model = match rt.model() {
                Ok(model) => model,
                Err(error) => {
                    tracing::error!("Failed to read model for uninstall: {error}");
                    ui.emit(UiEvent::Loading(false));
                    ui.emit(UiEvent::ErrorMessage(
                        "Failed to remove add-on for all profiles.".to_owned(),
                    ));
                    return;
                }
            };
            if model.ctx.profile.uid() != expected_uid || !Self::mutations_allowed_for(Some(&model))
            {
                drop(model);
                ui.emit(UiEvent::Loading(false));
                ui.emit(UiEvent::ErrorMessage(
                    "Your profile changed before the add-on could be removed. Please try again."
                        .to_owned(),
                ));
                return;
            }
            let descriptor = Url::parse(&transport_url).ok().and_then(|url| {
                model
                    .ctx
                    .profile
                    .addons
                    .iter()
                    .find(|addon| addon.transport_url == url)
                    .cloned()
            });
            drop(model);
            if let Some(descriptor) = descriptor {
                rt.dispatch(RuntimeAction {
                    field: None,
                    action: Action::Ctx(ActionCtx::UninstallAddonAllProfiles(descriptor)),
                });
                ui.emit(UiEvent::Loading(false));
            } else {
                ui.emit(UiEvent::Loading(false));
                ui.emit(UiEvent::ErrorMessage("Add-on not found.".to_owned()));
            }
        });
    }

    pub fn uninstall_addon(&self, transport_url: String) {
        if !self.mutations_allowed() {
            self.ui.emit(UiEvent::ErrorMessage(
                "This profile cannot manage add-ons.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::Loading(true));
        let expected_uid = Self::current_uid(&self.runtime);
        let rt = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        tokio::spawn(async move {
            let model = match rt.model() {
                Ok(model) => model,
                Err(e) => {
                    tracing::error!("Failed to read model for uninstall: {e}");
                    ui.emit(UiEvent::Loading(false));
                    ui.emit(UiEvent::ErrorMessage(
                        "Failed to uninstall add-on.".to_owned(),
                    ));
                    return;
                }
            };
            if model.ctx.profile.uid() != expected_uid || !Self::mutations_allowed_for(Some(&model))
            {
                drop(model);
                ui.emit(UiEvent::Loading(false));
                ui.emit(UiEvent::ErrorMessage(
                    "Your profile changed before the add-on could be removed. Please try again."
                        .to_owned(),
                ));
                return;
            }
            if let Ok(url) = Url::parse(&transport_url)
                && let Some(descriptor) = model
                    .ctx
                    .profile
                    .addons
                    .iter()
                    .find(|a| a.transport_url == url)
            {
                let descriptor = descriptor.clone();
                drop(model);
                rt.dispatch(RuntimeAction {
                    field: None,
                    action: Action::Ctx(ActionCtx::UninstallAddon(descriptor)),
                });
                // Clear the spinner on dispatch (see `install_addon`):
                // a core-side rejection changes no profile state, so
                // nothing else would clear it.
                ui.emit(UiEvent::Loading(false));
            } else {
                ui.emit(UiEvent::Loading(false));
                ui.emit(UiEvent::ErrorMessage("Add-on not found.".to_owned()));
            }
        });
    }

    /// Fetches the current manifest for an installed addon and
    /// dispatches upstream `ActionCtx::UpgradeAddon`, which replaces
    /// the installed descriptor in place (position preserved) after
    /// re-checking lock, protection, and configuration-required
    /// rules. The installed descriptor's flags are preserved, the
    /// same way upstream's official-addon upgrade path does.
    pub fn upgrade_addon(&self, transport_url: String) {
        if !self.mutations_allowed() {
            self.ui.emit(UiEvent::ErrorMessage(
                "This profile cannot manage add-ons.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::Loading(true));
        let rt = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        let expected_uid = Self::current_uid(&self.runtime);
        tokio::spawn(async move {
            let normalized = normalize_manifest_url(&transport_url);
            let installed = match Url::parse(&normalized) {
                Ok(url) => match rt.model() {
                    Ok(model) => model
                        .ctx
                        .profile
                        .addons
                        .iter()
                        .find(|addon| addon.transport_url == url)
                        .cloned(),
                    Err(error) => {
                        tracing::error!("Failed to read model for upgrade: {error}");
                        ui.emit(UiEvent::Loading(false));
                        ui.emit(UiEvent::ErrorMessage(
                            "Failed to upgrade add-on.".to_owned(),
                        ));
                        return;
                    }
                },
                Err(_) => None,
            };
            let Some(installed) = installed else {
                ui.emit(UiEvent::Loading(false));
                ui.emit(UiEvent::ErrorMessage("Add-on not found.".to_owned()));
                return;
            };
            if !AddonsController::dispatch_identity_current(&rt, &expected_uid) {
                ui.emit(UiEvent::Loading(false));
                ui.emit(UiEvent::ErrorMessage(
                    "Your profile changed before the add-on could be updated. Please try again."
                        .to_owned(),
                ));
                return;
            }
            let request = http::Request::get(installed.transport_url.as_str())
                .body(())
                .expect("request builder failed");
            match DesktopEnv::fetch::<(), stremio_core::types::addon::Manifest>(request).await {
                Ok(manifest) => {
                    if !AddonsController::dispatch_identity_current(&rt, &expected_uid) {
                        ui.emit(UiEvent::Loading(false));
                        ui.emit(UiEvent::ErrorMessage(
                            "Your profile changed before the add-on could be updated. Please try again."
                                .to_owned(),
                        ));
                        return;
                    }
                    let descriptor = Descriptor {
                        manifest,
                        transport_url: installed.transport_url.clone(),
                        flags: installed.flags.clone(),
                    };
                    rt.dispatch(RuntimeAction {
                        field: None,
                        action: Action::Ctx(ActionCtx::UpgradeAddon(descriptor)),
                    });
                    ui.emit(UiEvent::Loading(false));
                }
                Err(error) => {
                    tracing::error!("Failed to fetch manifest for upgrade: {error}");
                    ui.emit(UiEvent::Loading(false));
                    ui.emit(UiEvent::ErrorMessage(format!(
                        "Failed to fetch manifest: {error:?}"
                    )));
                }
            }
        });
    }

    pub fn open_details(&self, transport_url: &str) {
        let normalized = normalize_manifest_url(transport_url);
        let Ok(transport_url) = Url::parse(&normalized) else {
            // The Qt preview path sets its loading state before calling
            // here, so a silent return would strand the dialog on
            // "Loading..." forever. Settle it with an error instead.
            self.ui
                .emit(UiEvent::AddonDetailsSynced(AddonDetailsSyncView {
                    loading: false,
                    error: "Invalid URL format".to_owned(),
                    addon: None,
                    configurable: false,
                    configuration_required: false,
                }));
            return;
        };
        self.ui_state.set_addon_details_open(true);
        self.ui
            .emit(UiEvent::AddonDetailsSynced(AddonDetailsSyncView {
                loading: true,
                error: String::new(),
                addon: None,
                configurable: false,
                configuration_required: false,
            }));
        let transition = self
            .navigation
            .dispatch(NavigationIntent::OpenAddonDetails {
                transport_url: transport_url.to_string(),
            });
        self.ui.emit(UiEvent::NavigationChanged(transition.after));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AddonDetails),
            action: Action::Load(ActionLoad::AddonDetails(AddonDetailsSelected {
                transport_url,
            })),
        });
    }

    pub fn close_details(&self) {
        self.ui_state.set_addon_details_open(false);
        let transition = self.navigation.dispatch(NavigationIntent::Back);
        self.ui.emit(UiEvent::NavigationChanged(transition.after));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AddonDetails),
            action: Action::Unload,
        });
    }

    pub fn configure_addon(configuration_url: &str) {
        let Ok(configuration_url) = Url::parse(configuration_url) else {
            tracing::warn!("refused invalid addon configuration URL");
            return;
        };
        if !is_trusted_configuration_url(&configuration_url) {
            tracing::warn!("refused untrusted addon configuration URL");
            return;
        }
        if let Err(error) = open::that(configuration_url.as_str()) {
            tracing::error!(%error, "failed to open addon configuration");
        }
    }

    pub fn share_addon(transport_url: &str) {
        match arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(transport_url.to_owned()))
        {
            Ok(()) => tracing::info!(
                url = %core_env::sanitized_url_for_log(transport_url),
                "addon link copied to clipboard"
            ),
            Err(error) => tracing::warn!(%error, "failed to copy addon link"),
        }
    }

    pub fn share_social(platform: &str, transport_url: &str) {
        let base = match platform {
            "facebook" => "https://www.facebook.com/sharer/sharer.php",
            "x" => "https://twitter.com/intent/tweet",
            "reddit" => "https://www.reddit.com/submit",
            _ => return,
        };
        let Ok(mut share_url) = Url::parse(base) else {
            return;
        };
        share_url
            .query_pairs_mut()
            .append_pair("url", transport_url);
        if let Err(error) = open::that(share_url.as_str()) {
            tracing::warn!(%error, %platform, "failed to open addon share URL");
        }
    }

    pub fn search_changed(&self, query: &str) {
        self.ui_state.set_addons_search_query(query.to_owned());
        let Ok(model) = self.runtime.model() else {
            return;
        };
        if let Some((has_next_page, items)) = build_sync(
            &model.remote_addons,
            &model.ctx.profile.addons,
            &self.ui_state.addons_search_query(),
        ) {
            self.ui.emit(UiEvent::AddonsSynced {
                has_next_page,
                items,
            });
        }
    }
}

#[tracing::instrument(skip_all)]
pub fn build_details_sync(details: &AddonDetails) -> AddonDetailsSyncView {
    let mut loading = details.selected.is_some();
    let mut error = String::new();
    let mut descriptor = details.local_addon.as_ref();

    if let Some(remote) = details.remote_addon.as_ref() {
        match &remote.content {
            Loadable::Loading => loading = true,
            Loadable::Ready(remote_descriptor) => {
                loading = false;
                descriptor = Some(remote_descriptor);
            }
            Loadable::Err(load_error) => {
                loading = false;
                if descriptor.is_none() {
                    error = format!("Failed to load addon manifest: {load_error:?}");
                }
            }
        }
    }

    let (addon, configurable, configuration_required) = if let Some(descriptor) = descriptor {
        let installation = if details.local_addon.is_some() {
            AddonInstallation::Installed
        } else {
            AddonInstallation::Available
        };
        (
            Some(project_addon(descriptor, installation)),
            descriptor.manifest.behavior_hints.configurable,
            descriptor.manifest.behavior_hints.configuration_required,
        )
    } else {
        (None, false, false)
    };

    AddonDetailsSyncView {
        loading,
        error,
        addon,
        configurable,
        configuration_required,
    }
}

#[tracing::instrument(skip_all)]
pub fn build_sync(
    remote_addons: &CatalogWithFilters<Descriptor>,
    installed: &[Descriptor],
    raw_query: &str,
) -> Option<(bool, Vec<AddonItemView>)> {
    let pagination_identity = remote_addons
        .selectable
        .next_page
        .as_ref()
        .and_then(|next_page| {
            PaginationIdentity::new(
                PaginationScope::Addons,
                remote_addons
                    .selected
                    .as_ref()
                    .map(|selected| &selected.request),
                &next_page.request,
            )
        });
    pagination_gate().observe(PaginationScope::Addons, pagination_identity);
    let has_next_page = pagination_identity.is_some();

    let query = raw_query.trim().to_lowercase();
    let mut fingerprint = Fingerprint::new();
    fingerprint.bool(has_next_page);
    fingerprint.str(&query);
    for addon in installed {
        hash_addon(&mut fingerprint, addon, AddonInstallation::Installed);
    }
    for page in &remote_addons.catalog {
        match &page.content {
            Some(Loadable::Ready(items)) => {
                fingerprint.u64(1);
                for addon in items {
                    hash_addon(&mut fingerprint, addon, AddonInstallation::Available);
                }
            }
            _ => fingerprint.u64(0),
        }
    }
    if !sync_fingerprint_changed(&LAST_SYNC_STATE, fingerprint.finish()) {
        return None;
    }

    let matches_query = |descriptor: &Descriptor| {
        query.is_empty()
            || descriptor.manifest.name.to_lowercase().contains(&query)
            || descriptor
                .manifest
                .description
                .as_deref()
                .unwrap_or_default()
                .to_lowercase()
                .contains(&query)
    };
    let estimated_count = installed.len()
        + remote_addons
            .catalog
            .iter()
            .filter_map(|page| match &page.content {
                Some(Loadable::Ready(items)) => Some(items.len()),
                _ => None,
            })
            .sum::<usize>();

    let mut items_out = Vec::with_capacity(estimated_count);
    let installed_urls = installed
        .iter()
        .map(|addon| addon.transport_url.as_str())
        .collect::<HashSet<_>>();

    for addon in installed {
        if matches_query(addon) {
            items_out.push(project_addon(addon, AddonInstallation::Installed));
        }
    }

    for page in &remote_addons.catalog {
        if let Some(Loadable::Ready(items)) = &page.content {
            for addon in items {
                if matches_query(addon) && !installed_urls.contains(addon.transport_url.as_str()) {
                    items_out.push(project_addon(addon, AddonInstallation::Available));
                }
            }
        }
    }

    Some((has_next_page, items_out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::UiSink;
    use std::sync::Mutex;
    use stremio_core::types::{content_settings::ContentSettingsBucket, profile::Profile};

    struct RecordingSink(Arc<Mutex<Vec<UiEvent>>>);

    impl UiSink for RecordingSink {
        fn send(&self, event: UiEvent) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        }

        fn quit(&self) {}
    }

    fn locked_profile() -> Profile {
        Profile {
            addons_locked: true,
            ..Profile::default()
        }
    }

    fn controller_with_profile(profile: Profile) -> (AddonsController, Arc<Mutex<Vec<UiEvent>>>) {
        let bucket = ContentSettingsBucket::new(profile.uid());
        let model = crate::app_model::test_model(profile, bucket);
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        // Keep the receiver open: dispatched actions emit events and the
        // runtime panics on a disconnected channel (event_loop test pattern).
        std::mem::forget(rx);
        let events = Arc::new(Mutex::new(Vec::new()));
        let controller = AddonsController::new(
            Arc::new(runtime),
            NavigationController::new(0),
            UiHandle::new(RecordingSink(Arc::clone(&events))),
            Arc::new(AppUiState::new()),
        );
        (controller, events)
    }

    fn recorded(events: &Arc<Mutex<Vec<UiEvent>>>) -> Vec<UiEvent> {
        events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[test]
    fn mutations_fail_closed_without_a_model_and_when_locked() {
        assert!(
            !AddonsController::mutations_allowed_for(None),
            "unreadable model must deny mutations (fail closed)"
        );
        let locked = crate::app_model::test_model(
            locked_profile(),
            ContentSettingsBucket::new(stremio_core::types::profile::Profile::default().uid()),
        );
        assert!(!AddonsController::mutations_allowed_for(Some(&locked)));
        let open = crate::app_model::test_model(
            Profile::default(),
            ContentSettingsBucket::new(Profile::default().uid()),
        );
        assert!(AddonsController::mutations_allowed_for(Some(&open)));
    }

    #[test]
    fn locked_profile_install_and_uninstall_emit_only_the_permission_error() {
        let (controller, events) = controller_with_profile(locked_profile());

        controller.install_addon("https://addon.example/manifest.json".to_owned());
        let snapshot = recorded(&events);
        assert_eq!(
            snapshot.len(),
            1,
            "install on a locked profile dispatches nothing and never shows loading: {snapshot:?}"
        );
        assert!(
            matches!(&snapshot[0], UiEvent::ErrorMessage(message) if message == "This profile cannot manage add-ons."),
            "only the permission error is emitted: {snapshot:?}"
        );

        controller.uninstall_addon("https://addon.example/manifest.json".to_owned());
        assert_eq!(
            recorded(&events).len(),
            2,
            "uninstall on a locked profile also stops at the permission error"
        );
    }

    #[tokio::test]
    async fn uninstall_unknown_addon_reports_error_and_clears_loading() {
        let (controller, events) = controller_with_profile(Profile::default());

        controller.uninstall_addon("https://unknown.example/manifest.json".to_owned());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let snapshot = recorded(&events);
            if snapshot.len() >= 3 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "uninstall of unknown add-on never settled: {snapshot:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let snapshot = recorded(&events);
        assert!(
            snapshot
                .iter()
                .any(|event| matches!(event, UiEvent::Loading(false))),
            "spinner must clear: {snapshot:?}"
        );
        assert!(
            snapshot
                .iter()
                .any(|event| matches!(event, UiEvent::ErrorMessage(_))),
            "unknown add-on must surface an error, not fail silently: {snapshot:?}"
        );
    }

    #[test]
    fn trusted_configuration_url_allows_https_and_loopback_http_only() {
        for (url, expected) in [
            ("https://addon.example/configure", true),
            ("https://127.0.0.1:11470/configure", true),
            ("http://localhost:8080/configure", true),
            ("http://127.0.0.1:8080/configure", true),
            ("http://[::1]:8080/configure", true),
            ("http://addon.example/configure", false),
            ("http://192.168.1.10:8080/configure", false),
            ("http://localhost.evil.example/configure", false),
            ("file:///etc/passwd", false),
            ("javascript:alert(1)", false),
        ] {
            let parsed = Url::parse(url).expect("test url parses");
            assert_eq!(
                is_trusted_configuration_url(&parsed),
                expected,
                "url: {url}"
            );
        }
    }

    #[test]
    fn configuration_url_is_derived_from_the_last_path_segment_only() {
        let url_of = |transport_url: &str| {
            let descriptor: Descriptor = serde_json::from_value(serde_json::json!({
                "transportUrl": transport_url,
                "manifest": {
                    "id": "fixture-addon",
                    "version": "0.0.1",
                    "name": "Fixture",
                    "types": ["movie"],
                    "resources": ["catalog"]
                }
            }))
            .expect("descriptor fixture");
            project_addon(&descriptor, AddonInstallation::Available).configuration_url
        };

        assert_eq!(
            url_of("https://addon.example/manifest.json"),
            "https://addon.example/configure"
        );
        assert_eq!(
            url_of("https://addon.example/api/manifest.json"),
            "https://addon.example/api/configure"
        );
        // `manifest.json` earlier in the path is not the manifest
        // document and must not be rewritten.
        assert_eq!(
            url_of("https://addon.example/manifest.json/nested"),
            "https://addon.example/manifest.json/nested/configure"
        );
        assert_eq!(
            url_of("https://addon.example/custom"),
            "https://addon.example/custom/configure"
        );
        assert_eq!(
            url_of("https://addon.example/"),
            "https://addon.example/configure"
        );
        assert_eq!(
            url_of("https://addon.example/manifest.json?token=secret"),
            "https://addon.example/configure?token=secret"
        );
    }

    #[test]
    fn addon_fingerprint_distinguishes_catalog_and_resource_changes() {
        let descriptor = |manifest: serde_json::Value| -> Descriptor {
            serde_json::from_value(serde_json::json!({
                "transportUrl": "https://addon.example/manifest.json",
                "manifest": manifest
            }))
            .expect("descriptor fixture")
        };
        let base_manifest = serde_json::json!({
            "id": "fixture-addon",
            "version": "0.0.1",
            "name": "Fixture",
            "types": ["movie"],
            "resources": ["catalog"],
            "catalogs": [{"id": "top", "type": "movie"}]
        });
        let fingerprint_of = |descriptor: &Descriptor| {
            let mut fingerprint = Fingerprint::new();
            hash_addon(&mut fingerprint, descriptor, AddonInstallation::Installed);
            fingerprint.finish()
        };

        let base = descriptor(base_manifest.clone());
        let base_fingerprint = fingerprint_of(&base);
        assert_eq!(
            fingerprint_of(&descriptor(base_manifest.clone())),
            base_fingerprint,
            "identical descriptors must fingerprint identically"
        );

        let mut catalog_changed = base_manifest.clone();
        catalog_changed["catalogs"] = serde_json::json!([{"id": "other", "type": "movie"}]);
        assert_ne!(
            fingerprint_of(&descriptor(catalog_changed)),
            base_fingerprint,
            "a catalog change under the same version must refresh the list"
        );

        let mut resource_changed = base_manifest;
        resource_changed["resources"] = serde_json::json!(["catalog", "stream"]);
        assert_ne!(
            fingerprint_of(&descriptor(resource_changed)),
            base_fingerprint,
            "a resource change under the same version must refresh the list"
        );
    }

    #[tokio::test]
    async fn install_rejects_non_http_manifest_urls_without_installing() {
        let (controller, events) = controller_with_profile(Profile::default());
        let installed_before: Vec<String> = controller
            .runtime
            .model()
            .expect("model")
            .ctx
            .profile
            .addons
            .iter()
            .map(|addon| addon.transport_url.to_string())
            .collect();

        for rejected in [
            "file:///tmp/evil/manifest.json",
            "javascript:alert(1)",
            "ftp://addon.example/manifest.json",
        ] {
            controller.install_addon(rejected.to_owned());
        }

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let snapshot = recorded(&events);
            let rejected_count = snapshot
                .iter()
                .filter(|event| {
                    matches!(event, UiEvent::ErrorMessage(message) if message.contains("must use http or https"))
                })
                .count();
            if rejected_count >= 3
                && snapshot
                    .iter()
                    .any(|event| matches!(event, UiEvent::Loading(false)))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "non-http(s) installs never rejected cleanly: {snapshot:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        let installed_after: Vec<String> = controller
            .runtime
            .model()
            .expect("model")
            .ctx
            .profile
            .addons
            .iter()
            .map(|addon| addon.transport_url.to_string())
            .collect();
        assert_eq!(
            installed_after, installed_before,
            "rejected manifest URLs must not install anything"
        );
    }

    #[tokio::test]
    async fn uninstall_success_removes_addon_and_clears_loading() {
        let profile = Profile {
            addons: vec![crate::models::fixture_addon(
                "https://addon.example/manifest.json",
                "Fixture",
                serde_json::json!([]),
            )],
            ..Profile::default()
        };
        let (controller, events) = controller_with_profile(profile);

        controller.uninstall_addon("https://addon.example/manifest.json".to_owned());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let remaining = controller
                .runtime
                .model()
                .expect("model")
                .ctx
                .profile
                .addons
                .len();
            if remaining == 0 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "installed add-on was not removed"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let snapshot = recorded(&events);
        assert!(
            snapshot
                .iter()
                .any(|event| matches!(event, UiEvent::Loading(true)))
                && snapshot
                    .iter()
                    .any(|event| matches!(event, UiEvent::Loading(false))),
            "a successful uninstall must clear the spinner it raised: {snapshot:?}"
        );
    }

    /// Serves one fixed HTTP response on IPv6 loopback (which the
    /// in-process transport does not intercept), like the settings
    /// streaming-server test double.
    fn start_manifest_server(status: u16, body: String) -> String {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("[::1]:0").expect("bind manifest server");
        let port = listener.local_addr().expect("server addr").port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let body = body.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let mut buffer = [0_u8; 4096];
                    let _ = stream.read(&mut buffer);
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });
        format!("http://[::1]:{port}/manifest.json")
    }

    fn served_manifest(version: &str, name: &str) -> String {
        serde_json::json!({
            "id": "fixture-addon",
            "version": version,
            "name": name,
            "types": ["movie"],
            "resources": ["catalog", "meta", "stream"],
            "catalogs": []
        })
        .to_string()
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "test fixture with a single binary flag"
    )]
    fn addon_at(transport_url: &str, version: &str, official: bool) -> Descriptor {
        serde_json::from_value(serde_json::json!({
            "transportUrl": transport_url,
            "flags": { "official": official },
            "manifest": {
                "id": "fixture-addon",
                "version": version,
                "name": "Fixture",
                "types": ["movie"],
                "resources": ["catalog", "meta", "stream"],
                "catalogs": []
            }
        }))
        .expect("addon fixture")
    }

    async fn wait_until(
        controller: &AddonsController,
        events: &Arc<Mutex<Vec<UiEvent>>>,
        description: &str,
        mut predicate: impl FnMut(&AppModel, &[UiEvent]) -> bool,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let snapshot = recorded(events);
            let satisfied = {
                let model = controller.runtime.model().expect("model readable");
                predicate(&model, &snapshot)
            };
            if satisfied {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {description}; events: {snapshot:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn install_from_served_manifest_installs_and_clears_loading() {
        let manifest_url = start_manifest_server(200, served_manifest("0.0.1", "Fixture"));
        let mut profile = Profile::default();
        profile.addons.clear();
        let (controller, events) = controller_with_profile(profile);

        controller.install_addon(manifest_url.clone());

        wait_until(
            &controller,
            &events,
            "served manifest to install",
            |model, _| {
                model
                    .ctx
                    .profile
                    .addons
                    .iter()
                    .any(|addon| addon.transport_url.as_str() == manifest_url)
            },
        )
        .await;
        assert!(
            recorded(&events)
                .iter()
                .any(|event| matches!(event, UiEvent::Loading(false))),
            "a dispatched install must clear the spinner: {:?}",
            recorded(&events)
        );
    }

    #[tokio::test]
    async fn upgrade_replaces_installed_manifest_in_place_preserving_flags() {
        let manifest_url = start_manifest_server(200, served_manifest("0.0.2", "Renamed"));
        let profile = Profile {
            addons: vec![
                crate::models::fixture_addon(
                    "https://other.example/manifest.json",
                    "Other",
                    serde_json::json!([]),
                ),
                addon_at(&manifest_url, "0.0.1", true),
            ],
            ..Profile::default()
        };
        let (controller, events) = controller_with_profile(profile);

        controller.upgrade_addon(manifest_url.clone());

        wait_until(&controller, &events, "upgrade to land", |model, _| {
            model
                .ctx
                .profile
                .addons
                .get(1)
                .is_some_and(|addon| addon.manifest.version.to_string() == "0.0.2")
        })
        .await;
        let model = controller.runtime.model().expect("model readable");
        let upgraded = &model.ctx.profile.addons[1];
        assert_eq!(upgraded.manifest.name, "Renamed");
        assert!(
            upgraded.flags.official,
            "the installed descriptor's flags must survive an upgrade"
        );
        assert_eq!(
            model.ctx.profile.addons[0].transport_url.as_str(),
            "https://other.example/manifest.json",
            "the upgrade must replace in place, not append or reorder"
        );
        assert_eq!(model.ctx.profile.addons.len(), 2);
    }

    #[tokio::test]
    async fn upgrade_fetch_failure_keeps_installed_addon_and_clears_loading() {
        // A 200 whose body is not a manifest: the fetch must surface
        // an error and leave the installed descriptor untouched.
        let manifest_url = start_manifest_server(200, "{\"not\":\"a manifest\"}".to_owned());
        let profile = Profile {
            addons: vec![addon_at(&manifest_url, "0.0.1", false)],
            ..Profile::default()
        };
        let (controller, events) = controller_with_profile(profile);

        controller.upgrade_addon(manifest_url.clone());

        wait_until(
            &controller,
            &events,
            "upgrade fetch failure to surface",
            |_, snapshot| {
                snapshot.iter().any(|event| {
                    matches!(event, UiEvent::ErrorMessage(message) if message.contains("Failed to fetch manifest"))
                }) && snapshot
                    .iter()
                    .any(|event| matches!(event, UiEvent::Loading(false)))
            },
        )
        .await;
        let model = controller.runtime.model().expect("model readable");
        assert_eq!(
            model.ctx.profile.addons[0].manifest.version.to_string(),
            "0.0.1",
            "a failed upgrade fetch must not replace the installed manifest"
        );
    }

    #[tokio::test]
    async fn upgrade_unknown_and_locked_addons_are_refused_before_any_fetch() {
        let (controller, events) = controller_with_profile(Profile::default());
        controller.upgrade_addon("https://unknown.example/manifest.json".to_owned());
        wait_until(
            &controller,
            &events,
            "unknown addon upgrade refusal",
            |_, snapshot| {
                snapshot.iter().any(|event| {
                    matches!(event, UiEvent::ErrorMessage(message) if message == "Add-on not found.")
                }) && snapshot
                    .iter()
                    .any(|event| matches!(event, UiEvent::Loading(false)))
            },
        )
        .await;

        let (controller, events) = controller_with_profile(locked_profile());
        controller.upgrade_addon("https://unknown.example/manifest.json".to_owned());
        let snapshot = recorded(&events);
        assert_eq!(
            snapshot.len(),
            1,
            "a locked profile upgrade dispatches nothing and never fetches: {snapshot:?}"
        );
        assert!(matches!(
            &snapshot[0],
            UiEvent::ErrorMessage(message) if message == "This profile cannot manage add-ons."
        ));
    }

    #[tokio::test]
    async fn uninstall_started_under_one_profile_does_not_apply_after_identity_change() {
        use stremio_core::{
            runtime::msg::{Action, ActionCtx},
            types::profile::{Auth, AuthKey, User},
        };

        let addon = crate::models::fixture_addon(
            "https://addon.example/manifest.json",
            "Addon",
            serde_json::json!([]),
        );
        let user: User = serde_json::from_value(serde_json::json!({
            "_id": "user-1",
            "email": "viewer@example.com",
            "lastModified": "2024-01-01T00:00:00Z",
            "dateRegistered": "2024-01-01T00:00:00Z",
            "gdpr_consent": {"tos": true, "privacy": true, "marketing": false}
        }))
        .expect("user fixture");
        let mut profile = Profile {
            auth: Some(Auth {
                key: AuthKey("key".to_owned()),
                user,
            }),
            ..Profile::default()
        };
        profile.addons = vec![addon.clone()];
        let bucket = ContentSettingsBucket::new(profile.uid());
        let model = crate::app_model::test_model(profile, bucket);
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);
        let events = Arc::new(Mutex::new(Vec::new()));
        let controller = AddonsController::new(
            Arc::clone(&runtime),
            NavigationController::new(0),
            UiHandle::new(RecordingSink(Arc::clone(&events))),
            Arc::new(AppUiState::new()),
        );

        controller.uninstall_addon(addon.transport_url.to_string());

        // The identity changes before the spawned uninstall task runs
        // (current-thread runtime: queued until the test awaits), and
        // the guest profile ends up carrying the same add-on. The
        // uninstall was requested under the signed-in account, so it
        // must not remove the guest session's copy.
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Logout),
        });
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::InstallAddon(addon.clone())),
        });
        assert!(
            runtime
                .model()
                .expect("model readable")
                .ctx
                .profile
                .addons
                .iter()
                .any(|installed| installed.transport_url == addon.transport_url),
            "fixture installs under the guest profile before the spawned task runs"
        );

        tokio::time::sleep(std::time::Duration::from_millis(300)).await;

        let guest_addons = runtime
            .model()
            .expect("model readable")
            .ctx
            .profile
            .addons
            .clone();
        assert!(
            guest_addons
                .iter()
                .any(|installed| installed.transport_url == addon.transport_url),
            "the uninstall requested under the previous identity must not remove the guest add-on"
        );
    }

    #[test]
    fn open_details_with_unparsable_url_settles_loading_with_an_error() {
        let (controller, events) = controller_with_profile(Profile::default());

        controller.open_details("not a url");

        let snapshot = recorded(&events);
        assert_eq!(
            snapshot.len(),
            1,
            "an unparsable details URL must settle the preview exactly once: {snapshot:?}"
        );
        assert!(
            matches!(
                &snapshot[0],
                UiEvent::AddonDetailsSynced(view)
                    if !view.loading
                        && view.error == "Invalid URL format"
                        && view.addon.is_none()
            ),
            "the preview must clear loading and report the invalid URL: {snapshot:?}"
        );
    }
}
