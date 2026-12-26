//! Upstream cloud-profile switching and management controller.
//!
//! All profile semantics (PIN verification, session keys, per-profile
//! settings archiving, CRUD) live in upstream `stremio-core`: this
//! module only dispatches actions and projects model state into
//! UI-agnostic snapshots. The quick-switch list is derived from
//! `ctx.profile.auth.user.premium_prefs.user_profiles`, matching
//! `derive_user_profiles_from_ctx` in stremio-core-web; the full
//! manage list (with per-profile add-ons/content settings) comes from
//! the upstream `ProfilesManager` model.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use chrono::{DateTime, Utc};
use core_env::DesktopEnv;
use sha2::{Digest, Sha256};
use stremio_core::{
    models::ctx::Ctx,
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionLoad, ActionProfilesManager, ImportAccountTarget},
    },
    types::{
        api::AuthRequest,
        profile::{Profile, Settings, User, UserId, UserProfile},
    },
};

use crate::{
    app_model::{AppModel, AppModelField},
    ui::{CloudProfileView, CloudProfilesSnapshot, UiEvent, UiHandle},
    ui_state::{AppUiState, ProfileManagerOperationKind},
};

/// How long a dispatched profile switch is treated as in flight for the
/// cross-controller guards in `auth` / `app_session`. A successful switch
/// clears the marker early via [`record_profile_activity`] (the event loop
/// records forced activity on `ProfileSwitched`); the timeout is only a
/// backstop for a switch whose completion was suppressed by an account
/// change, and it exceeds the worst-case upstream switch latency (two
/// sequential 15s HTTP requests in `switch_to_master_account`).
/// Serializes read-clone-dispatch sequences for whole-`Settings` writes
/// (`UpdateSettings` replaces the whole settings object upstream, so two
/// writers cloning from the same base would lose each other's fields).
fn settings_write_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

pub(crate) fn settings_write_guard() -> MutexGuard<'static, ()> {
    settings_write_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Normalized PIN for a switch attempt: surrounding whitespace is trimmed
/// (matching the create/update form mapping via [`optional_text`], so a PIN
/// set through the edit form verifies identically at switch time), and an
/// empty PIN means no PIN was supplied.
fn normalize_pin(pin: &str) -> Option<String> {
    let trimmed = pin.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Controller for switching between, and managing, upstream cloud profiles.
#[derive(Clone)]
pub struct ProfilesManagerController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    ui: UiHandle,
    ui_state: Arc<AppUiState>,
}

impl_opaque_debug!(ProfilesManagerController);

impl ProfilesManagerController {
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
        }
    }

    /// Opens the cloud profiles manager and asks upstream to load the
    /// full `ProfilesManager` state (per-profile add-ons and content
    /// settings) for the manage view. While idle-locked, the picker
    /// opens in lock mode only: the manage model is not loaded, so no
    /// management surface exists behind the lock screen.
    pub fn open_profiles_manager(&self) {
        // A settled switch (its manager-operation claim was consumed by the
        // event loop) no longer blocks cross-controller operations, even if
        // no forced activity recorded the settlement (failed switch).
        if !self.ui_state.profile_manager_operation_in_flight() {
            self.ui_state.clear_profile_switch_in_flight();
        }
        let locked = self.ui_state.profile_picker_locked();
        if !locked {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::ProfilesManager),
                action: Action::Load(ActionLoad::ProfilesManager(None)),
            });
        }
        self.ui_state.set_profile_picker_open(true);
        self.ui.emit(UiEvent::ProfilePickerState {
            open: true,
            locked,
            error: String::new(),
        });
    }

    /// Closes the cloud profiles manager, unloading the upstream model.
    /// Refused while idle-locked: the lock screen cannot be dismissed.
    /// An in-flight manager operation is deliberately not consumed
    /// here: closing the picker must not discard its claim (or a
    /// pending deletion's scope) before the cloud operation settles —
    /// the event loop still needs both to run the confirmed-deletion
    /// cleanup or surface the failure. The completion handlers simply
    /// have no picker left to ack when it arrives closed.
    pub fn close_profiles_manager(&self) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::Unload,
        });
        self.ui_state.set_profile_picker_open(false);
        self.ui.emit(UiEvent::ProfilePickerState {
            open: false,
            locked: false,
            error: String::new(),
        });
    }

    /// Engages the idle/manual profile lock when the account has more
    /// than one profile or any PIN-protected profile. Works even with
    /// the auto-lock timeout disabled (manual lock from the UI).
    pub fn lock_profile(&self) {
        if !lock_profile_idle(&self.runtime, &self.ui, &self.ui_state) {
            // Manual lock refused: surface why instead of silently doing
            // nothing (the free helper stays silent for cold-start callers).
            self.ui.emit(UiEvent::ProfileManagerError(
                "Profile lock needs more than one profile or a PIN-protected profile.".to_owned(),
            ));
        }
    }

    /// Records user activity for the idle lock, persisting it to
    /// `Settings::profile_lock_last_activity` (throttled unless forced).
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "force selects between throttled and immediate persistence"
    )]
    pub fn record_profile_activity(&self, now_ms: i64, force: bool) {
        record_profile_activity(&self.runtime, &self.ui_state, now_ms, force);
    }

    /// Changes the device-wide idle auto-lock timeout (master account
    /// only; upstream reverts the field for sub-profiles). Enabling a
    /// timeout stamps the current time as last activity so a stale
    /// timestamp never locks the user immediately.
    pub fn set_profile_lock_timeout(&self, timeout_ms: u32) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        // Hold the settings-write lock across clone+dispatch so a concurrent
        // activity write cannot clone the pre-change settings and overwrite
        // the new timeout (or vice versa); dispatch updates the model
        // synchronously upstream.
        let _write_guard = settings_write_guard();
        // Rebuild from the live clone if the identity moved between
        // clone and dispatch, so the timeout write cannot land the
        // outgoing profile's whole settings on the incoming one.
        let mut action = None;
        for _attempt in 0..3 {
            let built = self.runtime.model().ok().and_then(|model| {
                let auth = model.ctx.profile.auth.as_ref()?;
                if !auth.user.is_master_account() {
                    return None;
                }
                let mut settings = model.ctx.profile.settings.clone();
                let was_enabled = profile_lock_timeout_ms(&settings) > 0;
                settings.profile_lock_timeout = Some(timeout_ms);
                let stamp_now = !was_enabled && timeout_ms > 0;
                if stamp_now {
                    settings.profile_lock_last_activity = Some(Utc::now());
                }
                Some((settings, stamp_now, model.ctx.profile.uid()))
            });
            let Some((settings, stamp_now, base_uid)) = built else {
                if let Err(error) = self.runtime.model() {
                    tracing::warn!(error = %error, "profile model unavailable; profile-lock timeout not applied");
                }
                break;
            };
            if self
                .runtime
                .model()
                .is_ok_and(|model| model.ctx.profile.uid() == base_uid)
            {
                action = Some((settings, stamp_now));
                break;
            }
        }
        let Some((settings, stamp_now)) = action else {
            if self
                .runtime
                .model()
                .is_ok_and(|model| model.ctx.profile.auth.is_some())
            {
                self.ui.emit(UiEvent::ProfileManagerError(
                    "Only the master account can change auto-lock.".to_owned(),
                ));
            }
            return;
        };
        if stamp_now {
            let now = now_ms();
            self.ui_state.note_profile_activity(now);
            self.ui_state.note_profile_lock_persisted(now);
        }
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
        });
    }

    /// Switches the active cloud profile. An empty `profile_id`, or
    /// the master account's own id, switches back to the master
    /// account; an empty `pin` means no PIN was supplied. A wrong PIN
    /// surfaces as an `Event::Error` for `Event::ProfileSwitched` in
    /// the event loop, which keeps the picker open with the error.
    pub fn switch_profile(&self, profile_id: &str, pin: &str) {
        // A switch racing a profile-manager operation (or another switch)
        // would interleave two upstream profile mutations whose completions
        // share the single manager-operation claim in the event loop; the
        // first completion would settle the second operation's loading
        // state and the real one would surface as an unattributed error.
        if self.ui_state.profile_manager_operation_in_flight() {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        }
        // A switch racing a sign-in (including a cancelled attempt whose
        // future is still running in core) corrupts state: both completions
        // install a profile upstream with no cross-guard, last writer wins.
        if self.ui_state.pending_auth_request().is_some() || self.ui_state.has_cancelled_auth() {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Wait for sign-in to finish before switching profiles.".to_owned(),
            ));
            return;
        }
        if self.ui_state.profile_picker_locked()
            && let Some(plan) = self
                .runtime
                .model()
                .ok()
                .and_then(|model| plan_locked_selection(&model.ctx.profile, profile_id, pin))
        {
            self.ui.emit(UiEvent::ProfileManagerError(String::new()));
            match plan {
                ProfileSelectionPlan::LocalUnlock => {
                    // Already on this profile and it has no PIN: unlock
                    // locally without an upstream profile switch (which
                    // would wipe and reload addons/library for nothing).
                    self.ui_state.set_profile_picker_locked(false);
                    self.ui_state.set_profile_picker_open(false);
                    record_profile_activity(&self.runtime, &self.ui_state, now_ms(), true);
                    self.ui.emit(UiEvent::ProfilePickerState {
                        open: false,
                        locked: false,
                        error: String::new(),
                    });
                }
                ProfileSelectionPlan::Switch { profile_id, pin } => {
                    self.dispatch_switch_profile(profile_id, pin);
                }
                ProfileSelectionPlan::SwitchToMasterById { master_id, pin } => {
                    // On the master account, `SwitchProfile{None,..}` hits
                    // upstream's `(master_key=None, None)` arm and fails
                    // with UserNotLoggedIn. Selecting the master by its
                    // own id routes through `authenticate_profile` with
                    // the current master key — the same backend call
                    // `switch_to_master_account` makes — so the PIN is
                    // verified server-side.
                    self.dispatch_switch_profile(Some(master_id), pin);
                }
            }
            return;
        }
        let (profile_id, pin) = self.runtime.model().ok().map_or_else(
            || {
                tracing::warn!("profile model unavailable; falling back to raw switch target");
                (parse_user_id(profile_id), normalize_pin(pin))
            },
            |model| unlocked_switch_target(&model.ctx.profile, profile_id, pin),
        );
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        self.dispatch_switch_profile(profile_id, pin);
    }

    fn dispatch_switch_profile(&self, profile_id: Option<UserId>, pin: Option<String>) {
        // Claim the manager-operation slot for the switch itself: the event
        // loop settles it on `ProfileSwitched` / its error, and claiming it
        // here is what makes concurrent create/update/delete (which now
        // honor a refused claim) and concurrent switches impossible.
        if self
            .ui_state
            .begin_profile_manager_operation_kind(ProfileManagerOperationKind::Switch)
            .is_none()
        {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        }
        self.ui_state.mark_profile_switch_started();
        // Upstream can settle a switch to the already-loaded profile
        // offline (core 0.71) with no add-on pull; flag that shape so
        // the switch handler arms and dispatches its own pull instead
        // of tracking one upstream never sent.
        let to_loaded_profile = self
            .runtime
            .model()
            .is_ok_and(|model| profile_id.is_some() && profile_id == model.ctx.profile.uid());
        self.ui_state
            .note_profile_switch_to_loaded_profile(to_loaded_profile);
        // Account-bound link/export state must not survive into the next
        // profile: the link model has no upstream profile-change arm, and
        // an export URL minted for the outgoing account would otherwise be
        // projected (and opened) under the incoming one if the switch to
        // master raced the export completion. On a failed switch the user
        // can simply reload both.
        for field in [AppModelField::AuthLink, AppModelField::DataExport] {
            self.runtime.dispatch(RuntimeAction {
                field: Some(field),
                action: Action::Unload,
            });
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::SwitchProfile { profile_id, pin }),
        });
    }

    /// Selects a profile for viewing/editing in the manage view.
    pub fn select_for_edit(&self, profile_id: &str) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        let profile_id = parse_user_id(profile_id);
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::ProfilesManager(ActionProfilesManager::ProfileSelected { profile_id }),
        });
    }

    /// Creates a cloud profile on the signed-in master account.
    /// `gravatar_email` is the email linked to the profile's Gravatar
    /// picture; it is hashed here because the upstream API takes the
    /// hash, not the address. Blank leaves the profile Gravatar-free.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "clone_addons and can_manage_addons are independent creation options"
    )]
    pub fn create_profile(
        &self,
        name: &str,
        clone_addons: bool,
        pin: &str,
        can_manage_addons: bool,
        avatar: i32,
        gravatar_email: &str,
    ) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        if !gravatar_email.trim().is_empty() && !is_valid_gravatar_email(gravatar_email) {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Enter a valid email address for the Gravatar picture.".to_owned(),
            ));
            return;
        }
        if let Some(error) = self
            .runtime
            .model()
            .ok()
            .and_then(|model| management_guard(&model.ctx.profile, &self.ui_state, None))
        {
            self.ui.emit(UiEvent::ProfileManagerError(error));
            return;
        }
        if !self.ui_state.begin_profile_manager_operation() {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::ProfilesManager(ActionProfilesManager::CreateProfile {
                name: optional_text(name),
                clone_addons,
                pin: optional_text(pin),
                can_manage_addons: Some(can_manage_addons),
                avatar: Some(avatar),
                gravatar_hash: gravatar_hash_from_email(gravatar_email),
            }),
        });
    }

    /// Updates a cloud profile's name, PIN, add-on permission, and avatar.
    /// `remove_pin` clears the existing PIN instead of keeping it (empty
    /// `pin` without `remove_pin`) or replacing it (non-empty `pin`).
    /// `remove_gravatar` likewise clears the Gravatar picture; otherwise
    /// a non-empty `gravatar_email` replaces it (hashed here, as on
    /// create) and a blank one keeps the existing picture.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "can_manage_addons, remove_pin and remove_gravatar are independent update options"
    )]
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the upstream UpdateProfile fields plus the explicit remove_pin/remove_gravatar options"
    )]
    pub fn update_profile(
        &self,
        profile_id: &str,
        name: &str,
        pin: &str,
        remove_pin: bool,
        can_manage_addons: bool,
        avatar: i32,
        gravatar_email: &str,
        remove_gravatar: bool,
    ) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        let Some(profile_id) = parse_user_id(profile_id) else {
            self.ui
                .emit(UiEvent::ProfileManagerError("Invalid profile".to_owned()));
            return;
        };
        if !remove_gravatar
            && !gravatar_email.trim().is_empty()
            && !is_valid_gravatar_email(gravatar_email)
        {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Enter a valid email address for the Gravatar picture.".to_owned(),
            ));
            return;
        }
        if let Err(error) = self.runtime.model() {
            tracing::warn!(error = %error, "profile model unavailable; skipping local management guard for profile update");
        }
        if let Some(error) = self.runtime.model().ok().and_then(|model| {
            management_guard(&model.ctx.profile, &self.ui_state, Some(&profile_id))
        }) {
            self.ui.emit(UiEvent::ProfileManagerError(error));
            return;
        }
        if !self.ui_state.begin_profile_manager_operation() {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::ProfilesManager(ActionProfilesManager::UpdateProfile {
                profile_id,
                name: optional_text(name),
                pin: update_pin_value(pin, remove_pin),
                can_manage_addons: Some(can_manage_addons),
                avatar: Some(avatar),
                gravatar_hash: update_gravatar_value(gravatar_email, remove_gravatar),
            }),
        });
    }

    /// Deletes a cloud profile from the signed-in master account.
    pub fn delete_profile(&self, profile_id: &str) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        let Some(profile_id) = parse_user_id(profile_id) else {
            self.ui
                .emit(UiEvent::ProfileManagerError("Invalid profile".to_owned()));
            return;
        };
        // Refuse deleting the master account or the currently active
        // profile locally: the server may accept deleting the active
        // sub-profile, which would leave this session authenticated as a
        // deleted user (upstream only rewrites `ctx.profile.auth` from the
        // follow-up user fetch, whose key would no longer match).
        if let Err(error) = self.runtime.model() {
            tracing::warn!(error = %error, "profile model unavailable; skipping local delete guards");
        }
        let refusal = self.runtime.model().ok().and_then(|model| {
            let profile = &model.ctx.profile;
            management_guard(profile, &self.ui_state, Some(&profile_id)).or_else(|| {
                let user = &profile.auth.as_ref()?.user;
                let master_id = user.parent_id.as_ref().unwrap_or(&user.id);
                if &profile_id == master_id {
                    Some("The master account profile cannot be deleted.".to_owned())
                } else if profile_id == user.id {
                    Some("Switch to a different profile before deleting this one.".to_owned())
                } else {
                    None
                }
            })
        });
        if let Some(error) = refusal {
            self.ui.emit(UiEvent::ProfileManagerError(error));
            return;
        }
        if !self.ui_state.begin_profile_manager_operation() {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        // Keep the deleted profile's scope with the pending operation:
        // its desktop settings are dropped only after the cloud
        // deletion is confirmed (see the event loop's success path),
        // so a rejected delete leaves ranking/filter preferences
        // unchanged instead of reverting a still-existing profile to
        // defaults.
        let owner_uid = self
            .runtime
            .model()
            .ok()
            .and_then(|model| model.ctx.profile.uid())
            .map(|uid| uid.0);
        let deleted_scope = crate::profile_scope::scope_for_uid(Some(&profile_id));
        self.ui_state
            .note_pending_profile_deletion(deleted_scope, owner_uid);
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::ProfilesManager(ActionProfilesManager::DeleteProfile { profile_id }),
        });
    }

    /// Master-guard pre-flight shared by the master-only manager
    /// operations below (per-profile add-ons, account import). Returns
    /// the error to show, or `None` when the profile may dispatch.
    fn master_guard_error(&self) -> Option<String> {
        self.runtime
            .model()
            .ok()
            .and_then(|model| management_guard(&model.ctx.profile, &self.ui_state, None))
    }

    /// Master-guard plus active-profile add-on permission pre-flight
    /// shared by per-profile add-on install/uninstall. Fails closed
    /// when the model is unavailable.
    fn addon_mutation_guard_error(&self) -> Option<String> {
        let Ok(model) = self.runtime.model() else {
            return Some("This profile cannot manage add-ons.".to_owned());
        };
        if let Some(error) = management_guard(&model.ctx.profile, &self.ui_state, None) {
            return Some(error);
        }
        if !can_mutate_addons(&project_snapshot(&model)) {
            return Some("This profile cannot manage add-ons.".to_owned());
        }
        None
    }

    /// Installs an add-on for one specific cloud profile (master
    /// account only). The manifest is fetched first (same URL rules
    /// as a normal install); upstream applies the change locally in
    /// the manager model and syncs it to the API, reporting
    /// completion as `AddonsPushedToAPI`, which the event loop uses
    /// to settle the claimed manager operation.
    pub fn install_addon_for_profile(&self, profile_id: &str, manifest_url: String) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        let Some(profile_id) = parse_user_id(profile_id) else {
            self.ui
                .emit(UiEvent::ProfileManagerError("Invalid profile".to_owned()));
            return;
        };
        if let Some(error) = self.addon_mutation_guard_error() {
            self.ui.emit(UiEvent::ProfileManagerError(error));
            return;
        }
        let Some(operation_id) = self
            .ui_state
            .begin_profile_manager_operation_kind(ProfileManagerOperationKind::AddonSync)
        else {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        };
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        let expected_uid = self
            .runtime
            .model()
            .ok()
            .and_then(|model| model.ctx.profile.uid());
        let rt = Arc::clone(&self.runtime);
        let ui = self.ui.clone();
        let ui_state = Arc::clone(&self.ui_state);
        tokio::spawn(async move {
            match crate::models::addons::fetch_manifest_descriptor(&manifest_url).await {
                Ok(descriptor) => {
                    // Fence the dispatch to the master account and
                    // permission state the operation was claimed under:
                    // a switch, logout, or permission flip during the
                    // fetch must not install into the incoming session.
                    let identity_current = rt.model().is_ok_and(|model| {
                        let snapshot = project_snapshot(&model);
                        model.ctx.profile.uid() == expected_uid
                            && snapshot.is_master_account
                            && can_mutate_addons(&snapshot)
                    });
                    if !identity_current {
                        if ui_state.consume_profile_manager_operation_id(operation_id) {
                            ui.emit(UiEvent::ProfileManagerError(
                                "Your profile changed before the add-on could be installed. Please try again."
                                    .to_owned(),
                            ));
                        }
                        return;
                    }
                    // Also prove the original claim still exists: if
                    // logout retired the claim and the same master
                    // signed back in before the fetch completed, the
                    // UID check alone passes, so refuse to submit work
                    // from the prior session.
                    if !ui_state
                        .mark_addon_sync_dispatched(operation_id, descriptor.transport_url.as_str())
                    {
                        return;
                    }
                    rt.dispatch(RuntimeAction {
                        field: Some(AppModelField::ProfilesManager),
                        action: Action::ProfilesManager(
                            ActionProfilesManager::InstallAddonForProfile {
                                profile_id,
                                addon: descriptor,
                            },
                        ),
                    });
                }
                Err(error) => {
                    let _ = ui_state.consume_profile_manager_operation_id(operation_id);
                    ui.emit(UiEvent::ProfileManagerError(error.to_string()));
                }
            }
        });
    }

    /// Removes an add-on from one specific cloud profile (master
    /// account only). The descriptor is taken from the manager
    /// model's per-profile add-on list, which is also where the
    /// projected snapshot reads it from.
    pub fn uninstall_addon_for_profile(&self, profile_id: &str, transport_url: &str) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        let Some(profile_id) = parse_user_id(profile_id) else {
            self.ui
                .emit(UiEvent::ProfileManagerError("Invalid profile".to_owned()));
            return;
        };
        if let Some(error) = self.addon_mutation_guard_error() {
            self.ui.emit(UiEvent::ProfileManagerError(error));
            return;
        }
        let addon = match self.runtime.model() {
            Ok(model) => {
                let target = model
                    .profiles_manager
                    .profiles
                    .iter()
                    .find(|profile| profile.id == profile_id);
                let lookup = target.and_then(|target| {
                    target.addons.as_ref().map(|addons| {
                        let found = url::Url::parse(transport_url).ok().and_then(|url| {
                            addons
                                .iter()
                                .find(|addon| addon.transport_url == url)
                                .cloned()
                        });
                        (found, target)
                    })
                });
                match lookup {
                    Some((Some(addon), _)) => addon,
                    Some((None, _)) => {
                        self.ui.emit(UiEvent::ProfileManagerError(
                            "Add-on not found for this profile.".to_owned(),
                        ));
                        return;
                    }
                    None => {
                        let message = if target.is_some() {
                            "This profile's add-ons are not loaded yet."
                        } else {
                            "Profile not found."
                        };
                        self.ui
                            .emit(UiEvent::ProfileManagerError(message.to_owned()));
                        return;
                    }
                }
            }
            Err(error) => {
                tracing::warn!(error = %error, "profile model unavailable; cannot uninstall profile add-on");
                self.ui.emit(UiEvent::ProfileManagerError(
                    "Profile not found.".to_owned(),
                ));
                return;
            }
        };
        let Some(operation_id) = self
            .ui_state
            .begin_profile_manager_operation_kind(ProfileManagerOperationKind::AddonSync)
        else {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        };
        let _ = self
            .ui_state
            .mark_addon_sync_dispatched(operation_id, addon.transport_url.as_str());
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::ProfilesManager(ActionProfilesManager::UninstallAddonForProfile {
                profile_id,
                addon,
            }),
        });
    }

    /// Imports another account's library and add-ons into an existing
    /// profile, or into a new profile when `target_profile_id` is
    /// empty (master account only). Completion arrives as
    /// `Event::AccountImported` (or an `AccountImportFailed` error);
    /// the event loop settles the claimed manager operation from it.
    /// The source password is never logged.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the upstream ImportAccount target fields plus the source credentials"
    )]
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "can_manage_addons is the new-profile creation option mirrored from upstream"
    )]
    pub fn import_account(
        &self,
        email: &str,
        password: &str,
        target_profile_id: &str,
        new_name: &str,
        new_pin: &str,
        avatar: i32,
        can_manage_addons: bool,
    ) {
        if self.ui_state.profile_picker_locked() {
            return;
        }
        if email.trim().is_empty() || password.is_empty() {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Enter the source account's email and password.".to_owned(),
            ));
            return;
        }
        if let Some(error) = self.master_guard_error() {
            self.ui.emit(UiEvent::ProfileManagerError(error));
            return;
        }
        if self
            .ui_state
            .begin_profile_manager_operation_kind(ProfileManagerOperationKind::Import)
            .is_none()
        {
            self.ui.emit(UiEvent::ProfileManagerError(
                "Another profile operation is already in progress.".to_owned(),
            ));
            return;
        }
        self.ui.emit(UiEvent::ProfileManagerError(String::new()));
        let target = match parse_user_id(target_profile_id) {
            Some(profile_id) => ImportAccountTarget::Existing { profile_id },
            None => ImportAccountTarget::New {
                name: optional_text(new_name),
                pin: optional_text(new_pin),
                avatar: Some(avatar),
                gravatar_hash: None,
                can_manage_addons: Some(can_manage_addons),
            },
        };
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::ProfilesManager),
            action: Action::ProfilesManager(ActionProfilesManager::ImportAccount {
                source: AuthRequest::Login {
                    email: email.trim().to_owned(),
                    password: password.to_owned(),
                    facebook: false,
                },
                target,
            }),
        });
    }
}

/// Local pre-flight for profile create/update/delete. Returns the error to
/// show the user, or `None` when the operation may dispatch. Upstream is
/// still authoritative (it re-checks the auth key and errors with
/// `UserNotLoggedIn`), but dispatching while signed out, while a sign-in
/// is in flight, or as a sub-profile editing another profile would either
/// fail with a misleading source event or, worse, capture the outgoing
/// account's auth key and merge its result into the next account's
/// manager model. `target == None` is a create (master account only);
/// `Some(id)` allows the master editing anyone, or a profile editing
/// itself (the server still verifies any PIN change).
fn management_guard(
    profile: &Profile,
    ui_state: &AppUiState,
    target: Option<&UserId>,
) -> Option<String> {
    let Some(auth) = &profile.auth else {
        return Some("Sign in to manage profiles.".to_owned());
    };
    if ui_state.pending_auth_request().is_some() || ui_state.has_cancelled_auth() {
        return Some("Wait for sign-in to finish before managing profiles.".to_owned());
    }
    let user = &auth.user;
    let master_only = match target {
        None => !user.is_master_account(),
        Some(target_id) => !user.is_master_account() && target_id != &user.id,
    };
    master_only.then(|| "Only the master account can manage profiles.".to_owned())
}

/// Normalizes an unlocked (non-locked-picker) switch target the way upstream
/// `SwitchProfile` expects it. Upstream matches on
/// `(profile.master_key, profile_id)`: `(Some(master_key), None)` switches
/// back to master and verifies the PIN, `(master_key_opt, Some(id))`
/// authenticates by id, and the fallthrough `(None, None)` fails with
/// `UserNotLoggedIn`. Selecting the master while already on it — by its own
/// id or via the empty "master tile" id — must therefore dispatch by id so
/// the PIN is verified via `authenticate_profile` instead of failing
/// spuriously. Signed-out profiles pass through unchanged so upstream
/// emits its `UserNotLoggedIn` error as before.
fn unlocked_switch_target(
    profile: &Profile,
    target_id: &str,
    pin: &str,
) -> (Option<UserId>, Option<String>) {
    let pin = normalize_pin(pin);
    let target = parse_user_id(target_id);
    let Some(auth) = &profile.auth else {
        return (target, pin);
    };
    let user = &auth.user;
    let master_id = user.parent_id.clone().unwrap_or_else(|| user.id.clone());
    let target_id = target.unwrap_or_else(|| master_id.clone());
    if user.is_master_account() {
        if target_id == master_id {
            (Some(master_id), pin)
        } else {
            (Some(target_id), pin)
        }
    } else if target_id == master_id {
        (None, pin)
    } else {
        (Some(target_id), pin)
    }
}

fn parse_user_id(value: &str) -> Option<UserId> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(UserId(trimmed.to_owned()))
    }
}

fn optional_text(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Maps the edit form's PIN fields to the upstream `UpdateProfile` value:
/// `None` keeps the existing PIN (including a blank new-PIN field),
/// `Some(pin)` replaces it, and an explicit removal sends `Some("")`, the
/// empty-string clear value upstream uses for `UpdateProfile` string fields
/// (see its `gravatar_hash` serialization test).
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "remove_pin selects between keeping/replacing and clearing the PIN"
)]
fn update_pin_value(pin: &str, remove_pin: bool) -> Option<String> {
    if remove_pin {
        Some(String::new())
    } else {
        optional_text(pin)
    }
}

/// Maps the edit form's Gravatar fields to the upstream `UpdateProfile`
/// value, mirroring [`update_pin_value`]: `None` keeps the existing
/// picture, a hash replaces it, and explicit removal sends `Some("")`,
/// the empty-string clear value upstream uses for string fields.
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "mirrors update_pin_value: remove_gravatar selects between keeping/replacing and clearing the Gravatar"
)]
fn update_gravatar_value(gravatar_email: &str, remove_gravatar: bool) -> Option<String> {
    if remove_gravatar {
        Some(String::new())
    } else {
        gravatar_hash_from_email(gravatar_email)
    }
}

/// Hashes a Gravatar email the way Gravatar (and upstream's web client)
/// expect: trimmed, lower-cased, SHA-256, hex-encoded. Blank input has
/// no picture and yields `None`. Callers reject malformed non-blank
/// input with [`is_valid_gravatar_email`] before hashing.
fn gravatar_hash_from_email(gravatar_email: &str) -> Option<String> {
    let normalized = gravatar_email.trim().to_lowercase();
    if normalized.is_empty() {
        return None;
    }
    Some(hex::encode(Sha256::digest(normalized.as_bytes())))
}

/// Minimal shape check for a Gravatar email: exactly one `@` with
/// non-empty sides and no whitespace anywhere. Existence of a Gravatar
/// for the address is Gravatar's business; a missing one simply falls
/// back to the preset picture at render time.
fn is_valid_gravatar_email(gravatar_email: &str) -> bool {
    let trimmed = gravatar_email.trim();
    if trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = trimmed.split('@');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(local), Some(domain), None) => !local.is_empty() && !domain.is_empty(),
        _ => false,
    }
}

/// Derives the quick-switch profile list from the signed-in account,
/// mirroring upstream `build_profiles_from_user` / web
/// `derive_user_profiles_from_ctx`: master first, then by id.
#[must_use]
pub fn derive_user_profiles(profile: &Profile) -> Vec<CloudProfileView> {
    let Some(auth) = &profile.auth else {
        return Vec::new();
    };
    let user = &auth.user;
    let Some(user_profiles) = user
        .premium_prefs
        .as_ref()
        .and_then(|prefs| prefs.user_profiles.as_ref())
    else {
        return Vec::new();
    };
    let master_id = user.parent_id.as_ref().unwrap_or(&user.id);
    let current_id = &user.id;

    let mut profiles: Vec<CloudProfileView> = user_profiles
        .iter()
        .map(|(id_str, data)| {
            let profile_id = UserId(id_str.clone());
            CloudProfileView {
                id: profile_id.0.clone(),
                name: data.name.clone().unwrap_or_else(|| "Profile".to_owned()),
                has_pin: data.has_pin.unwrap_or(false),
                can_manage_addons: data.can_manage_addons.unwrap_or(true),
                locked: data.locked.unwrap_or(false),
                avatar: data.avatar.unwrap_or_default(),
                gravatar: data.gravatar.clone().unwrap_or_default(),
                is_master: &profile_id == master_id,
                selected: &profile_id == current_id,
                addons: Vec::new(),
            }
        })
        .collect();
    profiles.sort_by(|a, b| b.is_master.cmp(&a.is_master).then_with(|| a.id.cmp(&b.id)));
    profiles
}

fn view_from_user_profile(profile: &UserProfile, active_id: Option<&UserId>) -> CloudProfileView {
    CloudProfileView {
        id: profile.id.0.clone(),
        name: profile.name.clone(),
        has_pin: profile.has_pin,
        can_manage_addons: profile.can_manage_addons,
        locked: profile.locked,
        avatar: profile.avatar.unwrap_or_default(),
        gravatar: profile.gravatar.clone().unwrap_or_default(),
        is_master: profile.is_master.unwrap_or(false),
        selected: active_id.is_some_and(|active| active == &profile.id),
        addons: profile
            .addons
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|descriptor| {
                crate::models::addons::project_addon(
                    descriptor,
                    crate::models::addons::AddonInstallation::Installed,
                )
            })
            .collect(),
    }
}

/// Capability flags for the account that owns the active profile.
fn account_flags(ctx: &Ctx) -> (bool, bool, u32, Option<String>) {
    let Some(auth) = &ctx.profile.auth else {
        return (false, false, 0, None);
    };
    let user: &User = &auth.user;
    let is_master_account = user.is_master_account();
    let max_profiles = user
        .features
        .as_ref()
        .map_or(0, |features| features.profiles);
    let can_manage_profiles = is_master_account
        && ctx
            .profile
            .has_feature::<DesktopEnv>(|features| features.profiles > 1);
    (
        is_master_account,
        can_manage_profiles,
        max_profiles,
        ctx.profile.uid().map(|uid| uid.0),
    )
}

/// Minimum gap between persisted idle-lock activity writes. Each write
/// dispatches `UpdateSettings`, which persists the whole profile to
/// storage upstream, so activity must not be persisted per input event.
pub const ACTIVITY_PERSIST_INTERVAL_MS: i64 = 60_000;

/// Current time as Unix epoch milliseconds.
#[must_use]
pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// Effective idle-lock timeout from upstream settings: `None` and
/// `Some(0)` (the upstream default) both mean disabled.
#[must_use]
pub fn profile_lock_timeout_ms(settings: &Settings) -> u32 {
    settings
        .profile_lock_timeout
        .filter(|timeout| *timeout > 0)
        .unwrap_or(0)
}

/// Whether the idle window elapsed since `last_activity_ms`.
#[must_use]
pub fn idle_lock_expired(now_ms: i64, timeout_ms: u32, last_activity_ms: i64) -> bool {
    timeout_ms > 0
        && last_activity_ms > 0
        && now_ms.saturating_sub(last_activity_ms) >= i64::from(timeout_ms)
}

/// Whether an activity timestamp should be persisted now, given the
/// last persisted one. Forced writes (unlock, login, shutdown) always
/// persist.
#[must_use]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "force selects between throttled and immediate persistence"
)]
pub const fn should_persist_profile_activity(
    now_ms: i64,
    last_persisted_ms: i64,
    force: bool,
) -> bool {
    force
        || last_persisted_ms <= 0
        || now_ms.saturating_sub(last_persisted_ms) >= ACTIVITY_PERSIST_INTERVAL_MS
}

/// Idle-lock fields projected into [`CloudProfilesSnapshot`]:
/// `(timeout_ms, can_edit_timeout, idle_lock_eligible, last_activity_ms)`.
fn profile_lock_fields(ctx: &Ctx, profiles: &[CloudProfileView]) -> (u32, bool, bool, i64) {
    let timeout_ms = profile_lock_timeout_ms(&ctx.profile.settings);
    let authenticated = ctx.profile.auth.is_some();
    let is_master_account = ctx
        .profile
        .auth
        .as_ref()
        .is_some_and(|auth| auth.user.is_master_account());
    let has_pin = profiles.iter().any(|profile| profile.has_pin);
    let eligible = authenticated && timeout_ms > 0 && (profiles.len() > 1 || has_pin);
    let last_activity_ms = ctx
        .profile
        .settings
        .profile_lock_last_activity
        .map_or(0, |ts| ts.timestamp_millis());
    (
        timeout_ms,
        authenticated && is_master_account,
        eligible,
        last_activity_ms,
    )
}

fn is_profile_idle_lock_eligible(profile: &Profile) -> bool {
    let Some(auth) = &profile.auth else {
        return false;
    };
    if profile_lock_timeout_ms(&profile.settings) == 0 {
        return false;
    }
    let Some(user_profiles) = auth
        .user
        .premium_prefs
        .as_ref()
        .and_then(|prefs| prefs.user_profiles.as_ref())
    else {
        return false;
    };
    user_profiles.len() > 1
        || user_profiles
            .values()
            .any(|data| data.has_pin.unwrap_or(false))
}

/// Records activity in UI state and throttled-persists it into
/// `Settings::profile_lock_last_activity` via `UpdateSettings`. The
/// upstream revert for sub-profiles covers only the timeout, so any
/// active profile may persist activity.
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "force selects between throttled and immediate persistence"
)]
pub fn record_profile_activity(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    ui_state: &AppUiState,
    activity_now_ms: i64,
    force: bool,
) {
    if force {
        // Forced activity is recorded by the event loop on profile-switch
        // and sign-in settlement, which is also where a dispatched switch
        // observably settles for the cross-controller guards.
        ui_state.clear_profile_switch_in_flight();
    }
    let stored_ms = ui_state.note_profile_activity(activity_now_ms);
    let last_persisted_ms = ui_state.profile_lock_last_persisted_ms();
    if !should_persist_profile_activity(stored_ms, last_persisted_ms, force) {
        return;
    }
    // Serialize clone+dispatch against the other whole-settings writers.
    let _write_guard = settings_write_guard();
    // Fence the identity across clone+dispatch: a switch completing
    // between them would otherwise land the outgoing profile's whole
    // settings on the incoming one. Rebuild from the live clone when
    // the identity moved.
    for _attempt in 0..3 {
        let Ok(model) = runtime.model() else {
            return;
        };
        if model.ctx.profile.auth.is_none()
            || profile_lock_timeout_ms(&model.ctx.profile.settings) == 0
            || (!force && !is_profile_idle_lock_eligible(&model.ctx.profile))
        {
            return;
        }
        let base_uid = model.ctx.profile.uid();
        let already = model
            .ctx
            .profile
            .settings
            .profile_lock_last_activity
            .is_some_and(|ts| ts.timestamp_millis() == stored_ms);
        if already {
            ui_state.note_profile_lock_persisted(stored_ms);
            return;
        }
        let mut settings = model.ctx.profile.settings.clone();
        settings.profile_lock_last_activity = DateTime::from_timestamp_millis(stored_ms);
        drop(model);
        if !runtime
            .model()
            .is_ok_and(|model| model.ctx.profile.uid() == base_uid)
        {
            continue;
        }
        ui_state.note_profile_lock_persisted(stored_ms);
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
        });
        return;
    }
}

/// Clears persisted idle-lock activity (logout / account deletion) and
/// the in-memory timestamps. The timeout itself is device-shared and
/// survives, matching upstream `settings_for` propagation.
pub fn clear_profile_lock_activity(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    ui_state: &AppUiState,
) {
    ui_state.reset_profile_lock_activity();
    let _write_guard = settings_write_guard();
    let Ok(model) = runtime.model() else {
        return;
    };
    if model
        .ctx
        .profile
        .settings
        .profile_lock_last_activity
        .is_none()
    {
        return;
    }
    let base_uid = model.ctx.profile.uid();
    let mut settings = model.ctx.profile.settings.clone();
    settings.profile_lock_last_activity = None;
    drop(model);
    // A new identity installed since the clone owns its activity
    // timestamps; never overwrite its settings with the outgoing clone.
    if !runtime
        .model()
        .is_ok_and(|model| model.ctx.profile.uid() == base_uid)
    {
        return;
    }
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::Ctx),
        action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
    });
}

/// Engages the profile lock (manual or cold-start expiry) when the
/// signed-in account has more than one profile or any PIN-protected
/// profile. Returns whether the lock engaged.
pub fn lock_profile_idle(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    ui: &UiHandle,
    ui_state: &AppUiState,
) -> bool {
    let eligible = runtime.model().is_ok_and(|model| {
        model.ctx.profile.auth.is_some() && {
            let profiles = derive_user_profiles(&model.ctx.profile);
            profiles.len() > 1 || profiles.iter().any(|profile| profile.has_pin)
        }
    });
    if !eligible {
        return false;
    }
    ui_state.set_profile_picker_locked(true);
    ui_state.set_profile_picker_open(true);
    ui.emit(UiEvent::ProfilePickerState {
        open: true,
        locked: true,
        error: String::new(),
    });
    true
}

/// How a locked-state profile selection must proceed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ProfileSelectionPlan {
    /// Target is the active profile and has no PIN: unlock locally, no
    /// upstream dispatch.
    LocalUnlock,
    /// Normal upstream switch (producer already normalized the master
    /// target to `None` where upstream expects it).
    Switch {
        profile_id: Option<UserId>,
        pin: Option<String>,
    },
    /// Target is the master account while already on it: switch by id
    /// so upstream verifies the PIN via `authenticate_profile` instead
    /// of hitting the `(None, None)` `UserNotLoggedIn` arm.
    SwitchToMasterById {
        master_id: UserId,
        pin: Option<String>,
    },
}

/// Plans a profile selection made while the picker is locked. Returns
/// `None` when signed out (caller falls back to the normal path).
fn plan_locked_selection(
    profile: &Profile,
    target_id: &str,
    pin: &str,
) -> Option<ProfileSelectionPlan> {
    let auth = profile.auth.as_ref()?;
    let user = &auth.user;
    let master_id = user.parent_id.clone().unwrap_or_else(|| user.id.clone());
    let target = parse_user_id(target_id).unwrap_or_else(|| master_id.clone());
    let profiles = derive_user_profiles(profile);
    // Local unlock is only sound when the target entry is *known* to be
    // pinless and no PIN was supplied: with `premium_prefs` missing the
    // derived list is empty, and treating "not found" as pinless would
    // bypass the lock screen for a PIN the server would have enforced. A
    // supplied PIN always goes upstream for verification, even when the
    // local snapshot claims the profile has none (stale snapshot).
    let pin = normalize_pin(pin);
    let known_pinless = profiles
        .iter()
        .find(|entry| entry.id == target.0)
        .is_some_and(|entry| !entry.has_pin);
    if pin.is_none() && target == user.id && known_pinless {
        return Some(ProfileSelectionPlan::LocalUnlock);
    }
    if user.is_master_account() && target == master_id {
        return Some(ProfileSelectionPlan::SwitchToMasterById { master_id, pin });
    }
    let profile_id = if target == master_id {
        None
    } else {
        Some(target)
    };
    Some(ProfileSelectionPlan::Switch { profile_id, pin })
}

/// Projects the full cloud-profile snapshot for the frontend from the
/// current model state.
#[must_use]
pub fn project_snapshot(model: &AppModel) -> CloudProfilesSnapshot {
    let ctx = &model.ctx;
    let active_id = ctx.profile.uid();
    let (is_master_account, can_manage_profiles, max_profiles, active_profile_id) =
        account_flags(ctx);

    let profiles = derive_user_profiles(&ctx.profile);
    // The manager-model fallback only applies while signed in: after
    // sign-out it would resurrect the previous account's stale profile
    // list from the still-loaded manager model.
    let mut profiles = if profiles.is_empty() && ctx.profile.auth.is_some() {
        model
            .profiles_manager
            .profiles
            .iter()
            .map(|profile| view_from_user_profile(profile, active_id.as_ref()))
            .collect::<Vec<_>>()
    } else {
        profiles
    };
    // Per-profile add-ons live only on the upstream profiles-manager
    // model, so graft them onto the derived quick-switch views by id.
    // Views from the manager fallback above already carry them.
    for view in &mut profiles {
        if view.addons.is_empty()
            && let Some(manager_profile) = model
                .profiles_manager
                .profiles
                .iter()
                .find(|profile| profile.id.0 == view.id)
        {
            view.addons = manager_profile
                .addons
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|descriptor| {
                    crate::models::addons::project_addon(
                        descriptor,
                        crate::models::addons::AddonInstallation::Installed,
                    )
                })
                .collect();
        }
    }

    let active_can_manage = profiles
        .iter()
        .find(|profile| profile.selected)
        .is_none_or(|profile| profile.can_manage_addons);

    let (
        profile_lock_timeout_ms,
        can_edit_profile_lock_timeout,
        idle_lock_eligible,
        profile_lock_last_activity_ms,
    ) = profile_lock_fields(ctx, &profiles);

    CloudProfilesSnapshot {
        profiles,
        is_master_account,
        can_manage_profiles,
        max_profiles,
        active_profile_id,
        addons_locked: ctx.profile.addons_locked,
        can_manage_addons: active_can_manage,
        profile_lock_timeout_ms,
        can_edit_profile_lock_timeout,
        idle_lock_eligible,
        profile_lock_last_activity_ms,
    }
}

/// Whether the active profile may mutate add-ons right now. Upstream
/// gates mutations on `addons_locked` and the profile's
/// `can_manage_addons` permission; guests (no signed-in profile)
/// manage their local add-on list freely.
#[must_use]
pub fn can_mutate_addons(snapshot: &CloudProfilesSnapshot) -> bool {
    !snapshot.addons_locked && snapshot.can_manage_addons
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::ui::UiSink;
    use stremio_core::types::profile::{Auth, PremiumPrefs, ProfileData, UserFeatures};

    fn profile_with_user(parent_id: Option<&str>, features_profiles: u32) -> Profile {
        let mut user: User = serde_json::from_value(serde_json::json!({
            "_id": "master-1",
            "email": "master@example.com",
            "lastModified": "2024-01-01T00:00:00Z",
            "dateRegistered": "2024-01-01T00:00:00Z",
            "gdpr_consent": {"tos": true, "privacy": true, "marketing": false}
        }))
        .expect("user fixture");
        user.parent_id = parent_id.map(|id| UserId(id.to_owned()));
        user.features = Some(UserFeatures {
            profiles: features_profiles,
            catalog_weights: true,
            stream_presets: true,
            downloads: true,
        });
        let prefs = PremiumPrefs {
            user_profiles: Some(
                [
                    (
                        "master-1",
                        ProfileData {
                            name: Some("Master".to_owned()),
                            ..ProfileData::default()
                        },
                    ),
                    (
                        "sub-2",
                        ProfileData {
                            name: Some("Kids".to_owned()),
                            has_pin: Some(true),
                            can_manage_addons: Some(false),
                            locked: Some(true),
                            avatar: Some(3),
                            gravatar: Some("hash".to_owned()),
                        },
                    ),
                ]
                .into_iter()
                .map(|(id, data)| (id.to_owned(), data))
                .collect(),
            ),
            ..PremiumPrefs::default()
        };
        user.premium_prefs = Some(prefs);
        Profile {
            auth: Some(Auth {
                key: stremio_core::types::profile::AuthKey("key".to_owned()),
                user,
            }),
            ..Profile::default()
        }
    }

    #[test]
    fn derive_user_profiles_marks_master_and_selection() {
        let profile = profile_with_user(None, 5);
        let views = derive_user_profiles(&profile);
        assert_eq!(views.len(), 2);
        assert!(views[0].is_master, "master sorts first");
        assert!(views[0].selected, "signed-in master is selected");
        assert_eq!(views[1].name, "Kids");
        assert!(views[1].has_pin && views[1].locked);
        assert!(!views[1].can_manage_addons);
    }

    #[test]
    fn derive_user_profiles_empty_when_logged_out() {
        assert_eq!(derive_user_profiles(&Profile::default()), Vec::new());
    }

    #[test]
    fn account_flags_gate_management_to_master_with_feature() {
        use stremio_core::types::{
            content_settings::ContentSettingsBucket, events::DismissedEventsBucket,
            library::LibraryBucket, notifications::NotificationsBucket,
            search_history::SearchHistoryBucket, server_urls::ServerUrlsBucket,
            stream_presets::StreamPresetsBucket, streams::StreamsBucket,
        };

        let uid = None;
        let ctx = Ctx::new(
            profile_with_user(Some("master-1"), 5),
            LibraryBucket::new(uid.clone(), vec![]),
            StreamsBucket::new(uid.clone()),
            ContentSettingsBucket::new(uid.clone()),
            StreamPresetsBucket::new(uid.clone()),
            ServerUrlsBucket::new::<DesktopEnv>(uid.clone()),
            NotificationsBucket::new::<DesktopEnv>(uid.clone(), vec![]),
            SearchHistoryBucket::new(uid.clone()),
            DismissedEventsBucket::new(uid),
        );
        let (is_master, can_manage, max, active) = account_flags(&ctx);
        assert!(!is_master, "sub-profile user is not the master account");
        assert!(!can_manage);
        assert_eq!(max, 5);
        assert_eq!(active.as_deref(), Some("master-1"));
    }

    #[test]
    fn update_pin_value_distinguishes_keep_replace_and_remove() {
        assert_eq!(update_pin_value("", false), None, "blank keeps the PIN");
        assert_eq!(
            update_pin_value(" 4821 ", false),
            Some("4821".to_owned()),
            "a new PIN replaces the existing one"
        );
        assert_eq!(
            update_pin_value("", true),
            Some(String::new()),
            "removal sends the explicit empty-string clear value"
        );
        assert_eq!(
            update_pin_value("4821", true),
            Some(String::new()),
            "removal wins over a typed PIN"
        );
    }

    #[test]
    fn gravatar_hash_trims_lowercases_and_hashes_email() {
        // Expected digests are the plain SHA-256 of the normalized
        // address, worked out independently of this code.
        assert_eq!(
            gravatar_hash_from_email("  User@Example.COM "),
            Some("b4c9a289323b21a01c3e940f150eb9b8c542587f1abfd8f0e1cc1ffc5e475514".to_owned())
        );
        assert_eq!(
            gravatar_hash_from_email("myemailaddress@example.com"),
            Some("84059b07d4be67b806386c0aad8070a23f18836bbaae342275dc0a83414c32ee".to_owned())
        );
        assert_eq!(gravatar_hash_from_email(""), None, "blank means no picture");
        assert_eq!(
            gravatar_hash_from_email("   "),
            None,
            "whitespace-only means no picture"
        );
    }

    #[test]
    fn update_gravatar_value_distinguishes_keep_replace_and_remove() {
        assert_eq!(
            update_gravatar_value("", false),
            None,
            "blank keeps the existing picture"
        );
        assert_eq!(
            update_gravatar_value("user@example.com", false),
            Some("b4c9a289323b21a01c3e940f150eb9b8c542587f1abfd8f0e1cc1ffc5e475514".to_owned()),
            "a new email replaces the picture with its hash"
        );
        assert_eq!(
            update_gravatar_value("", true),
            Some(String::new()),
            "removal sends the explicit empty-string clear value"
        );
        assert_eq!(
            update_gravatar_value("user@example.com", true),
            Some(String::new()),
            "removal wins over a typed email"
        );
    }

    #[test]
    fn gravatar_email_validation_rejects_malformed_addresses() {
        assert!(is_valid_gravatar_email("user@example.com"));
        assert!(is_valid_gravatar_email("  user@example.com "));
        assert!(!is_valid_gravatar_email("userexample.com"), "missing @");
        assert!(!is_valid_gravatar_email("user@"), "empty domain");
        assert!(!is_valid_gravatar_email("@example.com"), "empty local part");
        assert!(
            !is_valid_gravatar_email("a@b@example.com"),
            "more than one @"
        );
        assert!(
            !is_valid_gravatar_email("a b@example.com"),
            "whitespace inside the address"
        );
        assert!(!is_valid_gravatar_email(""), "empty is not a valid email");
    }

    #[test]
    fn parse_user_id_treats_empty_as_master() {
        assert_eq!(parse_user_id(""), None);
        assert_eq!(parse_user_id("  "), None);
        assert_eq!(parse_user_id("u1").map(|id| id.0).as_deref(), Some("u1"));
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "test fixture with independent profile-shape switches"
    )]
    fn lock_test_profile(
        parent_id: Option<&str>,
        master_has_pin: bool,
        sub_has_pin: bool,
        include_sub: bool,
    ) -> Profile {
        let active_id = if parent_id.is_some() {
            "sub-2"
        } else {
            "master-1"
        };
        let mut user: User = serde_json::from_value(serde_json::json!({
            "_id": active_id,
            "email": "master@example.com",
            "lastModified": "2024-01-01T00:00:00Z",
            "dateRegistered": "2024-01-01T00:00:00Z",
            "gdpr_consent": {"tos": true, "privacy": true, "marketing": false}
        }))
        .expect("user fixture");
        user.parent_id = parent_id.map(|id| UserId(id.to_owned()));
        let mut entries = vec![(
            "master-1".to_owned(),
            ProfileData {
                name: Some("Master".to_owned()),
                has_pin: Some(master_has_pin),
                ..ProfileData::default()
            },
        )];
        if include_sub {
            entries.push((
                "sub-2".to_owned(),
                ProfileData {
                    name: Some("Kids".to_owned()),
                    has_pin: Some(sub_has_pin),
                    ..ProfileData::default()
                },
            ));
        }
        user.premium_prefs = Some(PremiumPrefs {
            user_profiles: Some(entries.into_iter().collect()),
            ..PremiumPrefs::default()
        });
        Profile {
            auth: Some(Auth {
                key: stremio_core::types::profile::AuthKey("key".to_owned()),
                user,
            }),
            ..Profile::default()
        }
    }

    fn ctx_for(profile: Profile) -> Ctx {
        use stremio_core::types::{
            content_settings::ContentSettingsBucket, events::DismissedEventsBucket,
            library::LibraryBucket, notifications::NotificationsBucket,
            search_history::SearchHistoryBucket, server_urls::ServerUrlsBucket,
            stream_presets::StreamPresetsBucket, streams::StreamsBucket,
        };

        let uid = profile.uid();
        Ctx::new(
            profile,
            LibraryBucket::new(uid.clone(), vec![]),
            StreamsBucket::new(uid.clone()),
            ContentSettingsBucket::new(uid.clone()),
            StreamPresetsBucket::new(uid.clone()),
            ServerUrlsBucket::new::<DesktopEnv>(uid.clone()),
            NotificationsBucket::new::<DesktopEnv>(uid.clone(), vec![]),
            SearchHistoryBucket::new(uid.clone()),
            DismissedEventsBucket::new(uid),
        )
    }

    #[test]
    fn profile_lock_fields_gate_timeout_and_eligibility() {
        // No timeout configured: disabled and ineligible even with 2 profiles.
        let profile = lock_test_profile(None, false, false, true);
        let profiles = derive_user_profiles(&profile);
        let (timeout, can_edit, eligible, last) = profile_lock_fields(&ctx_for(profile), &profiles);
        assert_eq!(timeout, 0);
        assert!(can_edit, "master may edit the timeout");
        assert!(!eligible);
        assert_eq!(last, 0);

        // Some(0) is the upstream disabled default.
        let mut profile = lock_test_profile(None, false, false, true);
        profile.settings.profile_lock_timeout = Some(0);
        let profiles = derive_user_profiles(&profile);
        let (timeout, _, eligible, _) = profile_lock_fields(&ctx_for(profile), &profiles);
        assert_eq!(timeout, 0);
        assert!(!eligible);

        // 15 minutes with two profiles: eligible.
        let mut profile = lock_test_profile(None, false, false, true);
        profile.settings.profile_lock_timeout = Some(900_000);
        let profiles = derive_user_profiles(&profile);
        let (timeout, can_edit, eligible, _) = profile_lock_fields(&ctx_for(profile), &profiles);
        assert_eq!(timeout, 900_000);
        assert!(can_edit);
        assert!(eligible);

        // Sub-profile active: same device timeout, but cannot edit it.
        let mut profile = lock_test_profile(Some("master-1"), false, false, true);
        profile.settings.profile_lock_timeout = Some(900_000);
        let profiles = derive_user_profiles(&profile);
        let (_, can_edit, eligible, _) = profile_lock_fields(&ctx_for(profile), &profiles);
        assert!(!can_edit, "sub-profiles cannot change the shared timeout");
        assert!(eligible);

        // Single profile without PIN: nothing to lock between.
        let mut profile = lock_test_profile(None, false, false, false);
        profile.settings.profile_lock_timeout = Some(900_000);
        let profiles = derive_user_profiles(&profile);
        let (_, _, eligible, _) = profile_lock_fields(&ctx_for(profile), &profiles);
        assert!(!eligible);

        // Single PIN-protected master profile: lockable.
        let mut profile = lock_test_profile(None, true, false, false);
        profile.settings.profile_lock_timeout = Some(900_000);
        let profiles = derive_user_profiles(&profile);
        let (_, _, eligible, _) = profile_lock_fields(&ctx_for(profile), &profiles);
        assert!(eligible);
    }

    #[test]
    fn locked_selection_unlocks_locally_only_for_active_pinless_profile() {
        let sub_no_pin = lock_test_profile(Some("master-1"), false, false, true);
        assert_eq!(
            plan_locked_selection(&sub_no_pin, "sub-2", ""),
            Some(ProfileSelectionPlan::LocalUnlock)
        );

        let master_no_pin = lock_test_profile(None, false, false, true);
        assert_eq!(
            plan_locked_selection(&master_no_pin, "master-1", ""),
            Some(ProfileSelectionPlan::LocalUnlock)
        );
    }

    #[test]
    fn locked_selection_dispatches_upstream_switches() {
        // Sub-profile active with PIN: reselection verifies server-side.
        let sub_pin = lock_test_profile(Some("master-1"), false, true, true);
        assert_eq!(
            plan_locked_selection(&sub_pin, "sub-2", "4821"),
            Some(ProfileSelectionPlan::Switch {
                profile_id: Some(UserId("sub-2".to_owned())),
                pin: Some("4821".to_owned()),
            })
        );

        // Sub-profile switching back to master uses profile_id None with
        // the stored master key upstream.
        assert_eq!(
            plan_locked_selection(&sub_pin, "", "1234"),
            Some(ProfileSelectionPlan::Switch {
                profile_id: None,
                pin: Some("1234".to_owned()),
            })
        );

        // Master active switching to a sub-profile.
        let master = lock_test_profile(None, false, true, true);
        assert_eq!(
            plan_locked_selection(&master, "sub-2", "4821"),
            Some(ProfileSelectionPlan::Switch {
                profile_id: Some(UserId("sub-2".to_owned())),
                pin: Some("4821".to_owned()),
            })
        );
    }

    #[test]
    fn locked_selection_on_master_with_pin_switches_by_master_id() {
        // The trap case: already on the master account (upstream
        // master_key is None), so profile_id None would fail with
        // UserNotLoggedIn. The plan must select the master by its own
        // id so upstream authenticate_profile verifies the PIN.
        let master_pin = lock_test_profile(None, true, false, true);
        assert_eq!(
            plan_locked_selection(&master_pin, "master-1", "9999"),
            Some(ProfileSelectionPlan::SwitchToMasterById {
                master_id: UserId("master-1".to_owned()),
                pin: Some("9999".to_owned()),
            })
        );
        // Empty selection also resolves to the master tile.
        assert_eq!(
            plan_locked_selection(&master_pin, "", "9999"),
            Some(ProfileSelectionPlan::SwitchToMasterById {
                master_id: UserId("master-1".to_owned()),
                pin: Some("9999".to_owned()),
            })
        );
    }

    #[test]
    fn locked_selection_signed_out_has_no_plan() {
        assert_eq!(
            plan_locked_selection(&Profile::default(), "sub-2", ""),
            None
        );
    }

    #[test]
    fn idle_lock_expired_boundaries() {
        assert!(
            idle_lock_expired(10_000, 5_000, 4_000),
            "6000ms idle >= 5000ms"
        );
        assert!(
            idle_lock_expired(10_000, 5_000, 5_000),
            "exactly at the boundary locks"
        );
        assert!(!idle_lock_expired(10_000, 5_000, 5_001));
        assert!(
            !idle_lock_expired(10_000, 0, 4_000),
            "disabled never expires"
        );
        assert!(
            !idle_lock_expired(10_000, 5_000, 0),
            "no recorded activity never expires"
        );
    }

    #[test]
    fn project_snapshot_fallback_requires_authentication() {
        use stremio_core::types::content_settings::ContentSettingsBucket;

        let stale = UserProfile {
            id: UserId("sub-2".to_owned()),
            name: "Kids".to_owned(),
            has_pin: true,
            can_manage_addons: false,
            locked: true,
            avatar: Some(3),
            gravatar: Some("hash".to_owned()),
            is_master: Some(false),
            selected: None,
            addons: None,
            content_settings: None,
        };

        // Signed out: the still-loaded manager list must not be projected.
        let mut signed_out =
            crate::app_model::test_model(Profile::default(), ContentSettingsBucket::new(None));
        signed_out.profiles_manager.profiles = vec![stale.clone()];
        assert!(
            project_snapshot(&signed_out).profiles.is_empty(),
            "signed-out snapshots never fall back to stale manager profiles"
        );

        // Signed in without premium prefs: the fallback still applies.
        let mut profile = lock_test_profile(None, false, false, false);
        profile
            .auth
            .as_mut()
            .expect("signed-in fixture")
            .user
            .premium_prefs = None;
        let mut signed_in = crate::app_model::test_model(profile, ContentSettingsBucket::new(None));
        signed_in.profiles_manager.profiles = vec![stale];
        let snapshot = project_snapshot(&signed_in);
        assert_eq!(snapshot.profiles.len(), 1);
        assert_eq!(snapshot.profiles[0].id, "sub-2");
    }

    #[test]
    fn profile_activity_persistence_throttle() {
        assert!(!should_persist_profile_activity(100_000, 99_000, false));
        assert!(!should_persist_profile_activity(158_999, 99_000, false));
        assert!(should_persist_profile_activity(159_000, 99_000, false));
        assert!(
            should_persist_profile_activity(100_000, 99_000, true),
            "forced always persists"
        );
        assert!(
            should_persist_profile_activity(100_000, 0, false),
            "first write persists"
        );
    }

    #[test]
    fn switch_in_flight_window_expires() {
        let started = 100_000;
        assert!(
            !crate::ui_state::switch_in_flight_at(100_000, 0),
            "never started"
        );
        assert!(crate::ui_state::switch_in_flight_at(started, started));
        assert!(crate::ui_state::switch_in_flight_at(
            started + 44_999,
            started
        ));
        assert!(!crate::ui_state::switch_in_flight_at(
            started + 45_000,
            started
        ));
        assert!(
            crate::ui_state::switch_in_flight_at(started - 1, started),
            "a backwards clock keeps the marker (fail-safe refusal)"
        );
    }

    #[test]
    fn unlocked_switch_targets_master_by_id_only_from_master() {
        let uid = |id: &str| Some(UserId(id.to_owned()));
        let master = lock_test_profile(None, true, true, true);
        // Already on master: by-id and empty both dispatch Some(master_id)
        // so upstream verifies the PIN instead of the (None, None)
        // UserNotLoggedIn fallthrough.
        assert_eq!(
            unlocked_switch_target(&master, "master-1", "9999"),
            (uid("master-1"), Some("9999".to_owned()))
        );
        assert_eq!(
            unlocked_switch_target(&master, "", " 9999 "),
            (uid("master-1"), Some("9999".to_owned())),
            "empty target resolves to master and the PIN is trimmed like on create"
        );
        assert_eq!(
            unlocked_switch_target(&master, "sub-2", "4821"),
            (uid("sub-2"), Some("4821".to_owned()))
        );

        let sub = lock_test_profile(Some("master-1"), true, true, true);
        // From a sub-profile, master is None (upstream switch_to_master).
        assert_eq!(
            unlocked_switch_target(&sub, "master-1", "1234"),
            (None, Some("1234".to_owned()))
        );
        assert_eq!(
            unlocked_switch_target(&sub, "", "1234"),
            (None, Some("1234".to_owned()))
        );
        assert_eq!(
            unlocked_switch_target(&sub, "sub-2", ""),
            (uid("sub-2"), None)
        );

        // Signed out: passthrough (upstream emits UserNotLoggedIn).
        assert_eq!(
            unlocked_switch_target(&Profile::default(), "sub-2", " 1 "),
            (uid("sub-2"), Some("1".to_owned()))
        );
        assert_eq!(
            unlocked_switch_target(&Profile::default(), "", ""),
            (None, None)
        );
    }

    #[test]
    fn locked_selection_never_locally_unlocks_unknown_or_pin_supplied() {
        // Supplied PIN always verifies upstream, even when the local
        // snapshot claims the active profile is pinless.
        let master_no_pin = lock_test_profile(None, false, false, true);
        assert_eq!(
            plan_locked_selection(&master_no_pin, "master-1", "9999"),
            Some(ProfileSelectionPlan::SwitchToMasterById {
                master_id: UserId("master-1".to_owned()),
                pin: Some("9999".to_owned()),
            })
        );
        let sub_no_pin = lock_test_profile(Some("master-1"), false, false, true);
        assert_eq!(
            plan_locked_selection(&sub_no_pin, "sub-2", "4821"),
            Some(ProfileSelectionPlan::Switch {
                profile_id: Some(UserId("sub-2".to_owned())),
                pin: Some("4821".to_owned()),
            })
        );

        // Missing premium prefs: the derived list is empty, so "no entry"
        // must not be read as pinless — go upstream where the server is
        // authoritative about the PIN.
        let mut unknown_master = lock_test_profile(None, true, false, true);
        unknown_master
            .auth
            .as_mut()
            .expect("signed-in fixture")
            .user
            .premium_prefs = None;
        assert_eq!(
            plan_locked_selection(&unknown_master, "master-1", ""),
            Some(ProfileSelectionPlan::SwitchToMasterById {
                master_id: UserId("master-1".to_owned()),
                pin: None,
            }),
            "unknown PIN state on the active master still verifies upstream"
        );
        assert_eq!(
            plan_locked_selection(&unknown_master, "sub-2", ""),
            Some(ProfileSelectionPlan::Switch {
                profile_id: Some(UserId("sub-2".to_owned())),
                pin: None,
            })
        );
    }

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

    struct ProfilesControllerFixture {
        controller: ProfilesManagerController,
        events: Arc<Mutex<Vec<UiEvent>>>,
        ui_state: Arc<AppUiState>,
        _receiver: futures_channel::mpsc::Receiver<
            stremio_core::runtime::RuntimeEvent<DesktopEnv, AppModel>,
        >,
    }

    fn make_profiles_controller(profile: Profile) -> ProfilesControllerFixture {
        use stremio_core::types::content_settings::ContentSettingsBucket;

        let model = crate::app_model::test_model(profile, ContentSettingsBucket::new(None));
        let (runtime, receiver) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        let events = Arc::new(Mutex::new(Vec::new()));
        let ui = UiHandle::new(RecordingSink(Arc::clone(&events)));
        let ui_state = Arc::new(AppUiState::new());
        let controller =
            ProfilesManagerController::new(Arc::new(runtime), ui, Arc::clone(&ui_state));
        ProfilesControllerFixture {
            controller,
            events,
            ui_state,
            _receiver: receiver,
        }
    }

    fn recorded(events: &Arc<Mutex<Vec<UiEvent>>>) -> Vec<UiEvent> {
        events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn manager_error(events: &Arc<Mutex<Vec<UiEvent>>>) -> Option<String> {
        recorded(events).into_iter().find_map(|event| match event {
            UiEvent::ProfileManagerError(message) if !message.is_empty() => Some(message),
            _ => None,
        })
    }

    #[test]
    fn create_profile_refused_while_another_operation_in_flight() {
        let fixture = make_profiles_controller(lock_test_profile(None, false, false, true));
        assert!(fixture.ui_state.begin_profile_manager_operation());
        fixture
            .controller
            .create_profile("Second", false, "", true, 1, "");
        let error = manager_error(&fixture.events).expect("refusal error");
        assert!(error.contains("already in progress"), "{error}");
        assert!(
            fixture.ui_state.profile_manager_operation_in_flight(),
            "the refused create must not steal or release the first claim"
        );
        assert!(fixture.ui_state.consume_profile_manager_operation());
    }

    #[test]
    fn management_refused_signed_out_and_for_sub_profile_create() {
        let signed_out = make_profiles_controller(Profile::default());
        signed_out
            .controller
            .create_profile("X", false, "", true, 0, "");
        let error = manager_error(&signed_out.events).expect("signed-out refusal");
        assert!(error.contains("Sign in"), "{error}");
        assert!(
            !signed_out.ui_state.profile_manager_operation_in_flight(),
            "a locally refused create claims no operation"
        );

        let sub = make_profiles_controller(lock_test_profile(Some("master-1"), false, false, true));
        sub.controller.create_profile("X", false, "", true, 0, "");
        let error = manager_error(&sub.events).expect("sub-profile refusal");
        assert!(error.contains("master account"), "{error}");
        assert!(!sub.ui_state.profile_manager_operation_in_flight());
    }

    #[test]
    fn delete_profile_refuses_master_and_active_profile() {
        let master = make_profiles_controller(lock_test_profile(None, false, false, true));
        master.controller.delete_profile("master-1");
        let error = manager_error(&master.events).expect("master delete refusal");
        assert!(error.contains("master account"), "{error}");
        assert!(!master.ui_state.profile_manager_operation_in_flight());

        let sub = make_profiles_controller(lock_test_profile(Some("master-1"), false, false, true));
        sub.controller.delete_profile("sub-2");
        let error = manager_error(&sub.events).expect("active delete refusal");
        assert!(error.contains("Switch to a different profile"), "{error}");
        assert!(!sub.ui_state.profile_manager_operation_in_flight());
    }

    #[test]
    fn per_profile_addon_mutation_refused_when_active_profile_addons_locked() {
        let mut locked_master = lock_test_profile(None, false, false, true);
        locked_master.addons_locked = true;
        let fixture = make_profiles_controller(locked_master);
        fixture
            .controller
            .install_addon_for_profile("sub-2", "https://example.com/manifest.json".to_owned());
        let error = manager_error(&fixture.events).expect("locked install refusal");
        assert!(error.contains("cannot manage add-ons"), "{error}");
        assert!(!fixture.ui_state.profile_manager_operation_in_flight());

        fixture
            .controller
            .uninstall_addon_for_profile("sub-2", "https://example.com/manifest.json");
        let error = manager_error(&fixture.events).expect("locked uninstall refusal");
        assert!(error.contains("cannot manage add-ons"), "{error}");
        assert!(!fixture.ui_state.profile_manager_operation_in_flight());
    }

    #[test]
    fn manual_lock_on_single_pinless_profile_reports_error() {
        let fixture = make_profiles_controller(lock_test_profile(None, false, false, false));
        fixture.controller.lock_profile();
        assert!(!fixture.ui_state.profile_picker_locked());
        let error = manager_error(&fixture.events).expect("lock refusal error");
        assert!(error.contains("more than one profile"), "{error}");
    }

    #[test]
    fn switch_refused_while_operation_in_flight_or_signing_in() {
        let busy = make_profiles_controller(lock_test_profile(None, false, true, true));
        assert!(busy.ui_state.begin_profile_manager_operation());
        busy.controller.switch_profile("sub-2", "4821");
        let error = manager_error(&busy.events).expect("busy switch refusal");
        assert!(error.contains("already in progress"), "{error}");
        assert!(busy.ui_state.consume_profile_manager_operation());

        let signing_in = make_profiles_controller(lock_test_profile(None, false, true, true));
        assert!(
            signing_in
                .ui_state
                .begin_auth(stremio_core::types::api::AuthRequest::Login {
                    email: "viewer@example.com".to_owned(),
                    password: "secret".to_owned(),
                    facebook: false,
                })
        );
        signing_in.controller.switch_profile("sub-2", "4821");
        let error = manager_error(&signing_in.events).expect("sign-in switch refusal");
        assert!(error.contains("sign-in"), "{error}");
        assert!(
            !signing_in.ui_state.profile_manager_operation_in_flight(),
            "a refused switch claims no operation"
        );
    }

    /// Serves each queued body as one HTTP/1.1 JSON response on its own
    /// connection, in order. Upstream `DesktopEnv` fetches the hardcoded
    /// `https://api.strem.io`, so these wire-level tests fetch the same
    /// envelopes with `reqwest` directly and deserialize into the pinned
    /// upstream types — exercising exactly the byte shapes core would
    /// accept or reject, without depending on the live API.
    async fn serve_bodies(bodies: Vec<String>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock api server");
        let addr = listener.local_addr().expect("mock api addr");
        tokio::spawn(async move {
            for body in bodies {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut request = vec![0_u8; 8192];
                let _ = stream.read(&mut request).await;
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        format!("http://{addr}/")
    }

    fn upstream_user_value(id: &str, parent_id: Option<&str>) -> serde_json::Value {
        let mut user = serde_json::json!({
            "_id": id,
            "email": "master@example.com",
            "lastModified": "2024-01-01T00:00:00Z",
            "dateRegistered": "2024-01-01T00:00:00Z",
            "gdpr_consent": {"tos": true, "privacy": true, "marketing": false}
        });
        if let Some(parent_id) = parent_id {
            user["parent_id"] = serde_json::json!(parent_id);
        }
        user
    }

    #[tokio::test]
    async fn mock_api_wrong_pin_error_and_success_envelopes() {
        use stremio_core::types::api::{APIError, APIResult, AuthenticateProfileResponse};

        // Wrong PIN: the {error:{message,code}} envelope core maps to
        // Event::Error for ProfileSwitched.
        let url = serve_bodies(vec![
            r#"{"error":{"message":"Invalid PIN","code":401}}"#.to_owned(),
        ])
        .await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<AuthenticateProfileResponse> =
            serde_json::from_str(&text).expect("error envelope parses");
        match parsed {
            APIResult::Err(APIError { message, code }) => {
                assert_eq!(message, "Invalid PIN");
                assert_eq!(code, 401);
            }
            APIResult::Ok(_) => panic!("expected the wrong-PIN error envelope"),
        }

        // Correct PIN: {authKey,user} with the sub-profile's parent link.
        let body = serde_json::json!({
            "result": {
                "authKey": "sub-key",
                "user": upstream_user_value("sub-2", Some("master-1")),
            }
        })
        .to_string();
        let url = serve_bodies(vec![body]).await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<AuthenticateProfileResponse> =
            serde_json::from_str(&text).expect("success envelope parses");
        match parsed {
            APIResult::Ok(response) => {
                assert_eq!(response.user.id, UserId("sub-2".to_owned()));
                assert_eq!(response.user.parent_id, Some(UserId("master-1".to_owned())));
                assert_eq!(response.auth_key.0, "sub-key");
            }
            APIResult::Err(error) => panic!("expected success, got {error:?}"),
        }
    }

    #[tokio::test]
    async fn mock_api_malformed_envelopes_are_rejected() {
        use stremio_core::types::api::{APIResult, AuthenticateProfileResponse};

        let cases: Vec<String> = vec![
            // Missing authKey in an otherwise successful result.
            serde_json::json!({"result": {"user": upstream_user_value("sub-2", None)}})
                .to_string(),
            // Both error and result present.
            r#"{"error":{"message":"x","code":1},"result":[]}"#.to_owned(),
            // Null error alongside a valid result.
            r#"{"error":null,"result":[]}"#.to_owned(),
            // User missing the required gdpr_consent.
            serde_json::json!({"result": {"authKey": "k", "user": {"_id": "u", "email": "e@x.c", "lastModified": "2024-01-01T00:00:00Z", "dateRegistered": "2024-01-01T00:00:00Z"}}})
                .to_string(),
            // Not JSON at all.
            "not json".to_owned(),
        ];
        for body in cases {
            let url = serve_bodies(vec![body.clone()]).await;
            let text = reqwest::get(&url)
                .await
                .expect("mock fetch")
                .text()
                .await
                .expect("mock body");
            let parsed = serde_json::from_str::<APIResult<AuthenticateProfileResponse>>(&text);
            assert!(parsed.is_err(), "malformed body must not parse: {body}");
        }
    }

    #[tokio::test]
    async fn mock_api_partial_sync_export_and_link_schemas() {
        use stremio_core::types::api::{
            APIResult, CollectionResponse, DataExportResponse, LinkCodeResponse, LinkDataResponse,
            ProfilesAddonsResponse,
        };

        // Addon collection pull (partial sync source 1).
        let addon = crate::models::fixture_addon(
            "https://addon.example/manifest.json",
            "Addon",
            serde_json::json!([]),
        );
        let body = serde_json::json!({
            "result": {
                "addons": [serde_json::to_value(&addon).expect("addon value")],
                "lastModified": "2024-01-01T00:00:00.000Z"
            }
        })
        .to_string();
        let url = serve_bodies(vec![body]).await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<CollectionResponse> =
            serde_json::from_str(&text).expect("collection parses");
        match parsed {
            APIResult::Ok(collection) => assert_eq!(collection.addons.len(), 1),
            APIResult::Err(error) => panic!("expected collection, got {error:?}"),
        }

        // Batch profile addons (partial sync source 2): empty addons for a
        // profile must parse (upstream treats it as "not fetched" upstream
        // of this layer, not as a wire error).
        let url = serve_bodies(vec![
            r#"{"result":{"profiles":{"sub-2":{"addons":[]}}}}"#.to_owned(),
        ])
        .await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<ProfilesAddonsResponse> =
            serde_json::from_str(&text).expect("profiles addons parses");
        match parsed {
            APIResult::Ok(response) => {
                assert_eq!(response.profiles["sub-2"].addons.len(), 0);
                assert!(response.profiles["sub-2"].catalog_weights.is_none());
            }
            APIResult::Err(error) => panic!("expected profiles, got {error:?}"),
        }

        // Data export mint.
        let url = serve_bodies(vec![r#"{"result":{"exportId":"exp-1"}}"#.to_owned()]).await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<DataExportResponse> =
            serde_json::from_str(&text).expect("data export parses");
        match parsed {
            APIResult::Ok(response) => assert_eq!(response.export_id, "exp-1"),
            APIResult::Err(error) => panic!("expected export, got {error:?}"),
        }

        // Link code + link data.
        let url = serve_bodies(vec![
            r#"{"result":{"code":"123456","link":"https://www.strem.io/link/123456","qrcode":"data:image/png;base64,x"}}"#
                .to_owned(),
        ])
        .await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<LinkCodeResponse> =
            serde_json::from_str(&text).expect("link code parses");
        match parsed {
            APIResult::Ok(response) => assert_eq!(response.code, "123456"),
            APIResult::Err(error) => panic!("expected link code, got {error:?}"),
        }

        let url = serve_bodies(vec![r#"{"result":{"authKey":"link-key"}}"#.to_owned()]).await;
        let text = reqwest::get(&url)
            .await
            .expect("mock fetch")
            .text()
            .await
            .expect("mock body");
        let parsed: APIResult<LinkDataResponse> =
            serde_json::from_str(&text).expect("link data parses");
        match parsed {
            APIResult::Ok(LinkDataResponse::AuthKey(key)) => {
                assert_eq!(key.auth_key, "link-key");
            }
            APIResult::Err(error) => panic!("expected link data, got {error:?}"),
        }
    }
}
