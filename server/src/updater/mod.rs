pub(crate) mod assets;
pub(crate) mod changelog;
pub(crate) mod error;
pub(crate) mod github;
pub(crate) mod idle;
pub(crate) mod installer;
pub(crate) mod staging;
pub(crate) mod state;
pub(crate) mod version;

use self::{
    error::{UpdateError, UpdateErrorKind},
    github::{fetch_releases, make_client, select_latest_candidate},
    staging::stage_update,
    state::{UpdateCandidate, UpdateInner, UpdateOperationState, UpdateStatus},
    version::{UpdateChannel, normalize_current_version},
};
use crate::{routes::system::ServerSettings, state::AppState};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Mutex, RwLock};

#[derive(Clone, Debug)]
pub struct UpdateManager {
    inner: Arc<RwLock<UpdateInner>>,
    operation: Arc<Mutex<()>>,
    staging_root: PathBuf,
}

impl UpdateManager {
    pub fn new(config_dir: &std::path::Path) -> Self {
        let channel = UpdateChannel::default();
        let staging_root = dirs::cache_dir().map_or_else(
            || config_dir.join("updates"),
            |dir| dir.join("stremio-server").join("updates"),
        );
        Self {
            inner: Arc::new(RwLock::new(UpdateInner::new(channel))),
            operation: Arc::new(Mutex::new(())),
            staging_root,
        }
    }

    pub async fn status(&self, channel: UpdateChannel) -> UpdateStatus {
        let mut status = self.inner.read().await.status.clone();
        status.channel = channel;
        status
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Simple force-refresh toggle for update check"
    )]
    pub async fn check_for_updates(
        &self,
        settings: &ServerSettings,
        force: bool,
    ) -> Result<UpdateStatus, UpdateError> {
        let _guard = self.operation.lock().await;
        let now = unix_now();

        {
            let inner = self.inner.read().await;
            if !force && let Some(last_checked) = inner.status.last_checked_unix_secs {
                let interval_secs = settings.update_check_interval_hours.saturating_mul(3600);
                if interval_secs > 0
                    && now.saturating_sub(last_checked)
                        < i64::try_from(interval_secs).unwrap_or(i64::MAX)
                {
                    return Ok(inner.status.clone());
                }
            }
        }

        self.set_state(UpdateOperationState::Checking, None).await;

        let client = make_client()?;
        let releases = match fetch_releases(&client).await {
            Ok(releases) => releases,
            Err(err) => {
                self.fail(&err).await;
                return Err(err);
            }
        };

        let selected = match select_latest_candidate(
            &releases,
            settings.update_channel,
            &normalize_current_version(),
        ) {
            Ok(selected) => selected,
            Err(err) => {
                self.fail(&err).await;
                return Err(err);
            }
        };

        let mut inner = self.inner.write().await;
        inner.status.channel = settings.update_channel;
        inner.status.last_checked_unix_secs = Some(now);
        inner.status.install_blocked_by.clear();
        inner.status.error = None;

        apply_candidate_selection(&mut inner, selected);

        Ok(inner.status.clone())
    }

    pub async fn download_update(&self) -> Result<UpdateStatus, UpdateError> {
        let _guard = self.operation.lock().await;
        let candidate = {
            let inner = self.inner.read().await;
            inner.candidate.clone().ok_or_else(|| {
                UpdateError::not_found("no eligible update is available to download")
            })?
        };

        // Already staged for this exact version: downloading again would
        // delete the good staged copy up front and re-fetch everything.
        // Keyed on the staged version itself rather than the status
        // state, so a re-check that downgraded `Staged` to `Available`
        // (see `apply_candidate_selection`) cannot cause a re-download.
        {
            let mut inner = self.inner.write().await;
            if inner
                .staged
                .as_ref()
                .is_some_and(|staged| staged.version == candidate.version)
            {
                inner.status.state = UpdateOperationState::Staged;
                inner.status.staged_version = Some(candidate.version.clone());
                // A previously staged copy is a success surface: drop any
                // stale failure/blocker left by an earlier attempt.
                inner.status.error = None;
                inner.status.install_blocked_by.clear();
                return Ok(inner.status.clone());
            }
        }

        self.set_state(UpdateOperationState::Downloading, None)
            .await;

        let client = make_client()?;
        let staged = match stage_update(&client, self.staging_root.clone(), &candidate).await {
            Ok(staged) => staged,
            Err(err) => {
                self.fail(&err).await;
                // Staging deletes only the candidate version's directory
                // up front, so only a staged update for this same version
                // was invalidated. A previously staged different version
                // is still on disk and verified; keep its pointer so a
                // later install can still use it.
                let mut inner = self.inner.write().await;
                forget_staged_if_invalidated(&mut inner, &candidate.version);
                return Err(err);
            }
        };

        let mut inner = self.inner.write().await;
        inner.status.state = UpdateOperationState::Staged;
        inner.status.staged_version = Some(staged.version.clone());
        inner.status.error = None;
        inner.staged = Some(staged);
        Ok(inner.status.clone())
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Simple force-install toggle for update installation"
    )]
    pub async fn install_update(
        &self,
        app_state: &AppState,
        force: bool,
    ) -> Result<UpdateStatus, UpdateError> {
        let _guard = self.operation.lock().await;
        let blockers = idle::install_blockers(app_state).await;
        if !force && !blockers.is_empty() {
            let mut inner = self.inner.write().await;
            inner.status.state = UpdateOperationState::WaitingForIdle;
            inner.status.install_blocked_by = blockers;
            inner.status.error = Some("install blocked while server is active".to_string());
            return Err(UpdateError::conflict(
                "install blocked while server is active",
            ));
        }

        let staged = {
            let inner = self.inner.read().await;
            inner.staged.clone()
        };
        let staged = if let Some(staged) = staged {
            staged
        } else {
            let candidate = {
                let inner = self.inner.read().await;
                inner.candidate.clone().ok_or_else(|| {
                    UpdateError::not_found("no staged update is available to install")
                })?
            };
            self.set_state(UpdateOperationState::Downloading, None)
                .await;
            let client = make_client()?;
            let staged = match stage_update(&client, self.staging_root.clone(), &candidate).await {
                Ok(staged) => staged,
                Err(err) => {
                    self.fail(&err).await;
                    return Err(err);
                }
            };
            let mut inner = self.inner.write().await;
            inner.status.staged_version = Some(staged.version.clone());
            inner.staged = Some(staged.clone());
            staged
        };

        self.apply_staged(&staged, force).await
    }

    /// Prepare and spawn the install helper for a staged update. Any failure
    /// here must land in the terminal `Failed` state — propagating the error
    /// alone leaves the status stuck at `Downloading`/`Staged` forever.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Simple force-install toggle forwarded to the installer plan"
    )]
    async fn apply_staged(
        &self,
        staged: &staging::StagedUpdate,
        force: bool,
    ) -> Result<UpdateStatus, UpdateError> {
        let (helper, plan_path) = match installer::prepare_apply_plan(staged, force) {
            Ok(plan) => plan,
            Err(err) => {
                self.fail(&err).await;
                return Err(err);
            }
        };
        if let Err(err) = installer::spawn_helper(&helper, &plan_path) {
            self.fail(&err).await;
            return Err(err);
        }

        let mut inner = self.inner.write().await;
        inner.status.state = UpdateOperationState::Installing;
        inner.status.install_blocked_by.clear();
        inner.status.error = None;
        Ok(inner.status.clone())
    }

    pub async fn cancel_update(&self) -> Result<UpdateStatus, UpdateError> {
        let _guard = self.operation.lock().await;
        let staged_dir = {
            let inner = self.inner.read().await;
            inner.staged.as_ref().map(|staged| staged.dir.clone())
        };
        if let Some(dir) = staged_dir {
            match tokio::fs::remove_dir_all(&dir).await {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(UpdateError::from(err)),
            }
        }

        let mut inner = self.inner.write().await;
        inner.status.state = UpdateOperationState::Idle;
        inner.status.staged_version = None;
        inner.status.install_blocked_by.clear();
        inner.status.error = None;
        inner.staged = None;
        Ok(inner.status.clone())
    }

    pub fn spawn_background_checker(
        self: Arc<Self>,
        app_state: AppState,
    ) -> tokio::task::JoinHandle<()> {
        crate::diagnostics::logging::spawn_logged("update-checker", async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            loop {
                let settings = app_state.settings.read().await.clone();
                if settings.auto_update_enabled
                    && let Err(err) = self.check_for_updates(&settings, false).await
                {
                    tracing::warn!(error = %err.summary_for_log(), "background update check failed");
                }

                let interval = settings.update_check_interval_hours.max(1);
                tokio::time::sleep(Duration::from_secs(interval.saturating_mul(3600))).await;
            }
        })
    }

    async fn set_state(&self, state: UpdateOperationState, error: Option<String>) {
        let mut inner = self.inner.write().await;
        inner.status.state = state;
        inner.status.error = error;
        inner.status.install_blocked_by.clear();
    }

    async fn fail(&self, error: &UpdateError) {
        // Every manual check/download/install failure funnels through
        // here; previously only the UI status carried the error. The log
        // gets the sanitized summary (no full paths, URL queries or
        // credentials); the status keeps the original message verbatim.
        tracing::error!(error = %error.summary_for_log(), "update operation failed");
        let mut inner = self.inner.write().await;
        inner.status.state = UpdateOperationState::Failed;
        inner.status.error = Some(error.to_string());
    }
}

/// Apply a freshly selected candidate to the shared state. When the
/// candidate is the version already staged on disk, keep the `Staged`
/// state instead of downgrading to `Available`: otherwise the next
/// `download_update` would miss its reuse guard, delete the good staged
/// directory, and lose a usable update if the re-download failed.
fn apply_candidate_selection(inner: &mut UpdateInner, selected: Option<UpdateCandidate>) {
    if let Some(candidate) = selected {
        let already_staged = inner
            .staged
            .as_ref()
            .is_some_and(|staged| staged.version == candidate.version)
            || inner.status.staged_version.as_deref() == Some(candidate.version.as_str());
        if already_staged {
            inner.status.state = UpdateOperationState::Staged;
            inner.status.staged_version = Some(candidate.version.clone());
        } else {
            inner.status.state = UpdateOperationState::Available;
        }
        inner.status.latest_version = Some(candidate.version.clone());
        inner.status.release_url = Some(candidate.release_url.clone());
        inner.candidate = Some(candidate);
    } else {
        inner.status.state = UpdateOperationState::UpToDate;
        inner.status.latest_version = None;
        inner.status.release_url = None;
        inner.candidate = None;
    }
}

/// Drop the staged pointers only when a failed staging attempt
/// invalidated that staged directory. `stage_update` deletes only the
/// candidate version's directory up front, so a staged update for a
/// different version survives a failed download untouched.
fn forget_staged_if_invalidated(inner: &mut UpdateInner, candidate_version: &str) {
    let invalidated = inner.status.staged_version.as_deref() == Some(candidate_version)
        || inner
            .staged
            .as_ref()
            .is_some_and(|staged| staged.version == candidate_version);
    if invalidated {
        inner.staged = None;
        inner.status.staged_version = None;
    }
}

pub(crate) fn http_status_for_error(kind: UpdateErrorKind) -> axum::http::StatusCode {
    match kind {
        UpdateErrorKind::NotFound => axum::http::StatusCode::NOT_FOUND,
        UpdateErrorKind::Conflict => axum::http::StatusCode::CONFLICT,
        UpdateErrorKind::InvalidRelease => axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        UpdateErrorKind::Unsupported => axum::http::StatusCode::NOT_IMPLEMENTED,
        UpdateErrorKind::Io | UpdateErrorKind::Network | UpdateErrorKind::Unexpected => {
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

pub(crate) fn schedule_process_exit_for_update() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(700));
        std::process::exit(0);
    });
}

fn unix_now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
    .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::{
        assets::{ReleaseAssetInfo, RequiredAssets},
        staging::{StagedAssetPaths, StagedUpdate},
        state::UpdateCandidate,
    };
    use std::collections::HashMap;

    fn test_manager(root: &std::path::Path) -> UpdateManager {
        let mut manager = UpdateManager::new(root);
        manager.staging_root = root.join("staging");
        manager
    }

    fn dead_asset(name: &str) -> ReleaseAssetInfo {
        ReleaseAssetInfo {
            name: name.to_owned(),
            // Port 1 on loopback refuses immediately: staging fails fast
            // without any external network.
            download_url: format!("http://127.0.0.1:1/{name}"),
            size: 0,
        }
    }

    fn candidate(version: &str) -> UpdateCandidate {
        UpdateCandidate {
            version: version.to_owned(),
            tag: format!("v{version}"),
            release_url: "https://example.invalid/release".to_owned(),
            prerelease: false,
            assets: RequiredAssets {
                server: dead_asset("server"),
                runtime: dead_asset("runtime"),
                updater: dead_asset("updater"),
                checksums: dead_asset("SHA256SUMS.txt"),
                msi: None,
            },
        }
    }

    fn staged_update(version: &str, dir: std::path::PathBuf) -> StagedUpdate {
        StagedUpdate {
            version: version.to_owned(),
            tag: format!("v{version}"),
            release_url: "https://example.invalid/release".to_owned(),
            assets: StagedAssetPaths {
                server: dir.join("server"),
                runtime: dir.join("runtime"),
                updater: dir.join("updater"),
                checksums: dir.join("SHA256SUMS.txt"),
                msi: None,
            },
            dir,
            hashes: HashMap::new(),
        }
    }

    async fn seed_staged(manager: &UpdateManager, version: &str) {
        let staged = staged_update(version, manager.staging_root.join(format!("v{version}")));
        let mut inner = manager.inner.write().await;
        inner.status.state = UpdateOperationState::Staged;
        inner.status.staged_version = Some(version.to_owned());
        inner.staged = Some(staged);
    }

    #[tokio::test]
    async fn failed_download_of_other_version_preserves_staged_update() {
        let root = tempfile::tempdir().expect("temp root");
        let manager = test_manager(root.path());
        seed_staged(&manager, "1.0.0").await;
        manager.inner.write().await.candidate = Some(candidate("9.9.9"));

        let result = manager.download_update().await;
        assert!(result.is_err(), "dead upstream must fail the download");

        let inner = manager.inner.read().await;
        assert_eq!(inner.status.state, UpdateOperationState::Failed);
        assert!(inner.status.error.is_some(), "failure records its error");
        // Staging deletes only the candidate (9.9.9) directory, so the
        // verified 1.0.0 staged update on disk must stay reachable.
        assert_eq!(
            inner.staged.as_ref().map(|staged| staged.version.as_str()),
            Some("1.0.0"),
            "staged pointer for another version must survive a failed download"
        );
        assert_eq!(inner.status.staged_version.as_deref(), Some("1.0.0"));
    }

    #[tokio::test]
    async fn failed_download_of_same_version_forgets_staged_pointer() {
        let root = tempfile::tempdir().expect("temp root");
        let manager = test_manager(root.path());
        seed_staged(&manager, "9.9.9").await;

        // The same-version failure path is unreachable through
        // `download_update` (it short-circuits on reuse), so exercise
        // the invalidated-pointer helper directly.
        let mut inner = manager.inner.write().await;
        forget_staged_if_invalidated(&mut inner, "1.0.0");
        assert!(
            inner.staged.is_some(),
            "a different version's failed attempt must not drop the pointer"
        );
        forget_staged_if_invalidated(&mut inner, "9.9.9");
        assert!(
            inner.staged.is_none(),
            "staging deletes this version's directory up front, so its \
             pointer is stale and must be dropped"
        );
        assert_eq!(inner.status.staged_version, None);
    }

    #[tokio::test]
    async fn check_result_for_staged_version_keeps_staged_state_and_download_noops() {
        let root = tempfile::tempdir().expect("temp root");
        let manager = test_manager(root.path());
        seed_staged(&manager, "9.9.9").await;

        // Simulate a re-check finding the same version already staged:
        // the state must not downgrade `Staged` to `Available`.
        {
            let mut inner = manager.inner.write().await;
            apply_candidate_selection(&mut inner, Some(candidate("9.9.9")));
            assert_eq!(inner.status.state, UpdateOperationState::Staged);
            assert_eq!(inner.status.staged_version.as_deref(), Some("9.9.9"));
            assert_eq!(
                inner.candidate.as_ref().map(|c| c.version.as_str()),
                Some("9.9.9")
            );
        }

        // Every asset URL is dead; success here proves the staged copy
        // was reused instead of deleted and re-downloaded.
        let status = manager
            .download_update()
            .await
            .expect("already-staged download short-circuits after re-check");
        assert_eq!(status.state, UpdateOperationState::Staged);
        assert_eq!(status.staged_version.as_deref(), Some("9.9.9"));

        // A different candidate still lands in `Available`.
        let mut inner = manager.inner.write().await;
        apply_candidate_selection(&mut inner, Some(candidate("10.0.0")));
        assert_eq!(inner.status.state, UpdateOperationState::Available);
    }

    #[tokio::test]
    async fn already_staged_version_download_is_a_noop() {
        let root = tempfile::tempdir().expect("temp root");
        let manager = test_manager(root.path());
        seed_staged(&manager, "9.9.9").await;
        manager.inner.write().await.candidate = Some(candidate("9.9.9"));

        // Every asset URL is dead; success here proves no re-download ran.
        let status = manager
            .download_update()
            .await
            .expect("already-staged download short-circuits");
        assert_eq!(status.state, UpdateOperationState::Staged);
        assert_eq!(status.staged_version.as_deref(), Some("9.9.9"));
    }

    #[cfg(not(target_os = "windows"))]
    #[tokio::test]
    async fn install_apply_failure_lands_in_failed_state_not_stuck_downloading() {
        let root = tempfile::tempdir().expect("temp root");
        let manager = test_manager(root.path());
        let staged = staged_update("9.9.9", root.path().join("staging/v9.9.9"));
        manager.inner.write().await.status.state = UpdateOperationState::Downloading;

        let error = manager
            .apply_staged(&staged, false)
            .await
            .expect_err("apply plan is unsupported off Windows");
        assert_eq!(error.kind, UpdateErrorKind::Unsupported);

        let status = manager.inner.read().await.status.clone();
        assert_eq!(
            status.state,
            UpdateOperationState::Failed,
            "failed install must reach a terminal state, not stay Downloading"
        );
        assert!(
            status
                .error
                .as_deref()
                .is_some_and(|message| message.contains("only supported on Windows")),
            "failure reason recorded: {:?}",
            status.error
        );
    }
}
