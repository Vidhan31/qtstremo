//! UI-agnostic mirror of presentation-relevant state tracked in `client-core`.
//!
//! Replacing `ui.get_*()` calls with this state allows `client-core` to diff,
//! filter, and project models completely off the UI thread with zero coupling
//! to Qt QML.

use std::{
    collections::{VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use stremio_core::types::{api::AuthRequest, profile::AuthKey};

const PROFILE_SWITCH_TIMEOUT_MS: i64 = 45_000;

pub(crate) fn switch_in_flight_at(now_ms: i64, started_ms: i64) -> bool {
    started_ms > 0 && now_ms.saturating_sub(started_ms) < PROFILE_SWITCH_TIMEOUT_MS
}

/// Distinguishes which cloud-profile manager operation currently holds the
/// single in-flight claim so unrelated upstream events cannot settle it or
/// drop another operation's pending cleanup scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileManagerOperationKind {
    UserMutation,
    Switch,
    AddonSync,
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingProfileDeletion {
    pub scope: String,
    pub owner_uid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProfileManagerOperation {
    id: u64,
    kind: ProfileManagerOperationKind,
    addon_sync_transport_url: Option<String>,
}

#[derive(Debug)]
pub struct AppUiState {
    continue_watching_mode: AtomicBool,
    pending_continue_watching_entry: AtomicBool,
    addon_details_open: AtomicBool,
    guest_mode: AtomicBool,
    profile_addons_sync: Mutex<ProfileAddonsSyncState>,
    profile_manager_operation: Mutex<Option<ProfileManagerOperation>>,
    next_profile_manager_operation_id: AtomicU64,
    /// Desktop scope and owning account UID of a profile whose cloud
    /// deletion is still pending; its local settings are cleaned up
    /// only once the deletion is confirmed against an authoritative
    /// profile list for that account, and discarded on switch/logout.
    pending_deleted_profile_scope: Mutex<Option<PendingProfileDeletion>>,
    profile_switch_started_ms: AtomicI64,
    /// The in-flight profile switch targets the already-loaded
    /// profile, so upstream may settle it offline (core 0.71) with a
    /// bare `ProfileSwitched` event and no add-on pull. Set at switch
    /// dispatch, taken by the switch handler.
    profile_switch_to_loaded_profile: AtomicBool,
    profile_picker_open: AtomicBool,
    profile_picker_locked: AtomicBool,
    /// Latest user-activity timestamp (epoch ms) for the idle lock,
    /// whether or not it has been persisted yet.
    profile_lock_last_activity_ms: Mutex<i64>,
    /// Last activity timestamp actually persisted into profile settings.
    profile_lock_last_persisted_ms: Mutex<i64>,
    auth: Mutex<AuthState>,
    user_pull: Mutex<UserPullState>,
    last_sync_started: Mutex<Option<Instant>>,
    local_search: Mutex<LocalSearchQueryState>,
    addons_search_query: Mutex<String>,
    event_modal_addon_manifest_url: Mutex<String>,
    content_settings_target_profile: Mutex<Option<String>>,
    /// Profile identity (`None` = active profile) submitted with each
    /// cloud-bound content-settings save still awaiting completion, in
    /// submission order. Upstream cloud completions carry no profile id,
    /// so this queue is what binds a completion to the profile whose
    /// save produced it.
    content_settings_cloud_saves: Mutex<VecDeque<Option<String>>>,
}

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a distinct phase of the serialized add-on pull lifecycle"
)]
struct ProfileAddonsSyncState {
    /// Monotonic ID of the current pending sync, incremented on every
    /// `begin_profile_addons_sync`. Settlement carries the ID observed
    /// when the board plan was checked, so a projector working from an
    /// older sync cannot settle a newer one that began meanwhile.
    sync_id: u64,
    pending: bool,
    /// True only once the pull belonging to this sync has been dispatched.
    /// Completions arriving while unarmed belong to an earlier pull and
    /// must not settle this sync.
    armed: bool,
    /// The armed pull's completion was consumed, but the board plan may not
    /// reflect the refreshed add-ons yet. Settlement waits for the plan.
    pull_completed: bool,
    /// An add-on pull (profile or standalone) is dispatched and its
    /// completion has not been consumed yet. Pulls are serialized behind
    /// this flag so a completion can only belong to the dispatched pull.
    in_flight: bool,
    /// Account key recorded when the in-flight pull was dispatched.
    /// Core discards a pull's result when the installed account's key
    /// no longer matches, so this distinguishes a suppressed outgoing
    /// completion from one still to come.
    in_flight_key: PullAccountKey,
    /// A superseded pull whose completion core will still emit (same
    /// account key as the replacement pull). The replacement pull stays
    /// queued until this completion is consumed as retired.
    retired_in_flight: bool,
    /// Account key the retired pull was dispatched under. If a later
    /// account change installs a different key, core suppresses the
    /// retired pull's completion too, so the claim must be dropped
    /// instead of waiting for a completion that will never arrive.
    retired_key: PullAccountKey,
    /// A pull requested while another was in flight, dispatched by the
    /// event loop once the in-flight completion is consumed.
    queued_pull: Option<QueuedAddonPull>,
}

/// Account key a claimed add-on pull will read in core.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
enum PullAccountKey {
    /// Not recorded yet (queued pull claimed, dispatch not yet noted).
    #[default]
    Unknown,
    /// Guest pull (no account key).
    Guest,
    /// Pull under this account key.
    Key(AuthKey),
}

impl From<Option<AuthKey>> for PullAccountKey {
    fn from(key: Option<AuthKey>) -> Self {
        match key {
            Some(key) => Self::Key(key),
            None => Self::Guest,
        }
    }
}

/// An add-on pull deferred until the in-flight pull's completion is consumed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueuedAddonPull {
    /// Pull owned by the pending profile sync; dispatching it arms the sync.
    Profile,
    /// Standalone refresh pull (manual sync).
    Standalone,
}

/// Outcome of consuming one add-on pull completion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AddonPullCompletion {
    /// The completion settled profile add-on loading enough to reproject
    /// the board (immediately on failure, or awaiting the refreshed plan
    /// on success).
    pub board_sync_needed: bool,
    /// A pull deferred behind this one, now claimed; the caller dispatches it.
    pub queued_pull: Option<QueuedAddonPull>,
}

/// Outcome of settling a profile add-on sync by the ID whose
/// completed pull the caller checked (see
/// [`AppUiState::settle_profile_addons_sync_for`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileAddonsSyncSettlement {
    /// This caller settled the sync now.
    Settled,
    /// The same sync was already settled (e.g. by a concurrent
    /// projector); the caller's projection remains valid.
    AlreadySettled,
    /// A newer sync superseded the caller's sync; its projection is
    /// stale and must be discarded before it reaches the UI.
    Superseded,
}

/// Takes the queued pull (if any) and claims it as the next in-flight pull.
fn take_queued_pull(state: &mut ProfileAddonsSyncState) -> Option<QueuedAddonPull> {
    let queued = state.queued_pull.take()?;
    let effective = match queued {
        QueuedAddonPull::Profile if state.pending => {
            state.armed = true;
            state.pull_completed = false;
            queued
        }
        // No pending sync owns a profile pull any more; dispatching it as a
        // standalone refresh still fetches the current add-ons.
        QueuedAddonPull::Profile => QueuedAddonPull::Standalone,
        queued @ QueuedAddonPull::Standalone => queued,
    };
    state.in_flight = true;
    state.in_flight_key = PullAccountKey::Unknown;
    Some(effective)
}

#[derive(Debug)]
struct PendingAuth {
    id: u64,
    request: AuthRequest,
}

/// A retired attempt, kept only so its late completion can be told
/// apart from an identical live retry's. Holds a fingerprint of the
/// request instead of the request itself: the credential-bearing
/// value must not linger in memory after the attempt's barrier is
/// released, while core still identifies completions by request
/// value, so equality has to be checked against something derived
/// from that value.
#[derive(Debug)]
struct RetiredAuth {
    id: u64,
    fingerprint: u64,
}

impl RetiredAuth {
    fn from_pending(pending: &PendingAuth) -> Self {
        Self {
            id: pending.id,
            fingerprint: auth_request_fingerprint(&pending.request),
        }
    }
}

/// Fingerprints an auth request for equality matching without
/// retaining the request. Hashes the variant discriminant and every
/// field, so two requests fingerprint alike exactly when they are
/// equal (up to hash collision). The match is exhaustive: a new
/// upstream variant must be fingerprinted here before it compiles.
fn auth_request_fingerprint(request: &AuthRequest) -> u64 {
    let mut hasher = DefaultHasher::new();
    match request {
        AuthRequest::Login {
            email,
            password,
            facebook,
        } => {
            0u8.hash(&mut hasher);
            email.hash(&mut hasher);
            password.hash(&mut hasher);
            facebook.hash(&mut hasher);
        }
        AuthRequest::Register {
            email,
            password,
            gdpr_consent,
        } => {
            1u8.hash(&mut hasher);
            email.hash(&mut hasher);
            password.hash(&mut hasher);
            gdpr_consent.tos.hash(&mut hasher);
            gdpr_consent.privacy.hash(&mut hasher);
            gdpr_consent.marketing.hash(&mut hasher);
            gdpr_consent.from.hash(&mut hasher);
        }
        AuthRequest::Facebook { token } => {
            2u8.hash(&mut hasher);
            token.hash(&mut hasher);
        }
        AuthRequest::Apple {
            token,
            sub,
            email,
            name,
        } => {
            3u8.hash(&mut hasher);
            token.hash(&mut hasher);
            sub.hash(&mut hasher);
            email.hash(&mut hasher);
            name.hash(&mut hasher);
        }
        AuthRequest::LoginWithToken { token } => {
            4u8.hash(&mut hasher);
            token.hash(&mut hasher);
        }
    }
    hasher.finish()
}

#[derive(Debug, Default)]
struct AuthState {
    pending: Option<PendingAuth>,
    cancelled: Option<PendingAuth>,
    /// Attempts whose barrier was released (logout confirmation) while
    /// their core future may still complete. Keeping a fingerprint of
    /// the request lets the first matching completion be consumed as
    /// the retired attempt's instead of completing an identical live
    /// retry, without retaining the credential itself; entries are
    /// dropped as their completions are consumed or superseded by a
    /// live success.
    retired: VecDeque<RetiredAuth>,
    /// A logout requested while a cancelled attempt is still running in
    /// core: dispatch the logout only once that attempt settles, so core
    /// cannot consume its late result as an identical retry's.
    logout_on_settle: bool,
    /// A logout was already dispatched by the cancelled attempt's
    /// settle handler. Lets a caller racing that settlement tell
    /// "already logged out" apart from "settled without a logout".
    logout_dispatched_on_settle: bool,
    next_attempt_id: u64,
}

/// Refresh user-pull slot state. Core reports completions with only
/// an account UID (success) or the still-installed profile's UID
/// (failure), so overlapping pulls cannot be told apart; serializing
/// dispatch keeps each completion correlated with its pull.
#[derive(Debug, Default)]
struct UserPullState {
    /// A tokenless refresh pull is currently in flight.
    refresh_in_flight: bool,
    /// A manual refresh retained while a pull was in flight. Kept under
    /// this lock so the claim-or-queue decision in
    /// `try_claim_refresh_user_pull` is atomic with the slot release
    /// in the consume paths: a request either queues here before the
    /// release drain, or claims the freed slot afterwards.
    pending_sync: bool,
}

/// Outcome of consuming one user-pull completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserPullCompletion {
    /// The completed pull was a tokenless refresh.
    pub completed_refresh: bool,
}

impl Default for AppUiState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppUiState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            continue_watching_mode: AtomicBool::new(false),
            pending_continue_watching_entry: AtomicBool::new(false),
            addon_details_open: AtomicBool::new(false),
            guest_mode: AtomicBool::new(false),
            profile_addons_sync: Mutex::new(ProfileAddonsSyncState::default()),
            profile_manager_operation: Mutex::new(None),
            next_profile_manager_operation_id: AtomicU64::new(1),
            pending_deleted_profile_scope: Mutex::new(None),
            profile_switch_started_ms: AtomicI64::new(0),
            profile_switch_to_loaded_profile: AtomicBool::new(false),
            profile_picker_open: AtomicBool::new(false),
            profile_picker_locked: AtomicBool::new(false),
            profile_lock_last_activity_ms: Mutex::new(0),
            profile_lock_last_persisted_ms: Mutex::new(0),
            auth: Mutex::new(AuthState::default()),
            user_pull: Mutex::new(UserPullState::default()),
            last_sync_started: Mutex::new(None),
            local_search: Mutex::new(LocalSearchQueryState::default()),
            addons_search_query: Mutex::new(String::new()),
            event_modal_addon_manifest_url: Mutex::new(String::new()),
            content_settings_target_profile: Mutex::new(None),
            content_settings_cloud_saves: Mutex::new(VecDeque::new()),
        }
    }

    /// Sub-profile whose content settings are being edited on behalf of
    /// the master account, if any; `None` edits the active profile.
    #[must_use]
    pub fn content_settings_edit_target(&self) -> Option<String> {
        self.content_settings_target_profile
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_content_settings_edit_target(&self, target: Option<String>) {
        *self
            .content_settings_target_profile
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = target;
    }

    /// Records the profile a cloud-bound content-settings save was
    /// submitted for (`None` = active profile). Only saves that will
    /// produce a cloud completion are recorded; see
    /// [`Self::take_content_settings_cloud_save`].
    pub fn note_content_settings_cloud_save(&self, target: Option<String>) {
        self.content_settings_cloud_saves
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back(target);
    }

    /// Takes the profile identity of the oldest submitted save whose
    /// cloud completion has not been consumed yet. The outer `None`
    /// means no submitted save is outstanding, so the completion did not
    /// come from a recorded save and the caller falls back to the
    /// current editor target; `Some(None)` is an active-profile save.
    #[must_use]
    pub fn take_content_settings_cloud_save(&self) -> Option<Option<String>> {
        self.content_settings_cloud_saves
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "this stores the binary continue-watching mode exposed by the UI"
    )]
    pub fn set_continue_watching_mode(&self, enabled: bool) {
        self.continue_watching_mode
            .store(enabled, Ordering::Release);
    }

    #[must_use]
    pub fn continue_watching_mode(&self) -> bool {
        self.continue_watching_mode.load(Ordering::Acquire)
    }

    pub fn mark_continue_watching_tab_entry(&self) {
        self.pending_continue_watching_entry
            .store(true, Ordering::Release);
    }

    #[must_use]
    pub fn take_continue_watching_tab_entry(&self) -> bool {
        self.pending_continue_watching_entry
            .swap(false, Ordering::AcqRel)
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "this stores the binary open state of the addon details drawer"
    )]
    pub fn set_addon_details_open(&self, open: bool) {
        self.addon_details_open.store(open, Ordering::Release);
    }

    #[must_use]
    pub fn addon_details_open(&self) -> bool {
        self.addon_details_open.load(Ordering::Acquire)
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "this stores the binary guest-mode state from authentication transitions"
    )]
    pub fn set_guest_mode(&self, guest: bool) {
        self.guest_mode.store(guest, Ordering::Release);
    }

    #[must_use]
    pub fn guest_mode(&self) -> bool {
        self.guest_mode.load(Ordering::Acquire)
    }

    /// Records whether the cloud profile picker is currently open, so a
    /// profile-manager failure arriving as a generic user pull/push error
    /// can be attributed to the picker instead of the global error surface.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "this stores the binary picker-open state exposed by the UI"
    )]
    pub fn set_profile_picker_open(&self, open: bool) {
        self.profile_picker_open.store(open, Ordering::Release);
    }

    #[must_use]
    pub fn profile_picker_open(&self) -> bool {
        self.profile_picker_open.load(Ordering::Acquire)
    }

    /// Records whether the picker is in idle/manual lock mode. While
    /// locked, closing the picker is refused and profile management
    /// mutations are blocked.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "this stores the binary picker-locked state exposed by the UI"
    )]
    pub fn set_profile_picker_locked(&self, locked: bool) {
        self.profile_picker_locked.store(locked, Ordering::Release);
    }

    #[must_use]
    pub fn profile_picker_locked(&self) -> bool {
        self.profile_picker_locked.load(Ordering::Acquire)
    }

    /// Notes user activity at `now_ms` (epoch ms). The stored timestamp
    /// never moves backwards, so a corrected system clock cannot extend
    /// the idle window. Returns the stored timestamp.
    pub fn note_profile_activity(&self, now_ms: i64) -> i64 {
        let mut last = self
            .profile_lock_last_activity_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if now_ms > *last {
            *last = now_ms;
        }
        *last
    }

    #[must_use]
    pub fn profile_lock_last_activity_ms(&self) -> i64 {
        *self
            .profile_lock_last_activity_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[must_use]
    pub fn profile_lock_last_persisted_ms(&self) -> i64 {
        *self
            .profile_lock_last_persisted_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Marks `now_ms` as persisted into profile settings. Like the
    /// activity timestamp itself this never moves backwards: a stale
    /// writer finishing late (or a corrected clock) must not rewind the
    /// throttle baseline and cause a redundant settings write.
    pub fn note_profile_lock_persisted(&self, now_ms: i64) {
        let mut last = self
            .profile_lock_last_persisted_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if now_ms > *last {
            *last = now_ms;
        }
    }

    /// Forgets all idle-lock activity timestamps (logout).
    pub fn reset_profile_lock_activity(&self) {
        *self
            .profile_lock_last_activity_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
        *self
            .profile_lock_last_persisted_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
    }

    /// Claims the single in-flight cloud-profile manager operation
    /// (create/update/delete). Returns `false` when one is already in
    /// flight, mirroring the frontend's pending-operation guard.
    pub fn begin_profile_manager_operation(&self) -> bool {
        self.begin_profile_manager_operation_kind(ProfileManagerOperationKind::UserMutation)
            .is_some()
    }

    /// Claims the single in-flight cloud-profile manager operation with an
    /// explicit operation kind and returns its unique non-zero ID, or `None`
    /// when another operation is already in flight.
    pub fn begin_profile_manager_operation_kind(
        &self,
        kind: ProfileManagerOperationKind,
    ) -> Option<u64> {
        let mut in_flight = self
            .profile_manager_operation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if in_flight.is_some() {
            return None;
        }
        let id = self
            .next_profile_manager_operation_id
            .fetch_add(1, Ordering::Relaxed);
        let id = if id == 0 {
            self.next_profile_manager_operation_id
                .fetch_add(1, Ordering::Relaxed)
        } else {
            id
        };
        *in_flight = Some(ProfileManagerOperation {
            id,
            kind,
            addon_sync_transport_url: None,
        });
        Some(id)
    }

    /// Records the transport URL for a claimed `AddonSync` operation
    /// just before dispatching it to upstream core. Returns `false` if
    /// the claim with `operation_id` is no longer active (for example
    /// after logout or a profile switch), preventing a stale deferred
    /// task from dispatching into a newer session.
    pub fn mark_addon_sync_dispatched(&self, operation_id: u64, transport_url: &str) -> bool {
        let mut in_flight = self
            .profile_manager_operation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(op) = in_flight.as_mut() else {
            return false;
        };
        if op.id != operation_id || op.kind != ProfileManagerOperationKind::AddonSync {
            return false;
        }
        op.addon_sync_transport_url = Some(transport_url.to_owned());
        true
    }

    /// Consumes an in-flight `AddonSync` claim only when it has already
    /// been dispatched and `transport_urls` contains its transport URL.
    /// Prevents an unrelated own-profile `AddonsPushedToAPI` event from
    /// settling a picker request while its manifest fetch is still
    /// pending or for a different add-on.
    pub fn consume_addon_sync_operation(&self, transport_urls: &[url::Url]) -> bool {
        let mut in_flight = self
            .profile_manager_operation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let matches = in_flight.as_ref().is_some_and(|op| {
            op.kind == ProfileManagerOperationKind::AddonSync
                && op
                    .addon_sync_transport_url
                    .as_deref()
                    .is_some_and(|expected| {
                        transport_urls.iter().any(|url| url.as_str() == expected)
                    })
        });
        if matches {
            let _ = in_flight.take();
            true
        } else {
            false
        }
    }

    /// Records the desktop scope and owning account UID of a profile
    /// deletion just claimed with [`Self::begin_profile_manager_operation`],
    /// so its local settings survive until the cloud deletion settles
    /// under that account.
    pub fn note_pending_profile_deletion(&self, scope: String, owner_uid: Option<String>) {
        *self
            .pending_deleted_profile_scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(PendingProfileDeletion { scope, owner_uid });
    }

    /// Takes the pending deleted-profile entry, if any. The confirmed
    /// success path takes it to run cleanup; failure paths drop or
    /// restore it depending on whether reconciliation is still valid.
    pub fn take_pending_profile_deletion(&self) -> Option<PendingProfileDeletion> {
        self.pending_deleted_profile_scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    /// Puts back a deletion previously taken with
    /// [`Self::take_pending_profile_deletion`] when its outcome is
    /// still unresolved (e.g. the deletion's follow-up user fetch
    /// failed after the cloud delete may already have succeeded), so
    /// the next successful profile list for the owning account can
    /// reconcile it. A deletion recorded in the meantime (a newer
    /// deletion) wins.
    pub fn restore_pending_profile_deletion(&self, pending_deletion: PendingProfileDeletion) {
        let mut pending = self
            .pending_deleted_profile_scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_none() {
            *pending = Some(pending_deletion);
        }
    }

    /// Consumes the in-flight manager operation claim. Returns whether an
    /// operation was in flight, so the caller can attribute a completion
    /// or failure to that operation exactly once. Consuming also drops
    /// any pending deleted-profile scope (even if a prior error already
    /// released the claim), so a switch or sign-out never leaks a
    /// deletion scope into another account context.
    pub fn consume_profile_manager_operation(&self) -> bool {
        let consumed = {
            let mut in_flight = self
                .profile_manager_operation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            in_flight.take()
        };
        let _ = self.take_pending_profile_deletion();
        consumed.is_some()
    }

    /// Consumes the in-flight manager operation claim only if its kind
    /// matches `expected`. Leaves unrelated operations and any pending
    /// deleted-profile scope untouched.
    pub fn consume_profile_manager_operation_kind(
        &self,
        expected: ProfileManagerOperationKind,
    ) -> bool {
        let consumed = {
            let mut in_flight = self
                .profile_manager_operation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if in_flight.as_ref().is_some_and(|op| op.kind == expected) {
                in_flight.take()
            } else {
                None
            }
        };
        if matches!(
            consumed,
            Some(ProfileManagerOperation {
                kind: ProfileManagerOperationKind::UserMutation,
                ..
            })
        ) {
            let _ = self.take_pending_profile_deletion();
        }
        consumed.is_some()
    }

    /// Consumes the in-flight manager operation claim only if its ID matches
    /// `id`, preventing a stale async failure from clearing a successor's
    /// claim.
    pub fn consume_profile_manager_operation_id(&self, id: u64) -> bool {
        let consumed = {
            let mut in_flight = self
                .profile_manager_operation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if in_flight.as_ref().is_some_and(|op| op.id == id) {
                in_flight.take()
            } else {
                None
            }
        };
        if matches!(
            consumed,
            Some(ProfileManagerOperation {
                kind: ProfileManagerOperationKind::UserMutation,
                ..
            })
        ) {
            let _ = self.take_pending_profile_deletion();
        }
        consumed.is_some()
    }

    #[must_use]
    pub fn profile_manager_operation_in_flight(&self) -> bool {
        self.profile_manager_operation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    pub fn mark_profile_switch_started(&self) {
        let now_ms = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis()),
        )
        .unwrap_or(i64::MAX);
        self.profile_switch_started_ms
            .store(now_ms, Ordering::Release);
    }

    pub fn clear_profile_switch_in_flight(&self) {
        self.profile_switch_started_ms.store(0, Ordering::Release);
    }

    /// Records whether the switch being dispatched targets the
    /// already-loaded profile (the only shape upstream can settle
    /// offline in core 0.71).
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "this stores the binary loaded-profile switch shape recorded at dispatch"
    )]
    pub fn note_profile_switch_to_loaded_profile(&self, to_loaded_profile: bool) {
        self.profile_switch_to_loaded_profile
            .store(to_loaded_profile, Ordering::Release);
    }

    /// Takes the loaded-profile marker recorded at switch dispatch.
    pub fn take_profile_switch_to_loaded_profile(&self) -> bool {
        self.profile_switch_to_loaded_profile
            .swap(false, Ordering::AcqRel)
    }

    #[must_use]
    pub fn profile_switch_in_flight(&self) -> bool {
        let started_ms = self.profile_switch_started_ms.load(Ordering::Acquire);
        let now_ms = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis()),
        )
        .unwrap_or(i64::MAX);
        switch_in_flight_at(now_ms, started_ms)
    }

    pub fn begin_profile_addons_sync(&self) {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.sync_id = state.sync_id.wrapping_add(1);
        state.pending = true;
        state.armed = false;
        state.pull_completed = false;
        // A pull queued under the outgoing profile is superseded by this
        // sync's own pull. An in-flight pull is preserved: its completion
        // (or its silent discard on account change) is consumed first.
        state.queued_pull = None;
    }

    /// Claims the pending sync's pull. Returns `true` when the caller may
    /// dispatch it now; when another pull is still in flight (or retired
    /// and awaiting its completion) the pull is queued instead and the
    /// caller must not dispatch yet, so completions stay correlated with
    /// the pull that owns them. `auth_key` is the account key the pull
    /// will read in core (`None` for a guest pull).
    pub fn arm_profile_addons_pull(&self, auth_key: Option<AuthKey>) -> bool {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.pending || state.pull_completed {
            return false;
        }
        if state.in_flight || state.retired_in_flight {
            state.queued_pull = Some(QueuedAddonPull::Profile);
            return false;
        }
        state.armed = true;
        state.in_flight = true;
        state.in_flight_key = PullAccountKey::from(auth_key);
        true
    }

    /// Records the account key of a queued pull claimed by a completion
    /// consumption, at the moment the caller actually dispatches it.
    pub fn note_addon_pull_dispatched(&self, auth_key: Option<AuthKey>) {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.in_flight {
            state.in_flight_key = PullAccountKey::from(auth_key);
        }
    }

    /// Supersedes any outgoing in-flight pull with the pending profile
    /// sync's pull, once the target account is installed. Core discards
    /// the outgoing pull's result without a completion when the account
    /// key changed, so a different (or unknown) key replaces the claim
    /// and the caller may dispatch now. With the same key core will
    /// still emit the outgoing completion: it is retired instead, the
    /// profile pull stays queued, and `false` is returned until the
    /// retired completion is consumed. An already-dispatched armed pull
    /// for this sync is left alone and returns `false`.
    pub fn replace_inflight_addon_pull_with_profile(&self, target_key: Option<AuthKey>) -> bool {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.pending || state.pull_completed {
            return false;
        }
        if state.armed && state.in_flight {
            return false;
        }
        if state.retired_in_flight {
            // A retired pull under a different account key will have
            // its completion suppressed by core once this key is
            // installed: drop the stale claim and claim below instead
            // of queueing behind a completion that never arrives.
            let target = PullAccountKey::from(target_key.clone());
            if state.retired_key != PullAccountKey::Unknown && state.retired_key != target {
                state.retired_in_flight = false;
                state.retired_key = PullAccountKey::Unknown;
            } else {
                state.queued_pull = Some(QueuedAddonPull::Profile);
                return false;
            }
        }
        if state.in_flight && state.in_flight_key == PullAccountKey::from(target_key.clone()) {
            state.retired_in_flight = true;
            state.retired_key = state.in_flight_key.clone();
            state.in_flight = false;
            state.in_flight_key = PullAccountKey::Unknown;
            state.armed = false;
            state.pull_completed = false;
            state.queued_pull = Some(QueuedAddonPull::Profile);
            return false;
        }
        state.armed = true;
        state.in_flight = true;
        state.in_flight_key = PullAccountKey::from(target_key);
        state.pull_completed = false;
        state.queued_pull = None;
        true
    }

    /// Claims a standalone add-on pull, serialized behind any in-flight
    /// pull like [`Self::arm_profile_addons_pull`]. Returns `true` when the
    /// caller may dispatch now.
    pub fn try_claim_standalone_addon_pull(&self, auth_key: Option<AuthKey>) -> bool {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.in_flight || state.retired_in_flight {
            if state.queued_pull.is_none() {
                state.queued_pull = Some(QueuedAddonPull::Standalone);
            }
            return false;
        }
        state.in_flight = true;
        state.in_flight_key = PullAccountKey::from(auth_key);
        true
    }

    /// Consumes the completion of the one in-flight pull. A successful
    /// armed pull only marks the sync pull-completed (the board plan must
    /// still be applied before settlement); a failed armed pull settles
    /// immediately because no refreshed plan will arrive. A completion
    /// while unarmed belongs to an earlier or standalone pull and settles
    /// nothing.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "success distinguishes a settled pull from a failed one in the same consumption path"
    )]
    #[must_use]
    pub fn consume_addon_pull_completion(&self, success: bool) -> AddonPullCompletion {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // The only outstanding pull is the retired outgoing one (the
        // replacement pull has not been dispatched yet), so this
        // completion belongs to it and settles nothing; it hands the
        // queued replacement pull to the caller.
        if state.retired_in_flight && !state.in_flight {
            state.retired_in_flight = false;
            state.retired_key = PullAccountKey::Unknown;
            let queued_pull = take_queued_pull(&mut state);
            return AddonPullCompletion {
                board_sync_needed: false,
                queued_pull,
            };
        }
        state.in_flight = false;
        state.in_flight_key = PullAccountKey::Unknown;
        let mut board_sync_needed = false;
        if state.armed {
            state.armed = false;
            if success {
                if state.pending && !state.pull_completed {
                    state.pull_completed = true;
                    board_sync_needed = true;
                }
            } else if state.pending {
                state.pending = false;
                state.pull_completed = false;
                board_sync_needed = true;
            }
        }
        let queued_pull = take_queued_pull(&mut state);
        AddonPullCompletion {
            board_sync_needed,
            queued_pull,
        }
    }

    /// Drops the in-flight claim after an account change, whose result
    /// core discards silently instead of emitting a completion when the
    /// account key changed (`current_key` is the key now installed).
    /// Dispatches a queued pull immediately (claiming it) so it is not
    /// stranded. With the same key core will still emit the outgoing
    /// completion, so the claim is retired and the queued pull waits for
    /// it. An armed pull is left alone: it was dispatched for the current
    /// sync after the account change was initiated (e.g. the guest pull
    /// queued behind a switch's logout), and its completion is still
    /// coming.
    #[must_use]
    pub fn invalidate_inflight_addon_pull(
        &self,
        current_key: Option<AuthKey>,
    ) -> Option<QueuedAddonPull> {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.armed {
            return None;
        }
        if state.retired_in_flight {
            // Same key: core still emits the retired completion, so
            // the queued pull waits for it. Different (known) key:
            // core suppresses that completion, so drop the stale
            // retired claim and hand the queued pull over now.
            let current = PullAccountKey::from(current_key);
            if state.retired_key == PullAccountKey::Unknown || state.retired_key == current {
                return None;
            }
            state.retired_in_flight = false;
            state.retired_key = PullAccountKey::Unknown;
            return take_queued_pull(&mut state);
        }
        if state.in_flight && state.in_flight_key == PullAccountKey::from(current_key) {
            state.retired_in_flight = true;
            state.retired_key = state.in_flight_key.clone();
            state.in_flight = false;
            state.in_flight_key = PullAccountKey::Unknown;
            return None;
        }
        state.in_flight = false;
        state.in_flight_key = PullAccountKey::Unknown;
        take_queued_pull(&mut state)
    }

    /// Settles the pending sync once its pull completed and the board plan
    /// reflects the refreshed add-ons, or directly for a failed pull.
    #[must_use]
    pub fn finish_profile_addons_sync(&self) -> bool {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.pending && (state.armed || state.pull_completed) {
            state.pending = false;
            state.armed = false;
            state.pull_completed = false;
            true
        } else {
            false
        }
    }

    /// The ID of the pending sync whose pull already completed, if any.
    /// Callers that check the board plan against this completion carry
    /// the ID into [`Self::settle_profile_addons_sync_for`], so an older
    /// projector finishing late cannot settle a newer sync that began
    /// (and armed its own pull) in the meantime.
    #[must_use]
    pub fn profile_addons_pull_completed_sync_id(&self) -> Option<u64> {
        let state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.pending && state.pull_completed).then_some(state.sync_id)
    }

    /// Settles the pending sync only when it is still the sync whose
    /// completed pull the caller checked (`sync_id`) and that pull is
    /// complete. Distinguishes that settlement from an already-settled
    /// sync with the same ID (a concurrent projector settled it first;
    /// the caller's projection is still valid) and from a superseded
    /// sync (a newer sync owns the state now; the caller's projection
    /// is stale and must be discarded). All under the one state lock.
    #[must_use]
    pub fn settle_profile_addons_sync_for(&self, sync_id: u64) -> ProfileAddonsSyncSettlement {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.sync_id != sync_id {
            ProfileAddonsSyncSettlement::Superseded
        } else if !state.pending {
            ProfileAddonsSyncSettlement::AlreadySettled
        } else if state.pull_completed {
            state.pending = false;
            state.armed = false;
            state.pull_completed = false;
            ProfileAddonsSyncSettlement::Settled
        } else {
            ProfileAddonsSyncSettlement::Superseded
        }
    }

    /// Whether `sync_id` has been superseded by a newer sync (peek
    /// only; settling is [`Self::settle_profile_addons_sync_for`]'s).
    #[must_use]
    pub fn profile_addons_sync_superseded(&self, sync_id: u64) -> bool {
        let state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.sync_id != sync_id
    }

    /// Settles the pending sync without a pull, for a switch whose account
    /// pull failed before any add-on pull was dispatched.
    #[must_use]
    pub fn settle_profile_addons_sync(&self) -> bool {
        let mut state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let was_pending = state.pending;
        state.pending = false;
        state.armed = false;
        state.pull_completed = false;
        state.queued_pull = None;
        was_pending
    }

    #[must_use]
    pub fn profile_addons_sync_pending(&self) -> bool {
        self.profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
    }

    /// Whether this sync's add-on pull was claimed for dispatch (armed
    /// and in flight), e.g. to dispatch it once a deferred logout lands.
    #[must_use]
    pub fn armed_addon_pull_in_flight(&self) -> bool {
        let state = self
            .profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.armed && state.in_flight
    }

    #[must_use]
    pub fn profile_addons_pull_completed(&self) -> bool {
        self.profile_addons_sync
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pull_completed
    }

    /// Claims the single in-flight slot for a refresh pull. When a pull
    /// is already in flight the request is retained (`pending_sync`)
    /// for the event loop to replay on completion.
    pub fn try_claim_refresh_user_pull(&self) -> bool {
        let mut state = self
            .user_pull
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.refresh_in_flight {
            state.pending_sync = true;
            return false;
        }
        state.refresh_in_flight = true;
        true
    }

    /// Consumes the completion of the one in-flight pull.
    #[must_use]
    pub fn consume_user_pull_success(&self) -> UserPullCompletion {
        let mut state = self
            .user_pull
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let completed_refresh = std::mem::take(&mut state.refresh_in_flight);
        UserPullCompletion { completed_refresh }
    }

    /// Failure counterpart of [`Self::consume_user_pull_success`].
    #[must_use]
    pub fn consume_user_pull_failure(&self) -> UserPullCompletion {
        let mut state = self
            .user_pull
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let completed_refresh = std::mem::take(&mut state.refresh_in_flight);
        UserPullCompletion { completed_refresh }
    }

    /// Drops a tokenless refresh pull's claim after an account change whose
    /// result core discards silently instead of emitting a completion
    /// (logout, or a successful authentication installing another account).
    pub fn invalidate_inflight_refresh_user_pull(&self) {
        let mut state = self
            .user_pull
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.refresh_in_flight = false;
    }

    /// Retains a manual refresh requested while a profile-switch pull is
    /// pending, as a single request to run once the switch resolves.
    /// Recorded under the user-pull lock so it cannot slip between a
    /// failed claim and the slot release that drains it (see
    /// `try_claim_refresh_user_pull`).
    pub fn request_pending_sync(&self) {
        let mut state = self
            .user_pull
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.pending_sync = true;
    }

    /// Consumes a retained manual refresh, if any.
    pub fn take_pending_sync(&self) -> bool {
        let mut state = self
            .user_pull
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut state.pending_sync)
    }

    /// Whether the focus-sync debounce has elapsed since the last refresh
    /// actually started.
    #[must_use]
    pub fn focus_sync_elapsed(&self, debounce: Duration) -> bool {
        let last = self
            .last_sync_started
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        last.is_none_or(|prev| prev.elapsed() >= debounce)
    }

    /// Records that a refresh actually started now.
    pub fn mark_sync_started(&self) {
        *self
            .last_sync_started
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
    }

    /// Records the authentication request whose completion the UI is waiting for.
    /// A cancelled request must settle before another attempt can start because
    /// core completion events identify requests by value, not by attempt.
    pub fn begin_auth(&self, request: AuthRequest) -> bool {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.cancelled.is_some() || state.pending.is_some() {
            return false;
        }
        state.next_attempt_id += 1;
        let id = state.next_attempt_id;
        state.pending = Some(PendingAuth { id, request });
        state.logout_dispatched_on_settle = false;
        true
    }

    /// Marks the active attempt cancelled and blocks retries until its result settles.
    ///
    /// Returns the cancelled request so callers can release its barrier if core invalidates it.
    pub fn cancel_auth_attempt(&self) -> Option<AuthRequest> {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.pending.is_some() {
            state.cancelled = state.pending.take();
        }
        state
            .cancelled
            .as_ref()
            .map(|cancelled| cancelled.request.clone())
    }

    /// Records that a logout must be dispatched only once the cancelled
    /// attempt settles (see `logout_on_settle` in `AuthState`).
    pub fn request_logout_on_auth_settle(&self) {
        self.auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .logout_on_settle = true;
    }

    /// Cancels the active attempt and registers the deferred logout
    /// in one locked transition. Returns `true` when a cancelled
    /// attempt is still running and the logout stays deferred until
    /// it settles. Splitting the two steps would race the attempt's
    /// completion: it could settle between the cancel and the
    /// registration, leaving a flag no completion ever consumes and
    /// skipping the immediate logout.
    pub fn cancel_auth_attempt_and_defer_logout(&self) -> bool {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.pending.is_some() {
            state.cancelled = state.pending.take();
        }
        if state.cancelled.is_some() {
            state.logout_on_settle = true;
            true
        } else {
            false
        }
    }

    /// Records that the cancelled attempt's settle handler already
    /// dispatched a logout.
    pub fn note_logout_dispatched_on_auth_settle(&self) {
        self.auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .logout_dispatched_on_settle = true;
    }

    /// Consumes the record that a settle handler already dispatched
    /// its logout.
    pub fn take_logout_dispatched_on_auth_settle(&self) -> bool {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut state.logout_dispatched_on_settle)
    }

    /// Consumes a deferred-logout request, if any.
    pub fn take_logout_on_auth_settle(&self) -> bool {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut state.logout_on_settle)
    }

    /// Classifies a completion, retaining cancelled attempts until cleanup finishes.
    ///
    /// Core identifies completions only by request value and does not
    /// abort a cancelled attempt's future on logout, so a retired
    /// attempt may still complete after an identical retry begins.
    /// Core tracks a single loading request by value: whichever of
    /// the identical futures finishes first is applied to that live
    /// loading state and emitted, and the other is suppressed with no
    /// event at all. So when a retired record and an identical live
    /// pending attempt both match, this one event is the live
    /// attempt's completion in core: settle the pending attempt as
    /// `Active` and drop the retired record (and older ones) instead
    /// of consuming the event as the retired attempt's and leaving
    /// the pending attempt blocked forever. With no live pending
    /// attempt, a retired match is the retired attempt's own late
    /// completion and is consumed as `Cancelled`. Logout dispatch
    /// paths defer the core logout until the cancelled attempt
    /// settles so this overlap cannot happen in core itself; the
    /// retired queue covers logout confirmations arriving from
    /// elsewhere.
    #[must_use]
    pub fn take_auth_completion(&self, request: &AuthRequest) -> AuthCompletion {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state
            .cancelled
            .as_ref()
            .is_some_and(|cancelled| &cancelled.request == request)
        {
            return AuthCompletion::Cancelled;
        }
        let fingerprint = auth_request_fingerprint(request);
        if let Some(position) = state
            .retired
            .iter()
            .position(|retired| retired.fingerprint == fingerprint)
        {
            state.retired.remove(position);
            if state
                .pending
                .as_ref()
                .is_some_and(|pending| &pending.request == request)
            {
                // Core applied this single emitted completion to the
                // live loading attempt (the other identical future is
                // suppressed there), so it settles the retry too.
                let attempt_id = state.pending.as_ref().expect("pending checked above").id;
                state.pending = None;
                state.retired.retain(|retired| retired.id >= attempt_id);
                return AuthCompletion::Active;
            }
            return AuthCompletion::Cancelled;
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|pending| &pending.request == request)
        {
            let attempt_id = state.pending.as_ref().expect("pending checked above").id;
            state.pending = None;
            // Older retired attempts can no longer complete observably
            // once a live attempt has (core discards their results);
            // drop them so they cannot consume a later retry's outcome.
            state.retired.retain(|retired| retired.id >= attempt_id);
            return AuthCompletion::Active;
        }
        AuthCompletion::Stale
    }

    /// Releases the cancelled barrier without consuming a completion.
    ///
    /// Moves the attempt into the retired queue before releasing the
    /// cancelled slot, in the same locked state, so `begin_auth` can
    /// never observe an intermediate state with neither rejection
    /// recorded, and the attempt's late completion can still be
    /// classified `Cancelled` ahead of an identical retry.
    pub fn finish_cancelled_auth(&self, request: &AuthRequest) {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state
            .cancelled
            .as_ref()
            .is_some_and(|cancelled| &cancelled.request == request)
        {
            let cancelled = state.cancelled.take().expect("cancelled checked above");
            state
                .retired
                .push_back(RetiredAuth::from_pending(&cancelled));
        }
    }

    /// Retires the cancelled attempt on core's logout confirmation.
    ///
    /// The attempt moves to the retired queue rather than being
    /// forgotten: logout does not abort its core future, so its late
    /// completion must still be consumed as `Cancelled` instead of
    /// completing an identical retry that begins afterwards.
    pub fn retire_cancelled_auth(&self) {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cancelled) = state.cancelled.take() {
            state
                .retired
                .push_back(RetiredAuth::from_pending(&cancelled));
        }
    }

    /// Drops the oldest retired attempt when core confirms the logout that
    /// invalidated it, so its (suppressed) completion can never be awaited.
    pub fn invalidate_retired_auth(&self) {
        self.auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retired
            .pop_front();
    }

    /// Releases the cancelled barrier after its completion was already consumed.
    pub fn settle_cancelled_auth(&self, request: &AuthRequest) {
        let mut state = self
            .auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state
            .cancelled
            .as_ref()
            .is_some_and(|cancelled| &cancelled.request == request)
        {
            state.cancelled = None;
        }
    }

    #[must_use]
    pub fn pending_auth_request(&self) -> Option<AuthRequest> {
        self.auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            .as_ref()
            .map(|pending| pending.request.clone())
    }

    #[must_use]
    pub fn has_cancelled_auth(&self) -> bool {
        self.auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .cancelled
            .is_some()
    }

    pub fn set_addons_search_query(&self, query: String) {
        *self
            .addons_search_query
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = query;
    }

    #[must_use]
    pub fn addons_search_query(&self) -> String {
        self.addons_search_query
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_event_modal_addon_manifest_url(&self, url: String) {
        *self
            .event_modal_addon_manifest_url
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = url;
    }

    #[must_use]
    pub fn event_modal_addon_manifest_url(&self) -> String {
        self.event_modal_addon_manifest_url
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set_local_search_query(&self, query: String, generation: u64) {
        let mut state = self
            .local_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.query = query;
        state.generation = generation;
    }

    #[must_use]
    pub fn is_local_search_current(&self, query: &str, generation: u64) -> bool {
        let state = self
            .local_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.query == query && state.generation == generation
    }

    /// The query and generation most recently recorded by a search edit
    /// or submission, for re-running autocomplete when the local index
    /// finishes loading after the keystrokes that produced it.
    #[must_use]
    pub fn local_search_query(&self) -> (String, u64) {
        let state = self
            .local_search
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.query.clone(), state.generation)
    }
}

#[derive(Debug, Default)]
struct LocalSearchQueryState {
    query: String,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthCompletion {
    Active,
    Cancelled,
    Stale,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login_request() -> AuthRequest {
        AuthRequest::Login {
            email: "person@example.com".to_owned(),
            password: "example-password".to_owned(),
            facebook: false,
        }
    }

    #[test]
    fn cancelled_login_must_settle_before_an_identical_retry() {
        let ui_state = AppUiState::new();
        let request = login_request();

        assert!(ui_state.begin_auth(request.clone()));
        assert!(!ui_state.begin_auth(request.clone()));
        let _ = ui_state.cancel_auth_attempt();
        assert!(!ui_state.begin_auth(request.clone()));
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Cancelled
        );
        assert!(!ui_state.begin_auth(request.clone()));
        ui_state.settle_cancelled_auth(&request);
        assert!(ui_state.begin_auth(request.clone()));
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Active
        );
    }

    #[test]
    fn retired_and_identical_pending_settle_together_on_single_completion() {
        let ui_state = AppUiState::new();
        let request = login_request();

        assert!(ui_state.begin_auth(request.clone()));
        let cancelled = ui_state.cancel_auth_attempt();
        assert_eq!(cancelled.as_ref(), Some(&request));
        // The barrier is released (logout confirmation) while the earlier
        // attempt's core future is still running, and an identical retry
        // begins. Core tracks one loading request by value, so only one
        // completion is ever emitted for the two identical futures (the
        // other is suppressed in core): that event settles the live
        // pending attempt as Active and drops the retired record,
        // instead of leaving the retry pending (blocked) forever.
        ui_state.finish_cancelled_auth(&request);
        assert!(ui_state.begin_auth(request.clone()));
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Active
        );
        assert_eq!(ui_state.pending_auth_request(), None);
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Stale
        );
        // A fresh attempt may begin immediately.
        assert!(ui_state.begin_auth(request));
    }

    #[test]
    fn retired_attempt_without_live_attempt_is_consumed_once() {
        let ui_state = AppUiState::new();
        let request = login_request();

        assert!(ui_state.begin_auth(request.clone()));
        let _ = ui_state.cancel_auth_attempt();
        ui_state.finish_cancelled_auth(&request);

        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Cancelled
        );
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Stale
        );
    }

    #[test]
    fn logout_invalidation_releases_retired_attempt() {
        let ui_state = AppUiState::new();
        let request = login_request();

        assert!(ui_state.begin_auth(request.clone()));
        let _ = ui_state.cancel_auth_attempt();
        ui_state.finish_cancelled_auth(&request);
        ui_state.invalidate_retired_auth();

        // Core confirmed the logout, so the suppressed completion must not
        // be classified (or awaited) as a retired completion any more.
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Stale
        );
    }

    #[test]
    fn auth_request_fingerprint_matches_equality_without_retaining_request() {
        let request = login_request();
        assert_eq!(
            auth_request_fingerprint(&request),
            auth_request_fingerprint(&request.clone())
        );

        let mut other_password = login_request();
        if let AuthRequest::Login { password, .. } = &mut other_password {
            *password = "a-different-password".to_owned();
        }
        assert_ne!(
            auth_request_fingerprint(&request),
            auth_request_fingerprint(&other_password),
            "a retired attempt must not match a completion for different credentials"
        );
    }

    #[test]
    fn finish_cancelled_auth_retirement_is_visible_to_concurrent_retry() {
        use std::sync::{Arc, Barrier};

        // Regression test for the cancelled-login race: retiring the
        // cancelled attempt records its retirement before releasing the
        // barrier, under the same lock `begin_auth` checks. A retry that
        // wins admission therefore always observes the retirement, and the
        // cancelled attempt's late completion is consumed as Cancelled
        // rather than matching the retry.
        for _ in 0..100 {
            let ui_state = Arc::new(AppUiState::new());
            let cancelled_request = login_request();
            let retry_request = AuthRequest::Login {
                email: "retry@example.com".to_owned(),
                password: "retry-password".to_owned(),
                facebook: false,
            };
            assert!(ui_state.begin_auth(cancelled_request.clone()));
            let _ = ui_state.cancel_auth_attempt();

            let barrier = Arc::new(Barrier::new(2));
            let finisher = {
                let ui_state = Arc::clone(&ui_state);
                let barrier = Arc::clone(&barrier);
                let request = cancelled_request.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    ui_state.finish_cancelled_auth(&request);
                })
            };
            let beginner = {
                let ui_state = Arc::clone(&ui_state);
                let barrier = Arc::clone(&barrier);
                let request = retry_request.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    while !ui_state.begin_auth(request.clone()) {
                        std::thread::yield_now();
                    }
                })
            };
            finisher.join().expect("finisher thread");
            beginner.join().expect("beginner thread");

            assert_eq!(
                ui_state.take_auth_completion(&cancelled_request),
                AuthCompletion::Cancelled
            );
            assert_eq!(
                ui_state.take_auth_completion(&retry_request),
                AuthCompletion::Active
            );
        }
    }

    #[test]
    fn profile_manager_operation_is_claimed_and_consumed_once() {
        let ui_state = AppUiState::new();
        assert!(!ui_state.profile_manager_operation_in_flight());
        assert!(!ui_state.consume_profile_manager_operation());

        assert!(ui_state.begin_profile_manager_operation());
        assert!(ui_state.profile_manager_operation_in_flight());
        assert!(!ui_state.begin_profile_manager_operation());

        assert!(ui_state.consume_profile_manager_operation());
        assert!(!ui_state.profile_manager_operation_in_flight());
        assert!(!ui_state.consume_profile_manager_operation());
    }

    #[test]
    fn pending_profile_deletion_scope_survives_until_taken_or_consumed() {
        let ui_state = AppUiState::new();
        assert_eq!(ui_state.take_pending_profile_deletion(), None);

        assert!(ui_state.begin_profile_manager_operation());
        ui_state
            .note_pending_profile_deletion("deleted-user".to_owned(), Some("master-a".to_owned()));
        assert_eq!(
            ui_state
                .take_pending_profile_deletion()
                .map(|d| (d.scope, d.owner_uid)),
            Some(("deleted-user".to_owned(), Some("master-a".to_owned()))),
            "the confirmed-success path takes the scope for cleanup"
        );
        assert_eq!(ui_state.take_pending_profile_deletion(), None);
        assert!(ui_state.consume_profile_manager_operation());

        // A failed deletion that is consumed without taking the scope
        // discards it instead of leaking it into the next operation.
        assert!(ui_state.begin_profile_manager_operation());
        ui_state
            .note_pending_profile_deletion("deleted-user".to_owned(), Some("master-a".to_owned()));
        assert!(ui_state.consume_profile_manager_operation());
        assert_eq!(ui_state.take_pending_profile_deletion(), None);

        // A scope taken before consuming the operation can be restored
        // when the outcome is unresolved; consuming discards only what
        // is still pending, so the restored scope survives for the next
        // successful profile list for that account to reconcile.
        assert!(ui_state.begin_profile_manager_operation());
        ui_state
            .note_pending_profile_deletion("deleted-user".to_owned(), Some("master-a".to_owned()));
        let taken = ui_state.take_pending_profile_deletion();
        assert!(ui_state.consume_profile_manager_operation());
        ui_state.restore_pending_profile_deletion(taken.expect("scope was pending"));
        // A subsequent switch or sign-out with no claim held must still
        // drop the retained deletion scope so it cannot leak into another
        // account.
        assert!(!ui_state.consume_profile_manager_operation());
        assert_eq!(ui_state.take_pending_profile_deletion(), None);
    }

    #[test]
    fn addon_sync_requires_active_claim_and_matching_dispatched_url() {
        let ui_state = AppUiState::new();
        let target_url = url::Url::parse("https://example.com/target/manifest.json").unwrap();
        let other_url = url::Url::parse("https://example.com/other/manifest.json").unwrap();

        let op_id = ui_state
            .begin_profile_manager_operation_kind(ProfileManagerOperationKind::AddonSync)
            .expect("claim should succeed");
        // Before dispatch (manifest fetch still running), no push event
        // may settle the claim.
        assert!(!ui_state.consume_addon_sync_operation(std::slice::from_ref(&target_url)));
        assert!(ui_state.profile_manager_operation_in_flight());

        // Logout retires the claim; a deferred task holding the old id
        // must fail to mark it dispatched even if no new claim exists.
        assert!(ui_state.consume_profile_manager_operation());
        assert!(!ui_state.mark_addon_sync_dispatched(op_id, target_url.as_str()));

        // A fresh claim marked dispatched settles only for its own URL.
        let op_id_2 = ui_state
            .begin_profile_manager_operation_kind(ProfileManagerOperationKind::AddonSync)
            .expect("second claim should succeed");
        assert!(ui_state.mark_addon_sync_dispatched(op_id_2, target_url.as_str()));
        assert!(!ui_state.consume_addon_sync_operation(std::slice::from_ref(&other_url)));
        assert!(ui_state.profile_manager_operation_in_flight());
        assert!(ui_state.consume_addon_sync_operation(std::slice::from_ref(&target_url)));
        assert!(!ui_state.profile_manager_operation_in_flight());
    }

    #[test]
    fn unarmed_addons_pull_cannot_settle_profile_addons_sync() {
        let ui_state = AppUiState::new();

        ui_state.begin_profile_addons_sync();
        assert!(ui_state.profile_addons_sync_pending());
        assert!(!ui_state.finish_profile_addons_sync());
        assert!(ui_state.profile_addons_sync_pending());

        assert!(ui_state.arm_profile_addons_pull(None));
        assert!(ui_state.finish_profile_addons_sync());
        assert!(!ui_state.profile_addons_sync_pending());
        assert!(!ui_state.finish_profile_addons_sync());
    }

    #[test]
    fn addon_pulls_are_serialized_and_completions_stay_correlated() {
        let ui_state = AppUiState::new();

        // First sync claims the in-flight pull.
        ui_state.begin_profile_addons_sync();
        assert!(ui_state.arm_profile_addons_pull(None));
        // A new sync beginning behind it cannot dispatch its own pull yet.
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(None));
        // The stale completion is consumed without settling the new sync,
        // and hands the queued profile pull to the caller.
        let stale = ui_state.consume_addon_pull_completion(true);
        assert!(!stale.board_sync_needed);
        assert_eq!(stale.queued_pull, Some(QueuedAddonPull::Profile));
        assert!(ui_state.profile_addons_sync_pending());
        assert!(!ui_state.profile_addons_pull_completed());
        // The queued pull's success only marks pull-completed; settlement
        // still waits for the board plan (finish after the plan matches).
        let owned = ui_state.consume_addon_pull_completion(true);
        assert!(owned.board_sync_needed);
        assert_eq!(owned.queued_pull, None);
        assert!(ui_state.profile_addons_pull_completed());
        assert!(ui_state.finish_profile_addons_sync());
        assert!(!ui_state.profile_addons_sync_pending());

        // A standalone pull cannot overlap either; it queues behind.
        assert!(ui_state.try_claim_standalone_addon_pull(None));
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(None));
        let standalone = ui_state.consume_addon_pull_completion(true);
        assert_eq!(standalone.queued_pull, Some(QueuedAddonPull::Profile));
        let failed = ui_state.consume_addon_pull_completion(false);
        assert!(failed.board_sync_needed);
        assert!(!ui_state.profile_addons_sync_pending());
    }

    #[test]
    fn replace_inflight_addon_pull_supersedes_suppressed_outgoing_pull() {
        let ui_state = AppUiState::new();
        let outgoing_key = Some(AuthKey("outgoing-key".to_owned()));
        let target_key = Some(AuthKey("target-key".to_owned()));

        // No pending sync: nothing to claim.
        assert!(!ui_state.replace_inflight_addon_pull_with_profile(target_key.clone()));

        // An outgoing standalone pull is in flight under another
        // account's key; a new profile sync begins behind it.
        assert!(ui_state.try_claim_standalone_addon_pull(outgoing_key));
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(target_key.clone()));
        assert!(ui_state.profile_addons_sync_pending());

        // The key changed, so core discards the outgoing pull's result
        // without a completion (suppressed): replacing claims the profile
        // pull for immediate dispatch instead of stranding it.
        assert!(ui_state.replace_inflight_addon_pull_with_profile(target_key.clone()));
        // A second replace must not dispatch a duplicate of the armed pull.
        assert!(!ui_state.replace_inflight_addon_pull_with_profile(target_key));

        // The profile pull's own completion settles the sync.
        let outcome = ui_state.consume_addon_pull_completion(true);
        assert!(outcome.board_sync_needed);
        assert_eq!(outcome.queued_pull, None);
        assert!(ui_state.profile_addons_pull_completed());
    }

    #[test]
    fn late_outgoing_addon_completion_after_replacement_does_not_settle_new_pull() {
        let ui_state = AppUiState::new();
        // Both profiles share one account (same key), so core still
        // emits the outgoing pull's completion after the switch.
        let shared_key = Some(AuthKey("shared-key".to_owned()));

        assert!(ui_state.try_claim_standalone_addon_pull(shared_key.clone()));
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(shared_key.clone()));

        // Replacement must not dispatch the new pull yet: the outgoing
        // completion is still coming and would be indistinguishable.
        assert!(!ui_state.replace_inflight_addon_pull_with_profile(shared_key));
        assert!(ui_state.profile_addons_sync_pending());

        // The outgoing pull fails late: consumed as retired, it neither
        // settles the sync nor clears loading early, and hands the
        // queued profile pull to the caller.
        let retired = ui_state.consume_addon_pull_completion(false);
        assert!(!retired.board_sync_needed);
        assert_eq!(retired.queued_pull, Some(QueuedAddonPull::Profile));
        assert!(ui_state.profile_addons_sync_pending());
        assert!(ui_state.armed_addon_pull_in_flight());

        // The replacement pull's own failure settles the sync.
        let owned = ui_state.consume_addon_pull_completion(false);
        assert!(owned.board_sync_needed);
        assert!(!ui_state.profile_addons_sync_pending());
    }

    #[test]
    fn cancelled_auth_barrier_holds_until_logout_retirement() {
        let ui_state = AppUiState::new();
        let request = login_request();

        assert!(ui_state.begin_auth(request.clone()));
        let _ = ui_state.cancel_auth_attempt();
        // No retry may begin until the logout confirmation retires it.
        assert!(!ui_state.begin_auth(request.clone()));
        ui_state.retire_cancelled_auth();
        assert!(ui_state.begin_auth(request));
    }

    #[test]
    fn deferred_logout_on_auth_settle_is_exactly_once() {
        let ui_state = AppUiState::new();

        assert!(!ui_state.take_logout_on_auth_settle());
        ui_state.request_logout_on_auth_settle();
        ui_state.request_logout_on_auth_settle();
        assert!(ui_state.take_logout_on_auth_settle());
        assert!(!ui_state.take_logout_on_auth_settle());
    }

    #[test]
    fn cancel_and_defer_logout_is_atomic_with_settlement() {
        let ui_state = AppUiState::new();
        let request = login_request();

        // No attempt: nothing to defer.
        assert!(!ui_state.cancel_auth_attempt_and_defer_logout());

        assert!(ui_state.begin_auth(request.clone()));
        assert!(ui_state.cancel_auth_attempt_and_defer_logout());
        assert!(ui_state.take_logout_on_auth_settle());

        // Once the cancelled attempt settles, neither registration
        // may report a deferral (the caller must log out now).
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Cancelled
        );
        ui_state.settle_cancelled_auth(&request);
        assert!(!ui_state.cancel_auth_attempt_and_defer_logout());

        // The settle handler's dispatched logout is recorded exactly
        // once for a racing caller.
        ui_state.note_logout_dispatched_on_auth_settle();
        assert!(ui_state.take_logout_dispatched_on_auth_settle());
        assert!(!ui_state.take_logout_dispatched_on_auth_settle());
    }

    #[test]
    fn refresh_claim_or_queue_is_atomic_with_slot_release() {
        let ui_state = AppUiState::new();
        assert!(ui_state.try_claim_refresh_user_pull());

        // Busy: the claim itself queues the refresh, so a completion
        // releasing the slot right after cannot drain past it.
        assert!(!ui_state.try_claim_refresh_user_pull());
        let _ = ui_state.consume_user_pull_success();
        assert!(ui_state.take_pending_sync());

        // After the release, a new request claims the free slot
        // directly and queues nothing.
        assert!(ui_state.try_claim_refresh_user_pull());
        assert!(!ui_state.take_pending_sync());
    }

    #[test]
    fn settle_for_sync_id_settles_only_the_checked_sync() {
        let ui_state = AppUiState::new();

        ui_state.begin_profile_addons_sync();
        assert!(ui_state.arm_profile_addons_pull(None));
        let _ = ui_state.consume_addon_pull_completion(true);
        let checked_id = ui_state
            .profile_addons_pull_completed_sync_id()
            .expect("completed sync id");

        // A newer sync begins before the older projector settles: it
        // arms its own pull and must not be settled by the old ID.
        ui_state.begin_profile_addons_sync();
        assert!(ui_state.arm_profile_addons_pull(None));
        assert_eq!(
            ui_state.settle_profile_addons_sync_for(checked_id),
            ProfileAddonsSyncSettlement::Superseded
        );
        assert!(ui_state.profile_addons_sync_pending());

        let _ = ui_state.consume_addon_pull_completion(true);
        let current_id = ui_state
            .profile_addons_pull_completed_sync_id()
            .expect("current sync id");
        assert_ne!(current_id, checked_id);
        assert_eq!(
            ui_state.settle_profile_addons_sync_for(current_id),
            ProfileAddonsSyncSettlement::Settled
        );
        assert!(!ui_state.profile_addons_sync_pending());
        // A second projector settling the same (now settled) sync
        // sees AlreadySettled, not Superseded.
        assert_eq!(
            ui_state.settle_profile_addons_sync_for(current_id),
            ProfileAddonsSyncSettlement::AlreadySettled
        );
    }

    #[test]
    fn retired_pull_is_cleared_when_a_third_account_key_is_installed() {
        let shared_key = Some(AuthKey("shared-key".to_owned()));
        let third_key = Some(AuthKey("third-key".to_owned()));

        // Via the account-change invalidation handoff.
        let ui_state = AppUiState::new();
        assert!(ui_state.try_claim_standalone_addon_pull(shared_key.clone()));
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(shared_key.clone()));
        assert!(!ui_state.replace_inflight_addon_pull_with_profile(shared_key.clone()));

        // Installing a third account key suppresses the retired
        // pull's completion in core, so the queued profile pull is
        // handed over now instead of waiting forever.
        assert_eq!(
            ui_state.invalidate_inflight_addon_pull(third_key.clone()),
            Some(QueuedAddonPull::Profile)
        );
        assert!(ui_state.armed_addon_pull_in_flight());

        // Via replacement with the profile pull directly.
        let ui_state = AppUiState::new();
        assert!(ui_state.try_claim_standalone_addon_pull(shared_key.clone()));
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(shared_key.clone()));
        assert!(!ui_state.replace_inflight_addon_pull_with_profile(shared_key));
        assert!(ui_state.replace_inflight_addon_pull_with_profile(third_key));
        assert!(ui_state.armed_addon_pull_in_flight());
    }

    #[test]
    fn pending_sync_is_single_and_exactly_once() {
        let ui_state = AppUiState::new();

        ui_state.request_pending_sync();
        ui_state.request_pending_sync();
        assert!(ui_state.take_pending_sync());
        assert!(!ui_state.take_pending_sync());

        assert!(ui_state.focus_sync_elapsed(Duration::from_secs(5)));
        ui_state.mark_sync_started();
        assert!(!ui_state.focus_sync_elapsed(Duration::from_secs(5)));
        assert!(ui_state.focus_sync_elapsed(Duration::from_secs(0)));
    }

    #[test]
    fn profile_lock_activity_never_moves_backwards_and_resets_together() {
        let ui_state = AppUiState::new();

        // A corrected (earlier) system clock cannot extend the idle
        // window by rewinding the activity timestamp.
        assert_eq!(ui_state.note_profile_activity(5_000), 5_000);
        assert_eq!(ui_state.note_profile_activity(3_000), 5_000);
        assert_eq!(ui_state.profile_lock_last_activity_ms(), 5_000);
        assert_eq!(ui_state.note_profile_activity(6_000), 6_000);

        // The persisted marker is monotonic too: a stale writer marking
        // an older stamp persisted must not rewind the throttle baseline.
        ui_state.note_profile_lock_persisted(6_000);
        ui_state.note_profile_lock_persisted(4_000);
        assert_eq!(ui_state.profile_lock_last_persisted_ms(), 6_000);
        ui_state.note_profile_lock_persisted(7_000);
        assert_eq!(ui_state.profile_lock_last_persisted_ms(), 7_000);

        // Logout forgets both together, so the next account starts its
        // idle window from its own persisted stamp.
        ui_state.reset_profile_lock_activity();
        assert_eq!(ui_state.profile_lock_last_activity_ms(), 0);
        assert_eq!(ui_state.profile_lock_last_persisted_ms(), 0);
        assert_eq!(ui_state.note_profile_activity(1_000), 1_000);
    }

    #[test]
    fn content_settings_cloud_save_queue_binds_completions_fifo() {
        // Upstream cloud completions carry no profile id, so this queue
        // alone binds each completion to its submitted profile: FIFO,
        // exactly once, with the active-profile sentinel preserved.
        let ui_state = AppUiState::new();
        assert_eq!(ui_state.take_content_settings_cloud_save(), None);

        ui_state.note_content_settings_cloud_save(Some("sub-1".to_owned()));
        ui_state.note_content_settings_cloud_save(None);
        ui_state.note_content_settings_cloud_save(Some("sub-2".to_owned()));

        assert_eq!(
            ui_state.take_content_settings_cloud_save(),
            Some(Some("sub-1".to_owned()))
        );
        assert_eq!(ui_state.take_content_settings_cloud_save(), Some(None));
        assert_eq!(
            ui_state.take_content_settings_cloud_save(),
            Some(Some("sub-2".to_owned()))
        );
        // Drained: a further completion falls back to the current editor
        // target in the caller, never to a stale entry.
        assert_eq!(ui_state.take_content_settings_cloud_save(), None);
        assert_eq!(ui_state.take_content_settings_cloud_save(), None);
    }

    #[test]
    fn local_search_currency_requires_query_and_generation() {
        let ui_state = AppUiState::new();
        // Default state is the empty query at generation 0.
        assert!(ui_state.is_local_search_current("", 0));

        ui_state.set_local_search_query("odyssey".to_owned(), 3);
        assert!(ui_state.is_local_search_current("odyssey", 3));
        // Same query, older generation: a stale suggestion batch.
        assert!(!ui_state.is_local_search_current("odyssey", 2));
        // Same generation, different query (e.g. cleared box): stale.
        assert!(!ui_state.is_local_search_current("odyssey 2", 3));
        assert!(!ui_state.is_local_search_current("", 3));

        // A newer edit supersedes the previous generation entirely.
        ui_state.set_local_search_query(String::new(), 4);
        assert!(!ui_state.is_local_search_current("odyssey", 3));
        assert!(ui_state.is_local_search_current("", 4));
    }

    #[test]
    fn settling_a_cancelled_attempt_with_the_wrong_request_is_ignored() {
        let ui_state = AppUiState::new();
        let request = login_request();
        let other = AuthRequest::Login {
            email: "other@example.com".to_owned(),
            password: "other-password".to_owned(),
            facebook: false,
        };

        assert!(ui_state.begin_auth(request.clone()));
        let _ = ui_state.cancel_auth_attempt();

        // A settle naming a different attempt must not release the
        // cancelled barrier, and finishing it must not retire it: the
        // real completion is still the only thing that clears it.
        ui_state.settle_cancelled_auth(&other);
        assert!(ui_state.has_cancelled_auth());
        ui_state.finish_cancelled_auth(&other);
        assert!(ui_state.has_cancelled_auth());
        assert!(!ui_state.begin_auth(request.clone()));

        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Cancelled
        );
        ui_state.settle_cancelled_auth(&request);
        assert!(!ui_state.has_cancelled_auth());
        assert!(ui_state.begin_auth(request));
    }

    #[test]
    fn unknown_auth_completion_is_stale_and_leaves_pending_alone() {
        let ui_state = AppUiState::new();
        let request = login_request();
        let unrelated = AuthRequest::Facebook {
            token: "some-token".to_owned(),
        };

        assert!(ui_state.begin_auth(request.clone()));
        // A completion for an attempt this state never tracked (e.g.
        // from a superseded future) must not settle the live attempt.
        assert_eq!(
            ui_state.take_auth_completion(&unrelated),
            AuthCompletion::Stale
        );
        assert_eq!(ui_state.pending_auth_request(), Some(request.clone()));
        assert_eq!(
            ui_state.take_auth_completion(&request),
            AuthCompletion::Active
        );
        assert_eq!(ui_state.pending_auth_request(), None);
    }

    #[test]
    fn addon_pull_completion_without_any_pull_is_a_noop() {
        // Completions can arrive for pulls this state never claimed
        // (core-internal pulls): consuming one must not settle a sync
        // that does not exist, queue a phantom pull, or panic.
        let ui_state = AppUiState::new();
        let outcome = ui_state.consume_addon_pull_completion(true);
        assert!(!outcome.board_sync_needed);
        assert_eq!(outcome.queued_pull, None);
        let failed = ui_state.consume_addon_pull_completion(false);
        assert!(!failed.board_sync_needed);
        assert_eq!(failed.queued_pull, None);
        assert!(!ui_state.profile_addons_sync_pending());
        assert!(!ui_state.profile_addons_pull_completed());

        // A standalone pull consumed twice: the second (duplicate)
        // completion claims nothing new.
        assert!(ui_state.try_claim_standalone_addon_pull(None));
        let first = ui_state.consume_addon_pull_completion(true);
        assert_eq!(first.queued_pull, None);
        let second = ui_state.consume_addon_pull_completion(true);
        assert!(!second.board_sync_needed);
        assert_eq!(second.queued_pull, None);
        assert!(ui_state.try_claim_standalone_addon_pull(None));
    }

    #[test]
    fn invalidating_an_unknown_key_pull_still_hands_over_the_queue() {
        // A queued pull claimed by a completion consumption sits in the
        // in-flight slot with an Unknown key until the caller notes the
        // dispatch. An account change in that window must not strand
        // the sync: the unknown-key pull's completion will be
        // suppressed or not, but the queued pull is handed over now.
        let ui_state = AppUiState::new();
        assert!(ui_state.try_claim_standalone_addon_pull(None));
        ui_state.begin_profile_addons_sync();
        assert!(!ui_state.arm_profile_addons_pull(None));
        // Retire the standalone pull behind the profile pull (same
        // guest key), then consume the retired completion: the queued
        // profile pull is claimed with an Unknown key.
        assert!(!ui_state.replace_inflight_addon_pull_with_profile(None));
        let retired = ui_state.consume_addon_pull_completion(true);
        assert_eq!(retired.queued_pull, Some(QueuedAddonPull::Profile));
        assert!(ui_state.armed_addon_pull_in_flight());

        // The guest pull's key was never noted, so invalidation cannot
        // prove core will suppress it: the armed pull is left alone
        // (its completion is still coming) rather than double-dispatched.
        assert_eq!(ui_state.invalidate_inflight_addon_pull(None), None);
        assert!(ui_state.armed_addon_pull_in_flight());
    }

    #[test]
    fn profile_switch_in_flight_lifecycle_is_isolated_and_clearable() {
        let ui_state = AppUiState::new();
        assert!(!ui_state.profile_switch_in_flight());
        ui_state.mark_profile_switch_started();
        assert!(ui_state.profile_switch_in_flight());
        ui_state.clear_profile_switch_in_flight();
        assert!(!ui_state.profile_switch_in_flight());
    }
}
