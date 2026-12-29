use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use core_env::DesktopEnv;
use serde::Deserialize;
use stremio_core::{
    models::common::Loadable,
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionLink, ActionLoad},
    },
    types::{
        api::{AuthRequest, LinkAuthKey},
        profile::GDPRConsent,
    },
};
use tokio::time::{Duration, sleep};

use crate::{
    app_model::{AppModel, AppModelField},
    ui::{UiEvent, UiHandle},
    ui_state::AppUiState,
};

const STREMIO_URL: &str = "https://www.strem.io";
const MAX_SOCIAL_LOGIN_TRIES: usize = 25;

#[must_use]
pub fn is_valid_email(value: &str) -> bool {
    let value = value.trim();
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && !value.chars().any(char::is_whitespace)
}

#[derive(Deserialize)]
struct FacebookLoginResponse {
    user: FacebookLoginUser,
}

#[derive(Deserialize)]
struct FacebookLoginUser {
    email: String,
    #[serde(rename = "fbLoginToken")]
    login_token: String,
}

#[derive(Deserialize)]
struct AppleLoginResponse {
    user: AppleLoginUser,
}

#[derive(Deserialize)]
struct AppleLoginUser {
    token: String,
    sub: String,
    email: String,
    #[serde(default)]
    name: String,
}

/// Snapshot of the active profile's authentication state and avatar URL.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuthSnapshot {
    /// Whether the active profile has an authenticated Stremio account.
    pub authenticated: bool,
    /// Authenticated user email address, or empty when signed out.
    pub email: String,
    /// Uppercase fallback avatar letter derived from the email address.
    pub avatar_letter: String,
    /// Profile avatar URL when configured.
    pub avatar_url: Option<String>,
}

/// UI-agnostic controller for Stremio account login, registration, OAuth, and guest mode.
#[derive(Clone)]
pub struct AuthController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    ui: UiHandle,
    ui_state: Arc<AppUiState>,
    social_login_generation: Arc<AtomicUsize>,
    http_client: reqwest::Client,
}

impl_opaque_debug!(AuthController);

/// Extracts the ready link auth key from the model's link state. Loading,
/// errored, absent, and blank-key states all yield `None` so a stale or
/// failed read can never be submitted as a credential.
fn link_auth_key_from_model(model: &AppModel) -> Option<String> {
    match &model.auth_link.data {
        Some(Loadable::Ready(LinkAuthKey { auth_key })) if !auth_key.trim().is_empty() => {
            Some(auth_key.clone())
        }
        _ => None,
    }
}

impl AuthController {
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        ui: UiHandle,
        ui_state: Arc<AppUiState>,
    ) -> Self {
        Self {
            runtime,
            ui,
            ui_state,
            social_login_generation: Arc::new(AtomicUsize::new(0)),
            http_client: reqwest::Client::new(),
        }
    }

    /// Reads the current authentication state for initial UI sync.
    #[must_use]
    pub fn current_snapshot(&self) -> AuthSnapshot {
        // Authenticated tracks the presence of stored auth, not a non-empty
        // email: a malformed/empty email from the server must not make the
        // UI believe the session is signed out while core holds auth.
        let (authenticated, email, avatar_url) = self
            .runtime
            .model()
            .ok()
            .and_then(|model| {
                model
                    .ctx
                    .profile
                    .auth
                    .as_ref()
                    .map(|auth| (auth.user.email.clone(), auth.user.avatar.clone()))
            })
            .map_or((false, String::new(), None), |(email, avatar_url)| {
                (true, email, avatar_url)
            });
        let avatar_letter = email
            .chars()
            .next()
            .map(|ch| ch.to_uppercase().to_string())
            .unwrap_or_default();
        AuthSnapshot {
            authenticated,
            email,
            avatar_letter,
            avatar_url,
        }
    }

    pub fn submit_login(&self, email: &str, password: &str) {
        let email = email.trim();
        if !is_valid_email(email) {
            self.ui.emit(UiEvent::AuthError(
                "Please enter a valid email address".to_owned(),
            ));
            return;
        }
        if password.is_empty() {
            self.ui
                .emit(UiEvent::AuthError("Please enter your password".to_owned()));
            return;
        }
        let request = AuthRequest::Login {
            email: email.to_owned(),
            password: password.to_owned(),
            facebook: false,
        };
        // A sign-in completing while a cloud-profile operation (including a
        // profile switch, whose late upstream completion reinstalls a
        // profile unconditionally) is in flight would race a second
        // profile installation; refuse until the operation settles.
        if self.ui_state.profile_manager_operation_in_flight() {
            self.ui.emit(UiEvent::AuthError(
                "A profile operation is already in progress. Please try again in a moment."
                    .to_owned(),
            ));
            return;
        }
        if !self.ui_state.begin_auth(request.clone()) {
            self.ui.emit(UiEvent::AuthError(
                "A sign-in is already in progress or still finishing. Please wait before trying again."
                    .to_owned(),
            ));
            return;
        }
        self.ui_state.set_guest_mode(false);
        self.ui.emit(UiEvent::AuthLoading(true));
        let rt = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            rt.dispatch(RuntimeAction {
                field: None,
                action: Action::Ctx(ActionCtx::Authenticate(request)),
            });
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "these values are independent consent checkboxes in the registration form"
    )]
    pub fn submit_register(
        &self,
        email: &str,
        password: &str,
        tos: bool,
        privacy: bool,
        marketing: bool,
    ) {
        let email = email.trim();
        if !is_valid_email(email) {
            self.ui.emit(UiEvent::AuthError(
                "Please enter a valid email address".to_owned(),
            ));
            return;
        }
        if password.is_empty() {
            self.ui.emit(UiEvent::AuthError(
                "Please enter a valid password".to_owned(),
            ));
            return;
        }
        if !tos {
            self.ui.emit(UiEvent::AuthError(
                "You must accept the Terms and Conditions".to_owned(),
            ));
            return;
        }
        if !privacy {
            self.ui.emit(UiEvent::AuthError(
                "You must accept the Privacy Policy".to_owned(),
            ));
            return;
        }
        let request = AuthRequest::Register {
            email: email.to_owned(),
            password: password.to_owned(),
            gdpr_consent: GDPRConsent {
                tos,
                privacy,
                marketing,
                from: Some("desktop".to_owned()),
            },
        };
        if self.ui_state.profile_manager_operation_in_flight() {
            self.ui.emit(UiEvent::AuthError(
                "A profile operation is already in progress. Please try again in a moment."
                    .to_owned(),
            ));
            return;
        }
        if !self.ui_state.begin_auth(request.clone()) {
            self.ui.emit(UiEvent::AuthError(
                "A sign-in is already in progress or still finishing. Please wait before trying again."
                    .to_owned(),
            ));
            return;
        }
        self.ui_state.set_guest_mode(false);
        self.ui.emit(UiEvent::AuthLoading(true));
        let rt = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            rt.dispatch(RuntimeAction {
                field: None,
                action: Action::Ctx(ActionCtx::Authenticate(request)),
            });
        });
    }

    pub fn facebook_login(&self) {
        let attempt = self.social_login_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let state = uuid::Uuid::new_v4().simple().to_string();
        let login_url = format!("{STREMIO_URL}/login-fb/{state}");

        self.ui_state.set_guest_mode(false);
        let _ = self.ui_state.cancel_auth_attempt();
        self.ui.emit(UiEvent::AuthLoading(true));

        if let Err(error) = open::that(&login_url) {
            self.ui.emit(UiEvent::AuthLoading(false));
            self.ui.emit(UiEvent::AuthError(format!(
                "Could not open Facebook login: {error}"
            )));
            return;
        }

        let runtime = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        let ui_state = Arc::clone(&self.ui_state);
        let http_client = self.http_client.clone();
        let social_login_generation = Arc::clone(&self.social_login_generation);
        tokio::spawn(async move {
            let credentials_url = format!("{STREMIO_URL}/login-fb-get-acc/{state}");
            let mut last_status: Option<u16> = None;
            let mut decode_failures: u32 = 0;
            for _ in 0..MAX_SOCIAL_LOGIN_TRIES {
                sleep(Duration::from_secs(1)).await;
                if social_login_generation.load(Ordering::SeqCst) != attempt {
                    return;
                }

                let response = match http_client.get(&credentials_url).send().await {
                    Ok(response) if response.status().is_success() => response,
                    Ok(response) => {
                        last_status = Some(response.status().as_u16());
                        continue;
                    }
                    Err(error) => {
                        tracing::debug!(error = %error.without_url(), "Facebook login poll request failed");
                        continue;
                    }
                };
                let Ok(response) = response.json::<FacebookLoginResponse>().await else {
                    decode_failures += 1;
                    continue;
                };

                if social_login_generation
                    .compare_exchange(attempt, attempt + 1, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    return;
                }
                let request = AuthRequest::Login {
                    email: response.user.email,
                    password: response.user.login_token,
                    facebook: true,
                };
                if ui_state.profile_manager_operation_in_flight()
                    || !ui_state.begin_auth(request.clone())
                {
                    ui.emit(UiEvent::AuthLoading(false));
                    ui.emit(UiEvent::AuthError(
                        "A sign-in is already in progress or still finishing. Please wait before trying again."
                            .to_owned(),
                    ));
                    return;
                }
                runtime.dispatch(RuntimeAction {
                    field: None,
                    action: Action::Ctx(ActionCtx::Authenticate(request)),
                });
                return;
            }

            if social_login_generation.load(Ordering::SeqCst) == attempt {
                tracing::warn!(
                    provider = "facebook",
                    last_status = ?last_status,
                    decode_failures,
                    "social login polling exhausted retries without credentials"
                );
                ui.emit(UiEvent::AuthError(
                    "Failed to authenticate with Facebook. Please try again.".to_owned(),
                ));
            }
        });
    }

    pub fn apple_login(&self) {
        let attempt = self.social_login_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let state = uuid::Uuid::new_v4().simple().to_string();
        let login_url = format!("{STREMIO_URL}/login-apple/{state}");

        self.ui_state.set_guest_mode(false);
        let _ = self.ui_state.cancel_auth_attempt();
        self.ui.emit(UiEvent::AuthLoading(true));

        if let Err(error) = open::that(&login_url) {
            self.ui.emit(UiEvent::AuthLoading(false));
            self.ui.emit(UiEvent::AuthError(format!(
                "Could not open Apple login: {error}"
            )));
            return;
        }

        let runtime = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        let ui_state = Arc::clone(&self.ui_state);
        let http_client = self.http_client.clone();
        let social_login_generation = Arc::clone(&self.social_login_generation);
        tokio::spawn(async move {
            let credentials_url = format!("{STREMIO_URL}/login-apple-get-acc/{state}");
            let mut last_status: Option<u16> = None;
            let mut decode_failures: u32 = 0;
            for _ in 0..MAX_SOCIAL_LOGIN_TRIES {
                sleep(Duration::from_secs(2)).await;
                if social_login_generation.load(Ordering::SeqCst) != attempt {
                    return;
                }

                let response = match http_client.get(&credentials_url).send().await {
                    Ok(response) if response.status().is_success() => response,
                    Ok(response) => {
                        last_status = Some(response.status().as_u16());
                        continue;
                    }
                    Err(error) => {
                        tracing::debug!(error = %error.without_url(), "Apple login poll request failed");
                        continue;
                    }
                };
                let Ok(response) = response.json::<AppleLoginResponse>().await else {
                    decode_failures += 1;
                    continue;
                };

                if social_login_generation
                    .compare_exchange(attempt, attempt + 1, Ordering::SeqCst, Ordering::SeqCst)
                    .is_err()
                {
                    return;
                }
                let request = AuthRequest::Apple {
                    token: response.user.token,
                    sub: response.user.sub,
                    email: response.user.email,
                    name: response.user.name,
                };
                if ui_state.profile_manager_operation_in_flight()
                    || !ui_state.begin_auth(request.clone())
                {
                    ui.emit(UiEvent::AuthLoading(false));
                    ui.emit(UiEvent::AuthError(
                        "A sign-in is already in progress or still finishing. Please wait before trying again."
                            .to_owned(),
                    ));
                    return;
                }
                runtime.dispatch(RuntimeAction {
                    field: None,
                    action: Action::Ctx(ActionCtx::Authenticate(request)),
                });
                return;
            }

            if social_login_generation.load(Ordering::SeqCst) == attempt {
                tracing::warn!(
                    provider = "apple",
                    last_status = ?last_status,
                    decode_failures,
                    "social login polling exhausted retries without credentials"
                );
                ui.emit(UiEvent::AuthError(
                    "Failed to authenticate with Apple. Please try again.".to_owned(),
                ));
            }
        });
    }

    pub fn cancel_auth(&self) {
        self.social_login_generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.ui_state.cancel_auth_attempt();
        self.ui.emit(UiEvent::AuthLoading(false));
        self.ui.emit(UiEvent::Loading(false));
    }

    pub fn request_password_reset(email: &str) {
        let email = email.trim();
        if !is_valid_email(email) {
            tracing::warn!(
                email_domain = %core_env::email_domain_for_log(email),
                "ignored password reset for an invalid email address"
            );
            return;
        }
        let mut reset_url = match url::Url::parse(&format!("{STREMIO_URL}/reset-password/")) {
            Ok(url) => url,
            Err(error) => {
                tracing::error!(%error, "invalid Stremio password-reset base URL");
                return;
            }
        };
        if let Ok(mut path) = reset_url.path_segments_mut() {
            path.push(email);
        }
        if let Err(error) = open::that(reset_url.as_str()) {
            tracing::warn!(%error, "could not open the password-reset URL");
        }
    }

    pub fn logout(&self) {
        // Logging out while a profile switch is still in flight lets the
        // switch's late upstream completion reinstall the target profile
        // right after the logout cleared it (core's `ProfileSwitched`
        // install has no account guard). Refuse until it settles; a plain
        // profile-manager operation does not block logout (its completion
        // is discarded by core's auth-key guard, and logout is the escape
        // hatch that releases a stranded operation claim upstream).
        if self.ui_state.profile_switch_in_flight() {
            self.ui.emit(UiEvent::AuthError(
                "Wait for the profile switch to finish before signing out.".to_owned(),
            ));
            return;
        }
        self.social_login_generation.fetch_add(1, Ordering::SeqCst);
        // Drop any link-code credential held by the link model so the next
        // account/session cannot consume the outgoing account's link auth
        // key (the upstream link model has no profile-change arm).
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AuthLink),
            action: Action::Unload,
        });
        // The cancelled attempt's barrier stays held until the event loop
        // processes core's logout confirmation, so an identical retry
        // cannot be dispatched (and have its result discarded by core)
        // before the logout that invalidated the cancelled attempt. Core
        // does not abort the attempt's future on logout, so while an
        // attempt is still running the logout itself is deferred until
        // the attempt settles observably; dispatching it now would let
        // the old attempt's late result complete an identical retry.
        // Atomic cancel+register: a completion settling between a
        // separate cancel and registration would strand the deferred
        // flag and skip this logout entirely.
        let deferred = self.ui_state.cancel_auth_attempt_and_defer_logout();
        self.ui_state.set_guest_mode(false);
        if deferred {
            self.ui.emit(UiEvent::LoggedOut);
            return;
        }
        if self.ui_state.take_logout_dispatched_on_auth_settle() {
            // The attempt settled successfully in the meantime and
            // its handler already dispatched the logout.
            self.ui.emit(UiEvent::LoggedOut);
            return;
        }
        // Dispatch synchronously: runtime dispatch applies the action
        // inline, and callers that layer their own transition on the
        // logout (guest login) must observe `LoggedOut` before their
        // own completion, not after it.
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(ActionCtx::Logout),
        });
        self.ui.emit(UiEvent::LoggedOut);
    }

    pub fn guest_login(&self) {
        if self.ui_state.profile_switch_in_flight() {
            self.ui.emit(UiEvent::AuthError(
                "Wait for the profile switch to finish before continuing as guest.".to_owned(),
            ));
            return;
        }
        self.social_login_generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.ui_state.cancel_auth_attempt();
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AuthLink),
            action: Action::Unload,
        });
        // Guest mode only suppresses the auth projection; it does not
        // uninstall a signed-in account from core. Continuing as guest
        // from a signed-in session must therefore log the account out
        // first, or guest mutations would land in that account while
        // the UI believes it is browsing as a guest.
        let authenticated = self
            .runtime
            .model()
            .is_ok_and(|model| model.ctx.profile.auth.is_some());
        if authenticated {
            self.logout();
        }
        self.ui_state.set_guest_mode(true);
        self.ui.emit(UiEvent::GuestLogin);
    }

    /// Starts the upstream link-code flow (`Link` model): mints a fresh
    /// code and clears any previously read link data.
    pub fn begin_link_code(&self) {
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AuthLink),
            action: Action::Load(ActionLoad::Link),
        });
    }

    /// Reads the account data bound to the current link code, if the code
    /// has loaded. Upstream ignores the action until then.
    pub fn read_link_data(&self) {
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AuthLink),
            action: Action::Link(ActionLink::ReadData),
        });
    }

    /// Clears the link model (code and any read link auth key).
    pub fn cancel_link_code(&self) {
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::AuthLink),
            action: Action::Unload,
        });
    }

    /// The link auth key read for the current code, when ready. This is a
    /// credential: callers must not log it.
    #[must_use]
    pub fn link_auth_key(&self) -> Option<String> {
        self.runtime
            .model()
            .ok()
            .and_then(|model| link_auth_key_from_model(&model))
    }

    /// Authenticates with the auth key read from the current link code,
    /// mirroring the upstream web flow (`LoginWithToken`).
    pub fn authenticate_from_link_data(&self) {
        match self.link_auth_key() {
            Some(token) => self.authenticate_with_link_token(&token),
            None => self.ui.emit(UiEvent::AuthError(
                "The link code has not finished yet. Please try again in a moment.".to_owned(),
            )),
        }
    }

    /// Authenticates with a link auth key (`LoginWithToken`), under the
    /// same double-submit and profile-operation guards as email sign-in.
    /// The token is a credential and is never logged.
    pub fn authenticate_with_link_token(&self, token: &str) {
        let token = token.trim();
        if token.is_empty() {
            self.ui.emit(UiEvent::AuthError(
                "The link code has not finished yet. Please try again in a moment.".to_owned(),
            ));
            return;
        }
        if self.ui_state.profile_manager_operation_in_flight() {
            self.ui.emit(UiEvent::AuthError(
                "A profile operation is already in progress. Please try again in a moment."
                    .to_owned(),
            ));
            return;
        }
        let request = AuthRequest::LoginWithToken {
            token: token.to_owned(),
        };
        if !self.ui_state.begin_auth(request.clone()) {
            self.ui.emit(UiEvent::AuthError(
                "A sign-in is already in progress or still finishing. Please wait before trying again."
                    .to_owned(),
            ));
            return;
        }
        self.ui_state.set_guest_mode(false);
        self.ui.emit(UiEvent::AuthLoading(true));
        let rt = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            rt.dispatch(RuntimeAction {
                field: None,
                action: Action::Ctx(ActionCtx::Authenticate(request)),
            });
        });
    }

    pub fn delete_account(&self, password: &str) {
        if password.is_empty() {
            self.ui.emit(UiEvent::CoreError(
                "Please enter your password to delete your account".to_owned(),
            ));
            return;
        }
        // The same discard applies behind a pending or cancelled sign-in:
        // its late completion installs a different account, after which
        // core drops the delete result silently. Refuse until it settles.
        if self.ui_state.pending_auth_request().is_some() || self.ui_state.has_cancelled_auth() {
            self.ui.emit(UiEvent::CoreError(
                "Wait for sign-in to finish before deleting your account.".to_owned(),
            ));
            return;
        }
        if self.ui_state.profile_switch_in_flight() {
            self.ui.emit(UiEvent::CoreError(
                "Wait for the profile switch to finish before deleting your account.".to_owned(),
            ));
            return;
        }
        // Core discards a delete result whose captured auth key no longer
        // matches the installed profile (e.g. after a switch), emitting no
        // event at all — the loading state would never clear. Refuse while
        // a profile operation is in flight instead.
        if self.ui_state.profile_manager_operation_in_flight() {
            self.ui.emit(UiEvent::CoreError(
                "A profile operation is already in progress. Please try again in a moment."
                    .to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::Loading(true));
        let rt = Arc::clone(&self.runtime);
        let password = password.to_owned();
        tokio::spawn(async move {
            rt.dispatch(RuntimeAction {
                field: None,
                action: Action::Ctx(ActionCtx::DeleteAccount(
                    stremio_core::types::profile::Password(password),
                )),
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use core_env::DesktopEnv;
    use stremio_core::{
        models::{ctx::Ctx, streaming_server::StreamingServer},
        runtime::Runtime,
        types::{
            content_settings::ContentSettingsBucket, events::DismissedEventsBucket,
            library::LibraryBucket, notifications::NotificationsBucket, profile::Profile,
            search_history::SearchHistoryBucket, server_urls::ServerUrlsBucket,
            stream_presets::StreamPresetsBucket, streams::StreamsBucket,
        },
    };

    use super::{AuthController, is_valid_email};
    use crate::{
        app_model::AppModel,
        ui::{UiEvent, UiHandle, UiSink},
        ui_state::AppUiState,
    };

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

    struct AuthControllerFixture {
        controller: AuthController,
        events: Arc<Mutex<Vec<UiEvent>>>,
        ui_state: Arc<AppUiState>,
        _receiver: futures_channel::mpsc::Receiver<
            stremio_core::runtime::RuntimeEvent<DesktopEnv, AppModel>,
        >,
    }

    fn make_controller() -> AuthControllerFixture {
        make_controller_with_profile(Profile::default())
    }

    fn make_controller_with_profile(profile: Profile) -> AuthControllerFixture {
        let uid = profile.uid();
        let (streaming_server, _) = StreamingServer::new::<DesktopEnv>(&profile);
        let model = AppModel {
            ctx: Ctx::new(
                profile,
                LibraryBucket::new(uid.clone(), vec![]),
                StreamsBucket::new(uid.clone()),
                ContentSettingsBucket::new(uid.clone()),
                StreamPresetsBucket::new(uid.clone()),
                ServerUrlsBucket::new::<DesktopEnv>(uid.clone()),
                NotificationsBucket::new::<DesktopEnv>(uid.clone(), vec![]),
                SearchHistoryBucket::new(uid.clone()),
                DismissedEventsBucket::new(uid),
            ),
            auth_link: stremio_core::models::link::Link::default(),
            data_export: stremio_core::models::data_export::DataExport::default(),
            continue_watching_preview:
                stremio_core::models::continue_watching_preview::ContinueWatchingPreview::default(),
            board: stremio_core::models::catalogs_with_extra::CatalogsWithExtra::default(),
            board_catalogs: stremio_core::models::board_catalogs::BoardCatalogs::default(),
            discover: stremio_core::models::catalog_with_filters::CatalogWithFilters::default(),
            library: stremio_core::models::library_with_filters::LibraryWithFilters::default(),
            continue_watching:
                stremio_core::models::library_with_filters::LibraryWithFilters::default(),
            search: stremio_core::models::catalogs_with_extra::CatalogsWithExtra::default(),
            local_search: stremio_core::models::local_search::LocalSearch::default(),
            calendar: stremio_core::models::calendar::Calendar::default(),
            meta_details: stremio_core::models::meta_details::MetaDetails::default(),
            player: stremio_core::models::player::Player::default(),
            remote_addons: stremio_core::models::catalog_with_filters::CatalogWithFilters::default(
            ),
            addon_details: stremio_core::models::addon_details::AddonDetails::default(),
            streaming_server,
            downloads: stremio_core::models::downloads::Downloads::default(),
            profiles_manager: stremio_core::models::profiles_manager::ProfilesManager::default(),
        };
        let (runtime, receiver) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        let events = Arc::new(Mutex::new(Vec::new()));
        let ui = UiHandle::new(RecordingSink(Arc::clone(&events)));
        let ui_state = Arc::new(AppUiState::new());
        let controller = AuthController::new(Arc::new(runtime), ui, Arc::clone(&ui_state));
        AuthControllerFixture {
            controller,
            events,
            ui_state,
            _receiver: receiver,
        }
    }

    #[test]
    fn validates_email_shape_before_authentication() {
        assert!(is_valid_email("viewer@example.com"));
        assert!(is_valid_email("viewer@localhost"));
        assert!(!is_valid_email("viewer"));
        assert!(!is_valid_email("@example.com"));
        assert!(!is_valid_email("viewer @example.com"));
    }

    #[test]
    fn rejects_invalid_login_and_register_inputs_via_auth_error() {
        let AuthControllerFixture {
            controller, events, ..
        } = make_controller();
        controller.submit_login("invalid-email", "secret");
        controller.submit_login("viewer@example.com", "");
        controller.submit_register("viewer@example.com", "secret", false, true, false);
        controller.submit_register("viewer@example.com", "secret", true, false, false);

        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(recorded.len(), 4);
        assert!(
            recorded
                .iter()
                .all(|event| matches!(event, UiEvent::AuthError(_)))
        );
    }

    #[test]
    fn cancel_and_guest_update_guest_state() {
        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            ..
        } = make_controller();
        controller.cancel_auth();

        controller.guest_login();
        assert!(ui_state.guest_mode());

        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(matches!(recorded[0], UiEvent::AuthLoading(false)));
        assert!(matches!(recorded[1], UiEvent::Loading(false)));
        assert!(matches!(recorded[2], UiEvent::GuestLogin));
    }

    #[tokio::test]
    async fn pending_auth_is_bound_to_the_submitted_credentials() {
        use stremio_core::types::api::AuthRequest;

        let AuthControllerFixture {
            controller,
            ui_state,
            ..
        } = make_controller();
        controller.submit_login("viewer@example.com", "secret");

        let matching = AuthRequest::Login {
            email: "viewer@example.com".to_owned(),
            password: "secret".to_owned(),
            facebook: false,
        };
        assert_eq!(
            ui_state.take_auth_completion(&matching),
            crate::ui_state::AuthCompletion::Active
        );
        assert_eq!(
            ui_state.take_auth_completion(&matching),
            crate::ui_state::AuthCompletion::Stale
        );
    }

    #[tokio::test]
    async fn cancel_auth_invalidates_pending_completion() {
        use stremio_core::types::api::AuthRequest;

        let AuthControllerFixture {
            controller,
            ui_state,
            ..
        } = make_controller();
        controller.submit_login("viewer@example.com", "secret");
        controller.cancel_auth();

        let matching = AuthRequest::Login {
            email: "viewer@example.com".to_owned(),
            password: "secret".to_owned(),
            facebook: false,
        };
        assert_eq!(
            ui_state.take_auth_completion(&matching),
            crate::ui_state::AuthCompletion::Cancelled
        );
    }

    #[tokio::test]
    async fn logout_releases_cancelled_auth_for_a_later_sign_in() {
        use stremio_core::types::api::AuthRequest;

        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            _receiver,
        } = make_controller();
        controller.submit_login("viewer@example.com", "secret");
        controller.logout();

        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            loop {
                if events
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter()
                    .any(|event| matches!(event, UiEvent::LoggedOut))
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("logout action should finish");

        let matching = AuthRequest::Login {
            email: "viewer@example.com".to_owned(),
            password: "secret".to_owned(),
            facebook: false,
        };
        // Dispatching the logout alone does not release the barrier; the
        // event loop retires the cancelled attempt on core's logout
        // confirmation (simulated here), after which a retry may begin.
        assert!(ui_state.has_cancelled_auth());
        assert!(!ui_state.begin_auth(matching.clone()));
        ui_state.retire_cancelled_auth();
        assert!(!ui_state.has_cancelled_auth());
        assert!(ui_state.begin_auth(matching));
    }

    #[test]
    fn delete_account_rejects_empty_password() {
        let AuthControllerFixture {
            controller, events, ..
        } = make_controller();
        controller.delete_account("");

        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(recorded.len(), 1);
        assert!(matches!(recorded[0], UiEvent::CoreError(_)));
    }

    fn signed_in_profile(email: &str) -> Profile {
        let user: stremio_core::types::profile::User = serde_json::from_value(serde_json::json!({
            "_id": "user-1",
            "email": email,
            "lastModified": "2024-01-01T00:00:00Z",
            "dateRegistered": "2024-01-01T00:00:00Z",
            "gdpr_consent": {"tos": true, "privacy": true, "marketing": false}
        }))
        .expect("user fixture");
        Profile {
            auth: Some(stremio_core::types::profile::Auth {
                key: stremio_core::types::profile::AuthKey("key".to_owned()),
                user,
            }),
            ..Profile::default()
        }
    }

    #[test]
    fn snapshot_is_authenticated_from_stored_auth_even_with_empty_email() {
        let fixture = make_controller_with_profile(signed_in_profile(""));
        let snapshot = fixture.controller.current_snapshot();
        assert!(snapshot.authenticated, "stored auth is the authority");
        assert_eq!(snapshot.email, "");

        let guest = make_controller_with_profile(Profile::default());
        assert!(!guest.controller.current_snapshot().authenticated);
    }

    #[test]
    fn login_refused_while_profile_operation_in_flight() {
        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            ..
        } = make_controller();
        assert!(ui_state.begin_profile_manager_operation());
        controller.submit_login("viewer@example.com", "secret");
        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(recorded.len(), 1);
        assert!(
            matches!(&recorded[0], UiEvent::AuthError(message) if message.contains("profile operation")),
            "{recorded:?}"
        );
        assert!(ui_state.consume_profile_manager_operation());
    }

    #[test]
    fn logout_refused_while_profile_switch_in_flight() {
        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            ..
        } = make_controller_with_profile(signed_in_profile("viewer@example.com"));
        ui_state.mark_profile_switch_started();
        controller.logout();
        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            recorded
                .iter()
                .any(|event| matches!(event, UiEvent::AuthError(message) if message.contains("profile switch"))),
            "logout during a switch must be refused, got {recorded:?}"
        );
        assert!(
            !recorded
                .iter()
                .any(|event| matches!(event, UiEvent::LoggedOut)),
            "no logout may be reported while the switch can still reinstall a profile"
        );
    }

    #[test]
    fn link_auth_key_extraction_rejects_non_ready_states() {
        use stremio_core::{
            models::common::Loadable,
            types::api::{LinkAuthKey, LinkDataResponse},
        };

        let mut model =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::new(None));
        assert_eq!(super::link_auth_key_from_model(&model), None, "absent");

        model.auth_link.data = Some(Loadable::Loading);
        assert_eq!(super::link_auth_key_from_model(&model), None, "loading");

        model.auth_link.data = Some(Loadable::Err(
            stremio_core::models::link::LinkError::UnexpectedResponse("boom".to_owned()),
        ));
        assert_eq!(super::link_auth_key_from_model(&model), None, "errored");

        model.auth_link.data = Some(Loadable::Ready(LinkAuthKey {
            auth_key: "  ".to_owned(),
        }));
        assert_eq!(
            super::link_auth_key_from_model(&model),
            None,
            "blank key is not a credential"
        );

        model.auth_link.data = Some(Loadable::Ready(LinkAuthKey {
            auth_key: "link-key".to_owned(),
        }));
        assert_eq!(
            super::link_auth_key_from_model(&model),
            Some("link-key".to_owned())
        );
        // The untagged upstream response converts into the same shape.
        let response: LinkDataResponse =
            serde_json::from_value(serde_json::json!({"authKey": "wire-key"}))
                .expect("link data fixture");
        let converted =
            <LinkAuthKey as TryFrom<LinkDataResponse>>::try_from(response).expect("convert");
        assert_eq!(converted.auth_key, "wire-key");
    }

    #[tokio::test]
    async fn link_token_auth_rejects_empty_and_double_submit() {
        use stremio_core::types::api::AuthRequest;

        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            ..
        } = make_controller();
        controller.authenticate_with_link_token("   ");
        controller.authenticate_with_link_token("link-key");
        // Second submit while the first is pending: refused by begin_auth.
        controller.authenticate_with_link_token("link-key");
        assert_eq!(
            ui_state.pending_auth_request(),
            Some(AuthRequest::LoginWithToken {
                token: "link-key".to_owned(),
            })
        );

        let recorded: Vec<UiEvent> = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let errors = recorded
            .iter()
            .filter(|event| matches!(event, UiEvent::AuthError(_)))
            .count();
        assert_eq!(
            errors, 2,
            "empty token and double submit both error: {recorded:?}"
        );
    }

    #[test]
    fn authenticate_from_link_data_without_ready_key_errors() {
        let AuthControllerFixture {
            controller, events, ..
        } = make_controller();
        controller.authenticate_from_link_data();
        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            recorded
                .iter()
                .any(|event| matches!(event, UiEvent::AuthError(message) if message.contains("link code"))),
            "{recorded:?}"
        );
    }

    #[test]
    fn upstream_link_model_ignores_stale_code_results() {
        use stremio_core::{
            models::{common::Loadable, link::Link},
            runtime::{
                UpdateWithCtx,
                msg::{Internal, Msg},
            },
            types::api::{LinkAuthKey, LinkCodeResponse, LinkDataResponse},
        };

        let code_response = LinkCodeResponse {
            code: "current-code".to_owned(),
            link: "https://www.strem.io/link/current-code".to_owned(),
            qrcode: "qr".to_owned(),
        };
        let mut link: Link<LinkAuthKey> = Link {
            code: Some(Loadable::Ready(code_response)),
            data: Some(Loadable::Loading),
        };
        let ctx =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::new(None)).ctx;

        // A result minted for a previous code must not land in `data`.
        let _ = <Link<LinkAuthKey> as UpdateWithCtx<DesktopEnv>>::update(
            &mut link,
            &Msg::Internal(Internal::LinkDataResult(
                "stale-code".to_owned(),
                Ok(LinkDataResponse::AuthKey(LinkAuthKey {
                    auth_key: "stale-key".to_owned(),
                })),
            )),
            &ctx,
        );
        assert_eq!(link.data, Some(Loadable::Loading), "stale result ignored");

        // The current code's result lands and is extractable as a token.
        let _ = <Link<LinkAuthKey> as UpdateWithCtx<DesktopEnv>>::update(
            &mut link,
            &Msg::Internal(Internal::LinkDataResult(
                "current-code".to_owned(),
                Ok(LinkDataResponse::AuthKey(LinkAuthKey {
                    auth_key: "fresh-key".to_owned(),
                })),
            )),
            &ctx,
        );
        match &link.data {
            Some(Loadable::Ready(key)) => assert_eq!(key.auth_key, "fresh-key"),
            other => panic!("expected ready link data, got {other:?}"),
        }
    }

    #[test]
    fn upstream_data_export_ignores_foreign_key_and_clears_on_profile_change() {
        use stremio_core::{
            models::{common::Loadable, data_export::DataExport},
            runtime::{
                UpdateWithCtx,
                msg::{Internal, Msg},
            },
            types::{api::DataExportResponse, profile::AuthKey},
        };

        let my_key = AuthKey("my-key".to_owned());
        let mut export = DataExport {
            export_url: Some((my_key, Loadable::Loading)),
        };
        let signed_out_ctx =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::new(None)).ctx;

        // A completion for another account's key is ignored while loading.
        let _ = <DataExport as UpdateWithCtx<DesktopEnv>>::update(
            &mut export,
            &Msg::Internal(Internal::DataExportResult(
                AuthKey("other-key".to_owned()),
                Ok(DataExportResponse {
                    export_id: "someone-else".to_owned(),
                }),
            )),
            &signed_out_ctx,
        );
        assert_eq!(
            export.export_url,
            Some((AuthKey("my-key".to_owned()), Loadable::Loading))
        );

        // Profile change to a signed-out session clears the stale key.
        let _ = <DataExport as UpdateWithCtx<DesktopEnv>>::update(
            &mut export,
            &Msg::Internal(Internal::ProfileChanged),
            &signed_out_ctx,
        );
        assert_eq!(export.export_url, None);
    }

    #[tokio::test]
    async fn delete_account_refused_while_sign_in_pending_or_cancelled() {
        use stremio_core::types::api::AuthRequest;

        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            ..
        } = make_controller_with_profile(signed_in_profile("viewer@example.com"));
        let request = AuthRequest::Login {
            email: "viewer@example.com".to_owned(),
            password: "secret".to_owned(),
            facebook: false,
        };
        assert!(ui_state.begin_auth(request));

        // A delete dispatched behind a pending sign-in captures the
        // outgoing auth key upstream; when the account changes before
        // its result lands, core discards it with no event at all and
        // the loading state would never clear.
        controller.delete_account("secret");
        {
            let recorded = events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert!(
                recorded.iter().any(|event| matches!(
                    event,
                    UiEvent::CoreError(message) if message.contains("sign-in")
                )),
                "delete behind a pending sign-in must be refused: {recorded:?}"
            );
            assert!(
                !recorded
                    .iter()
                    .any(|event| matches!(event, UiEvent::Loading(true))),
                "no delete may start while a sign-in is pending: {recorded:?}"
            );
        }

        // A cancelled attempt still running in core races the delete the
        // same way.
        let _ = ui_state.cancel_auth_attempt();
        controller.delete_account("secret");
        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            recorded
                .iter()
                .filter(|event| matches!(event, UiEvent::CoreError(_)))
                .count()
                >= 2,
            "delete behind a cancelled sign-in must also be refused: {recorded:?}"
        );
        assert!(
            !recorded
                .iter()
                .any(|event| matches!(event, UiEvent::Loading(true))),
            "no delete may start while a cancelled sign-in is outstanding: {recorded:?}"
        );
    }

    #[tokio::test]
    async fn guest_login_while_signed_in_logs_the_account_out_of_core() {
        let AuthControllerFixture {
            controller,
            events,
            ui_state,
            _receiver,
        } = make_controller_with_profile(signed_in_profile("viewer@example.com"));
        assert!(controller.current_snapshot().authenticated);

        controller.guest_login();

        // The UI projection that suppresses auth while guest is set must
        // not paper over a still-installed signed-in account: guest
        // mutations would land in that account while the user believes
        // they are browsing as a guest.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if !controller.current_snapshot().authenticated {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "guest login left the signed-in account installed in core"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(ui_state.guest_mode());
        let recorded = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            recorded
                .iter()
                .any(|event| matches!(event, UiEvent::GuestLogin)),
            "guest login completion is reported: {recorded:?}"
        );
    }
}
