//! Persistent offline download manager with playback-aware torrent scheduling,
//! verified cache reuse, safe resumable HTTP transfers, and profile-scoped asset dedup.

pub mod fetch;
pub mod storage;
pub mod types;

pub use fetch::ImageCacheLookup;
pub use storage::{DownloadPaths, paths_overlap};
pub use types::{
    AddAssetPayload, AddDownloadPayload, DownloadAssetWire, DownloadAssetWireStatus,
    DownloadEstimate, DownloadManagerEvent, DownloadNativeDetails, DownloadWire,
    DownloadWireStatus, DownloadsDiskUsage, QueueReason, ResolvedSource, StoredAsset,
    StoredDownload,
};

use crate::net::{LookupFuture, system_dns_lookup};
use crate::routes::compat;
use enginefs::backend::TorrentHandle;
use enginefs::backend::priorities::PlaybackIntent;
use enginefs::{EngineFS, PlaybackActivityEvent};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{Mutex, Notify, RwLock, broadcast};
use tokio_util::sync::CancellationToken;
use url::Url;

const DEFAULT_MAX_CONCURRENT_TRANSFERS: usize = 2;
const BUFFERING_MAX_CONCURRENT_TRANSFERS: usize = 1;
const DESTINATION_SAFETY_MARGIN: u64 = 128 * 1024 * 1024;
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(2);
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(500);
const COPY_CHUNK_BYTES: usize = 256 * 1024;

/// Marker extension inserted ONLY by trusted in-process callers (`core-env`).
/// Requests without a loopback socket peer MUST carry this extension to access
/// authenticated downloader endpoints.
#[derive(Clone, Copy, Debug, Default)]
pub struct TrustedInProcess;

/// Errors returned when retrieving a finished media file for streaming.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaStreamError {
    /// Download ID does not exist.
    NotFound,
    /// Download is not yet finished.
    NotFinished,
    /// Backing file is missing or its volume is unavailable.
    Unavailable,
}

/// Errors returned when adding a download fails validation or admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadAddError {
    /// Invalid request payload (`400`).
    BadRequest(String),
    /// Unsupported or disallowed source URL (`400`).
    UnsupportedSource(String),
    /// Insufficient destination disk space (`507`).
    InsufficientSpace(String),
    /// Persistence or internal error (`500`).
    Internal(String),
}

/// Errors returned by control mutations (pause/resume/remove/retryAssets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadControlError {
    /// Download ID does not exist.
    NotFound,
    /// Invalid state transition.
    InvalidState(String),
    /// Internal persistence error.
    Internal(String),
}

/// RAII guard tracking an active offline playback session on a download ID.
/// Dropping the last guard triggers deferred deletion if requested while playing.
pub struct OfflinePlaybackGuard {
    manager: Arc<DownloadManager>,
    id: String,
}

impl std::fmt::Debug for OfflinePlaybackGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OfflinePlaybackGuard")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for OfflinePlaybackGuard {
    fn drop(&mut self) {
        let manager = Arc::clone(&self.manager);
        let id = self.id.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                manager.release_playback_ref_and_finalize(&id).await;
            });
        } else {
            // Outside an active runtime (rare teardown path), best-effort non-blocking release.
            let _ = manager.try_release_playback_ref(&id);
        }
    }
}

fn is_readable_regular_file(path: &Path) -> bool {
    std::fs::File::open(path).is_ok_and(|file| file.metadata().is_ok_and(|meta| meta.is_file()))
}

struct WorkerDoneGuard {
    done_tx: tokio::sync::watch::Sender<bool>,
    schedule_notify: Arc<Notify>,
}

impl Drop for WorkerDoneGuard {
    fn drop(&mut self) {
        let _ = self.done_tx.send(true);
        self.schedule_notify.notify_one();
    }
}

struct ActiveWorker {
    generation: u64,
    cancel: CancellationToken,
    torrent_hash: Option<String>,
    done: tokio::sync::watch::Receiver<bool>,
}

struct ManagerInner {
    index: types::DownloadsIndexFile,
    index_degraded: bool,
    workers: HashMap<String, ActiveWorker>,
    retiring_workers: HashMap<String, Vec<tokio::sync::watch::Receiver<bool>>>,
    generations: HashMap<String, u64>,
    playback_refs: HashMap<String, usize>,
    reserved_bytes: HashMap<String, u64>,
    scheduler_started: bool,
}

fn prune_retiring_workers(retiring: &mut HashMap<String, Vec<tokio::sync::watch::Receiver<bool>>>) {
    retiring.retain(|_, list| {
        list.retain(|rx| !*rx.borrow());
        !list.is_empty()
    });
}

fn push_retiring(inner: &mut ManagerInner, id: &str, done: tokio::sync::watch::Receiver<bool>) {
    if !*done.borrow() {
        inner
            .retiring_workers
            .entry(id.to_owned())
            .or_default()
            .push(done);
    }
}

/// Coordinates persistent offline downloads independently of the evictable streaming cache.
pub struct DownloadManager {
    paths: DownloadPaths,
    engine: Arc<EngineFS>,
    download_engine: Arc<EngineFS>,
    download_engine_disk_backed: bool,
    ipc_key: RwLock<Option<String>>,
    inner: Mutex<ManagerInner>,
    schedule_notify: Arc<Notify>,
    event_tx: broadcast::Sender<DownloadManagerEvent>,
    http_client: reqwest::Client,
    dns_lookup: fn(&str) -> LookupFuture,
    allow_loopback_http_for_tests: bool,
    image_cache: RwLock<Option<Arc<dyn ImageCacheLookup>>>,
    max_concurrent: AtomicUsize,
    next_generation: AtomicU64,
    shutting_down: AtomicBool,
    sleeping: AtomicBool,
    asset_inflight: dashmap::DashMap<String, Arc<Mutex<()>>>,
}

impl std::fmt::Debug for DownloadManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadManager")
            .field("root", &self.paths.root)
            .field(
                "download_engine_disk_backed",
                &self.download_engine_disk_backed,
            )
            .finish_non_exhaustive()
    }
}

impl DownloadManager {
    /// Creates a new [`DownloadManager`] rooted under `config_dir/downloads`,
    /// reconciling persisted state on disk without starting background tasks yet.
    #[must_use]
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "reports whether the injected download_engine uses persistent disk storage"
    )]
    pub fn new(
        config_dir: &Path,
        engine: Arc<EngineFS>,
        download_engine: Arc<EngineFS>,
        download_engine_disk_backed: bool,
        initial_ipc_key: Option<String>,
    ) -> Arc<Self> {
        let paths = DownloadPaths::from_config_dir(config_dir);
        let _ = paths.ensure_dirs();
        let (mut index, index_loaded_cleanly) = storage::load_index(&paths);
        reconcile_on_startup(&paths, &mut index, index_loaded_cleanly);
        let (event_tx, _) = broadcast::channel(256);
        let http_client = fetch::build_public_client();

        Arc::new(Self {
            paths,
            engine,
            download_engine,
            download_engine_disk_backed,
            ipc_key: RwLock::new(initial_ipc_key.filter(|k| !k.trim().is_empty())),
            inner: Mutex::new(ManagerInner {
                index,
                index_degraded: !index_loaded_cleanly,
                workers: HashMap::new(),
                retiring_workers: HashMap::new(),
                generations: HashMap::new(),
                playback_refs: HashMap::new(),
                reserved_bytes: HashMap::new(),
                scheduler_started: false,
            }),
            schedule_notify: Arc::new(Notify::new()),
            event_tx,
            http_client,
            dns_lookup: system_dns_lookup,
            allow_loopback_http_for_tests: false,
            image_cache: RwLock::new(None),
            max_concurrent: AtomicUsize::new(DEFAULT_MAX_CONCURRENT_TRANSFERS),
            next_generation: AtomicU64::new(1),
            shutting_down: AtomicBool::new(false),
            sleeping: AtomicBool::new(false),
            asset_inflight: dashmap::DashMap::new(),
        })
    }

    #[cfg(test)]
    #[expect(
        dead_code,
        reason = "available for unit tests exercising loopback HTTP transfer flows"
    )]
    pub(crate) fn new_for_test(
        config_dir: &Path,
        engine: Arc<EngineFS>,
        ipc_key: &str,
    ) -> Arc<Self> {
        let paths = DownloadPaths::from_config_dir(config_dir);
        let _ = paths.ensure_dirs();
        let (mut index, index_loaded_cleanly) = storage::load_index(&paths);
        reconcile_on_startup(&paths, &mut index, index_loaded_cleanly);
        let (event_tx, _) = broadcast::channel(256);
        let http_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("test client");
        Arc::new(Self {
            paths,
            engine: Arc::clone(&engine),
            download_engine: engine,
            download_engine_disk_backed: false,
            ipc_key: RwLock::new(Some(ipc_key.to_owned())),
            inner: Mutex::new(ManagerInner {
                index,
                index_degraded: !index_loaded_cleanly,
                workers: HashMap::new(),
                retiring_workers: HashMap::new(),
                generations: HashMap::new(),
                playback_refs: HashMap::new(),
                reserved_bytes: HashMap::new(),
                scheduler_started: false,
            }),
            schedule_notify: Arc::new(Notify::new()),
            event_tx,
            http_client,
            dns_lookup: system_dns_lookup,
            allow_loopback_http_for_tests: true,
            image_cache: RwLock::new(None),
            max_concurrent: AtomicUsize::new(DEFAULT_MAX_CONCURRENT_TRANSFERS),
            next_generation: AtomicU64::new(1),
            shutting_down: AtomicBool::new(false),
            sleeping: AtomicBool::new(false),
            asset_inflight: dashmap::DashMap::new(),
        })
    }

    /// Returns the persistent downloads root directory.
    #[must_use]
    pub fn root_dir(&self) -> &Path {
        &self.paths.root
    }

    /// Installs an optional read-only image cache lookup used before fetching artwork.
    pub async fn set_image_cache_lookup(&self, lookup: Arc<dyn ImageCacheLookup>) {
        *self.image_cache.write().await = Some(lookup);
    }

    /// Configures or replaces the IPC key required by HTTP downloader endpoints.
    pub async fn set_ipc_key(&self, key: Option<String>) {
        *self.ipc_key.write().await = key.filter(|k| !k.trim().is_empty());
    }

    /// Returns `true` when an IPC key is configured and downloader routes are enabled.
    pub async fn is_enabled(&self) -> bool {
        self.ipc_key.read().await.is_some()
    }

    /// Constant-time comparison against the configured IPC key.
    pub async fn verify_ipc_key(&self, candidate: &str) -> bool {
        let guard = self.ipc_key.read().await;
        let Some(expected) = guard.as_deref() else {
            return false;
        };
        constant_time_eq(expected.as_bytes(), candidate.as_bytes())
    }

    /// Subscribes to incremental progress and state-change events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<DownloadManagerEvent> {
        self.event_tx.subscribe()
    }

    /// Starts the background scheduler and playback-activity watcher, and resumes
    /// any pending transfers/assets recovered at startup.
    pub async fn start(self: &Arc<Self>) {
        let already_started = {
            let mut inner = self.inner.lock().await;
            if inner.scheduler_started {
                true
            } else {
                inner.scheduler_started = true;
                false
            }
        };
        if already_started {
            return;
        }

        // Watch foreground torrent playback so downloads immediately yield and resume.
        let mut playback_rx = self.download_engine.subscribe_playback_activity();
        let manager_for_playback = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                match playback_rx.recv().await {
                    Ok(PlaybackActivityEvent::Started { info_hash }) => {
                        manager_for_playback
                            .yield_workers_for_torrent(&info_hash)
                            .await;
                    }
                    Ok(PlaybackActivityEvent::Idle { .. })
                    | Err(broadcast::error::RecvError::Lagged(_)) => {
                        manager_for_playback.schedule_notify.notify_one();
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        // Main scheduler loop.
        let manager = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if manager.shutting_down.load(Ordering::Acquire) {
                    break;
                }
                manager.schedule_tick().await;
                tokio::select! {
                    () = manager.schedule_notify.notified() => {}
                    () = tokio::time::sleep(Duration::from_secs(2)) => {}
                }
            }
        });

        // Kick off any unfinished URL assets recovered on startup.
        let pending_assets: Vec<(String, Vec<String>)> = {
            let inner = self.inner.lock().await;
            inner
                .index
                .items
                .values()
                .filter(|item| !item.pending_removal)
                .filter_map(|item| {
                    let keys: Vec<String> = item
                        .assets
                        .iter()
                        .filter(|a| {
                            a.status == DownloadAssetWireStatus::Pending
                                && a.url.is_some()
                                && !a.inline
                        })
                        .map(|a| a.key.clone())
                        .collect();
                    (!keys.is_empty()).then(|| (item.id.clone(), keys))
                })
                .collect()
        };
        for (id, keys) in pending_assets {
            self.spawn_assets(&id, keys);
        }
        self.schedule_notify.notify_one();
    }

    /// Returns all records in Core-compatible wire format (stable deterministic order).
    pub async fn get_all_wire(&self) -> Vec<DownloadWire> {
        let inner = self.inner.lock().await;
        let mut items: Vec<DownloadWire> = inner
            .index
            .items
            .values()
            .filter(|item| !item.pending_removal)
            .map(StoredDownload::to_wire)
            .collect();
        items.sort_by_key(|item| (item.created_at, item.id.clone()));
        items
    }

    /// Returns a single wire record by ID.
    pub async fn get_wire(&self, id: &str) -> Option<DownloadWire> {
        let inner = self.inner.lock().await;
        inner
            .index
            .items
            .get(id)
            .filter(|item| !item.pending_removal)
            .map(StoredDownload::to_wire)
    }

    /// Returns extended native metadata for all visible records (no secrets),
    /// refreshing availability flags for finished items from file accessibility
    /// and volume identity (independent of destination writability).
    pub async fn list_details(&self) -> Vec<DownloadNativeDetails> {
        let current_vol = storage::volume_identity(&self.paths.root);
        let mut inner = self.inner.lock().await;
        let mut changed = false;
        for item in inner.index.items.values_mut() {
            if self.refresh_item_availability(item, current_vol.as_ref()) {
                changed = true;
            }
        }
        if changed {
            let _ = storage::save_index(&self.paths, &inner.index).await;
        }
        inner
            .index
            .items
            .values()
            .map(StoredDownload::to_details)
            .collect()
    }

    /// Returns extended native metadata for one download ID, refreshing
    /// availability flags from file accessibility and volume identity
    /// (independent of destination writability).
    pub async fn get_details(&self, id: &str) -> Option<DownloadNativeDetails> {
        let current_vol = storage::volume_identity(&self.paths.root);
        let mut inner = self.inner.lock().await;
        let changed = inner
            .index
            .items
            .get_mut(id)
            .is_some_and(|item| self.refresh_item_availability(item, current_vol.as_ref()));
        if changed {
            let _ = storage::save_index(&self.paths, &inner.index).await;
        }
        inner.index.items.get(id).map(StoredDownload::to_details)
    }

    fn refresh_item_availability(
        &self,
        item: &mut StoredDownload,
        current_vol: Option<&types::VolumeIdentity>,
    ) -> bool {
        if item.pending_removal || item.status != DownloadWireStatus::Finished {
            return false;
        }
        let vol_ok = item.volume_id.is_none()
            || current_vol.is_none()
            || item.volume_id.as_ref() == current_vol;
        let (next_published, next_reason) = if vol_ok {
            let readable = self
                .paths
                .media_path(&item.id)
                .is_some_and(|path| is_readable_regular_file(&path));
            if readable {
                (true, QueueReason::None)
            } else {
                (false, QueueReason::FileMissing)
            }
        } else {
            (false, QueueReason::DriveUnavailable)
        };
        let reason_matches = item.queue_reason == next_reason
            || (next_reason == QueueReason::None
                && !matches!(
                    item.queue_reason,
                    QueueReason::FileMissing | QueueReason::DriveUnavailable
                ));
        if item.media_published == next_published && reason_matches {
            return false;
        }
        item.media_published = next_published;
        if next_reason != QueueReason::None
            || matches!(
                item.queue_reason,
                QueueReason::FileMissing | QueueReason::DriveUnavailable
            )
        {
            item.queue_reason = next_reason;
        }
        true
    }

    /// Synchronously checks whether a finished download's backing file exists on the
    /// expected volume and is not pending removal. Used by Quick Play fallbacks.
    #[must_use]
    pub fn is_download_available_sync(&self, id: &str) -> bool {
        let Some(path) = self.paths.media_path(id) else {
            return false;
        };
        if !std::fs::metadata(&path).is_ok_and(|meta| meta.is_file()) {
            return false;
        }
        let Ok(inner) = self.inner.try_lock() else {
            return true;
        };
        let Some(item) = inner.index.items.get(id) else {
            return false;
        };
        if item.pending_removal || item.status != DownloadWireStatus::Finished {
            return false;
        }
        if let Some(expected_vol) = &item.volume_id
            && let Some(current_vol) = storage::volume_identity(&self.paths.root)
            && expected_vol != &current_vol
        {
            return false;
        }
        true
    }

    /// Returns current disk usage and volume availability for persistent downloads.
    pub async fn disk_usage(&self) -> DownloadsDiskUsage {
        let (index_snapshot, reserved_bytes, download_count) = {
            let inner = self.inner.lock().await;
            let reserved = inner
                .reserved_bytes
                .values()
                .copied()
                .fold(0u64, u64::saturating_add);
            (inner.index.clone(), reserved, inner.index.items.len())
        };
        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            let drive_available = storage::is_dir_writable(&paths.root);
            let available_bytes = storage::available_space_bytes(&paths.root);
            let (media_bytes, asset_bytes) = storage::compute_disk_bytes(&paths, &index_snapshot);
            DownloadsDiskUsage {
                media_bytes,
                asset_bytes,
                reserved_bytes,
                available_bytes,
                drive_available,
                download_count,
            }
        })
        .await
        .unwrap_or_default()
    }

    /// Estimates cached bytes, remaining network transfer, and destination space for a torrent file.
    pub async fn estimate_torrent(
        &self,
        info_hash: &str,
        requested_idx: &str,
        filters: &[String],
        total_hint: u64,
    ) -> DownloadEstimate {
        let mut cached_bytes = 0u64;
        let mut total_bytes = total_hint;
        let hash_lower = info_hash.to_ascii_lowercase();

        if let Some(engine) = self.download_engine.get_engine(&hash_lower).await {
            let files = engine.handle.get_files().await;
            let candidates: Vec<compat::FileCandidate<'_>> = files
                .iter()
                .enumerate()
                .map(|(index, file)| compat::FileCandidate {
                    index,
                    name: &file.name,
                    length: file.length,
                })
                .collect();
            if let Ok(idx) = compat::resolve_file_idx(requested_idx, &candidates, filters)
                && let Some(coverage) = engine.handle.file_piece_coverage(idx).await
            {
                cached_bytes = coverage.cached_bytes;
                total_bytes = coverage.total_bytes;
            }
        }

        let paths = self.paths.clone();
        let reserved = {
            let inner = self.inner.lock().await;
            inner
                .reserved_bytes
                .values()
                .copied()
                .fold(0u64, u64::saturating_add)
        };
        let available_bytes =
            tokio::task::spawn_blocking(move || storage::available_space_bytes(&paths.root))
                .await
                .ok()
                .flatten();

        let remaining_network_bytes = total_bytes.saturating_sub(cached_bytes);
        let required_destination_bytes = total_bytes;
        let has_enough_space = match available_bytes {
            Some(avail) => {
                avail
                    >= required_destination_bytes
                        .saturating_add(reserved)
                        .saturating_add(DESTINATION_SAFETY_MARGIN)
            }
            None => true,
        };

        DownloadEstimate {
            total_bytes,
            cached_bytes,
            remaining_network_bytes,
            required_destination_bytes,
            available_bytes,
            has_enough_space,
        }
    }

    /// Returns number of active or queued-running downloads.
    pub async fn active_transfer_count(&self) -> usize {
        let inner = self.inner.lock().await;
        inner
            .index
            .items
            .values()
            .filter(|item| item.status == DownloadWireStatus::Running && !item.pending_removal)
            .count()
    }

    /// Returns number of downloads currently open for offline playback.
    pub async fn active_offline_playback_count(&self) -> usize {
        let inner = self.inner.lock().await;
        inner.playback_refs.values().sum()
    }

    /// Adjusts transfer concurrency when the player is buffering/seeking.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "direct state setter mirroring player buffering flag"
    )]
    pub fn set_player_buffering(&self, buffering: bool) {
        let next = if buffering {
            BUFFERING_MAX_CONCURRENT_TRANSFERS
        } else {
            DEFAULT_MAX_CONCURRENT_TRANSFERS
        };
        let prev = self.max_concurrent.swap(next, Ordering::AcqRel);
        if prev != next && !buffering {
            self.schedule_notify.notify_one();
        }
    }

    /// Validates, persists, and schedules a new download from `POST add`.
    ///
    /// # Errors
    ///
    /// Returns [`DownloadAddError`] if payload validation fails, the source is unsupported
    /// or non-public, disk is unavailable/full, or index persistence fails.
    #[expect(
        clippy::too_many_lines,
        reason = "atomic admission validates source, stages inline assets, persists record, and wakes scheduler"
    )]
    pub async fn add_download(
        self: &Arc<Self>,
        payload: AddDownloadPayload,
    ) -> Result<DownloadWire, DownloadAddError> {
        types::validate_add_payload(&payload).map_err(DownloadAddError::BadRequest)?;

        let source = resolve_source(
            &payload.url,
            payload.package.as_ref(),
            self.allow_loopback_http_for_tests,
        )
        .map_err(DownloadAddError::UnsupportedSource)?;
        if let ResolvedSource::Unsupported { reason } = &source {
            return Err(DownloadAddError::UnsupportedSource(reason.clone()));
        }

        if !storage::is_dir_writable(&self.paths.root) {
            return Err(DownloadAddError::InsufficientSpace(
                "Downloads directory is unavailable or not writable".to_owned(),
            ));
        }

        let id = uuid::Uuid::new_v4().simple().to_string();
        let created_at = chrono::Utc::now().timestamp_millis();
        let owner_profile_id = extract_owner_profile_id(payload.package.as_ref());
        let episode_order = extract_episode_order(payload.package.as_ref());
        let (file_name, display_name) =
            extract_display_names(&payload.url, payload.package.as_ref());
        let total_hint = extract_total_hint(payload.package.as_ref());
        let volume_id = storage::volume_identity(&self.paths.root);

        if total_hint > 0 {
            let paths = self.paths.clone();
            let reserved = {
                let inner = self.inner.lock().await;
                inner
                    .reserved_bytes
                    .values()
                    .copied()
                    .fold(0u64, u64::saturating_add)
            };
            if let Ok(Some(avail)) =
                tokio::task::spawn_blocking(move || storage::available_space_bytes(&paths.root))
                    .await
            {
                let required = total_hint
                    .saturating_add(reserved)
                    .saturating_add(DESTINATION_SAFETY_MARGIN);
                if avail < required {
                    return Err(DownloadAddError::InsufficientSpace(format!(
                        "Not enough free disk space for download ({avail} bytes available)"
                    )));
                }
            }
        }

        let mut stored_assets = Vec::new();
        let mut pending_url_asset_keys = Vec::new();
        let mut inline_blobs: Vec<(String, String, Vec<u8>)> = Vec::new();

        if let Some(assets) = payload.assets {
            for asset in assets {
                if let Some(content) = asset.content {
                    let bytes = serde_json::to_vec(&content)
                        .map_err(|err| DownloadAddError::BadRequest(err.to_string()))?;
                    let ct = "application/json".to_owned();
                    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                    inline_blobs.push((asset.key.clone(), ct.clone(), bytes));
                    stored_assets.push(StoredAsset {
                        key: asset.key,
                        status: DownloadAssetWireStatus::Finished,
                        url: None,
                        inline: true,
                        lang: asset.lang,
                        label: asset.label,
                        id: asset.id,
                        size: Some(size),
                        content_type: Some(ct),
                        shared_hash: None,
                        error: None,
                    });
                } else if let Some(url) = asset.url {
                    pending_url_asset_keys.push(asset.key.clone());
                    stored_assets.push(StoredAsset {
                        key: asset.key,
                        status: DownloadAssetWireStatus::Pending,
                        url: Some(url),
                        inline: false,
                        lang: asset.lang,
                        label: asset.label,
                        id: asset.id,
                        size: None,
                        content_type: None,
                        shared_hash: None,
                        error: None,
                    });
                }
            }
        }

        let record = StoredDownload {
            id: id.clone(),
            url: payload.url,
            source,
            status: DownloadWireStatus::Running,
            queue_reason: QueueReason::WaitingForSlot,
            progress: 0.0,
            total: total_hint,
            downloaded: 0,
            speed: 0,
            error: None,
            file_name,
            name: display_name,
            player_url: payload.player_url,
            created_at,
            content_type: None,
            owner_profile_id: owner_profile_id.clone(),
            package: payload.package,
            assets: stored_assets,
            probed_tracks: None,
            volume_id,
            pending_removal: false,
            media_published: false,
            episode_order,
        };

        let wire = {
            let mut inner = self.inner.lock().await;
            let mut staged_record = record;
            // Stage inline snapshots durably (profile-scoped dedup for `meta`).
            for (key, ct, bytes) in inline_blobs {
                let (shared_key, size) = storage::store_shared_asset(
                    &self.paths,
                    &mut inner.index,
                    owner_profile_id.as_deref(),
                    &ct,
                    &bytes,
                )
                .await
                .map_err(|err| DownloadAddError::Internal(err.to_string()))?;
                if let Some(asset) = staged_record.assets.iter_mut().find(|a| a.key == key) {
                    asset.shared_hash = Some(shared_key);
                    asset.size = Some(size);
                }
            }
            if total_hint > 0 {
                inner.reserved_bytes.insert(id.clone(), total_hint);
            }
            let wire = staged_record.to_wire();
            inner.index.items.insert(id.clone(), staged_record);
            if let Err(err) = storage::save_index(&self.paths, &inner.index).await {
                inner.index.items.remove(&id);
                inner.reserved_bytes.remove(&id);
                let _ = storage::reconcile_shared_asset_refs(&self.paths, &mut inner.index);
                return Err(DownloadAddError::Internal(err.to_string()));
            }
            wire
        };

        self.emit(DownloadManagerEvent::StateChanged {
            id: id.clone(),
            status: Some(DownloadWireStatus::Running),
            queue_reason: QueueReason::WaitingForSlot,
            removed: false,
        });

        if !pending_url_asset_keys.is_empty() {
            self.spawn_assets(&id, pending_url_asset_keys);
        }
        self.schedule_notify.notify_one();

        Ok(wire)
    }

    /// Pauses a running download, checkpointing its partial offset.
    ///
    /// # Errors
    ///
    /// Returns [`DownloadControlError`] if the ID does not exist or persistence fails.
    pub async fn pause(&self, id: &str) -> Result<(), DownloadControlError> {
        let (cancel, mut waiters) = {
            let mut inner = self.inner.lock().await;
            prune_retiring_workers(&mut inner.retiring_workers);
            if !inner.index.items.contains_key(id) {
                return Err(DownloadControlError::NotFound);
            }
            let retired = inner.workers.remove(id);
            let cancel = retired.as_ref().map(|w| w.cancel.clone());
            if let Some(worker) = retired {
                push_retiring(&mut inner, id, worker.done);
            }
            let waiters = inner.retiring_workers.get(id).cloned().unwrap_or_default();
            let next_gen = self.next_generation.fetch_add(1, Ordering::AcqRel);
            inner.generations.insert(id.to_owned(), next_gen);
            let Some(item) = inner.index.items.get_mut(id) else {
                return Err(DownloadControlError::NotFound);
            };
            if matches!(item.status, DownloadWireStatus::Finished) {
                return Err(DownloadControlError::InvalidState(
                    "download is already finished".to_owned(),
                ));
            }
            if item.status == DownloadWireStatus::Error {
                return Err(DownloadControlError::InvalidState(
                    "cannot pause a failed download".to_owned(),
                ));
            }
            item.status = DownloadWireStatus::Paused;
            item.queue_reason = QueueReason::PausedByUser;
            item.speed = 0;
            if let Some(partial) = self.paths.partial_path(id)
                && let Ok(meta) = std::fs::metadata(&partial)
            {
                item.downloaded = meta.len();
                item.progress = types::compute_progress(item.downloaded, item.total);
            }
            inner.reserved_bytes.remove(id);
            let save_res = storage::save_index(&self.paths, &inner.index).await;
            if let Err(err) = save_res {
                if let Some(token) = cancel {
                    token.cancel();
                }
                return Err(DownloadControlError::Internal(err.to_string()));
            }
            (cancel, waiters)
        };
        if let Some(token) = cancel {
            token.cancel();
        }
        // Wait for the retired worker to finish flushing/closing its file handles
        // before returning so any subsequent resume gets exclusive ownership.
        for rx in &mut waiters {
            let _ = rx.wait_for(|&done| done).await;
        }
        self.emit(DownloadManagerEvent::StateChanged {
            id: id.to_owned(),
            status: Some(DownloadWireStatus::Paused),
            queue_reason: QueueReason::PausedByUser,
            removed: false,
        });
        self.schedule_notify.notify_one();
        Ok(())
    }

    /// Resumes a paused download or retries a failed one under the same ID.
    ///
    /// # Errors
    ///
    /// Returns [`DownloadControlError`] if the ID does not exist, is already finished,
    /// or the destination drive is unavailable.
    pub async fn resume(self: &Arc<Self>, id: &str) -> Result<(), DownloadControlError> {
        let retry_asset_keys = {
            let mut inner = self.inner.lock().await;
            let remaining_to_reserve = {
                let Some(item) = inner.index.items.get_mut(id) else {
                    return Err(DownloadControlError::NotFound);
                };
                if item.pending_removal {
                    return Err(DownloadControlError::InvalidState(
                        "download is awaiting removal".to_owned(),
                    ));
                }
                if item.status == DownloadWireStatus::Finished {
                    return Err(DownloadControlError::InvalidState(
                        "download is already finished".to_owned(),
                    ));
                }
                if !storage::is_dir_writable(&self.paths.root) {
                    item.queue_reason = QueueReason::DriveUnavailable;
                    return Err(DownloadControlError::InvalidState(
                        "downloads drive is unavailable".to_owned(),
                    ));
                }
                if item.status == DownloadWireStatus::Error {
                    // Retry starts fresh with the original URL/source and ID, preserving
                    // createdAt, package, and assets (matching server 4.25.2).
                    if let Some(partial) = self.paths.partial_path(id) {
                        let _ = std::fs::remove_file(partial);
                    }
                    item.downloaded = 0;
                    item.progress = 0.0;
                    item.error = None;
                }
                item.status = DownloadWireStatus::Running;
                item.queue_reason = QueueReason::WaitingForSlot;
                item.speed = 0;
                (item.total > 0).then(|| item.total.saturating_sub(item.downloaded))
            };
            if let Some(remaining) = remaining_to_reserve {
                inner.reserved_bytes.insert(id.to_owned(), remaining);
            }
            let retry_keys: Vec<String> = inner
                .index
                .items
                .get_mut(id)
                .map(|item| {
                    item.assets
                        .iter_mut()
                        .filter(|a| a.status == DownloadAssetWireStatus::Error && a.url.is_some())
                        .map(|a| {
                            a.status = DownloadAssetWireStatus::Pending;
                            a.error = None;
                            a.key.clone()
                        })
                        .collect()
                })
                .unwrap_or_default();
            storage::save_index(&self.paths, &inner.index)
                .await
                .map_err(|err| DownloadControlError::Internal(err.to_string()))?;
            retry_keys
        };
        if !retry_asset_keys.is_empty() {
            self.spawn_assets(id, retry_asset_keys);
        }
        self.emit(DownloadManagerEvent::StateChanged {
            id: id.to_owned(),
            status: Some(DownloadWireStatus::Running),
            queue_reason: QueueReason::WaitingForSlot,
            removed: false,
        });
        self.schedule_notify.notify_one();
        Ok(())
    }

    /// Retries only failed URL assets (e.g. missing subtitles or artwork) without
    /// touching or re-downloading the video file.
    ///
    /// # Errors
    ///
    /// Returns [`DownloadControlError`] if the ID does not exist or persistence fails.
    pub async fn retry_missing_assets(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<usize, DownloadControlError> {
        let keys = {
            let mut inner = self.inner.lock().await;
            let Some(item) = inner.index.items.get_mut(id) else {
                return Err(DownloadControlError::NotFound);
            };
            let mut keys = Vec::new();
            for asset in &mut item.assets {
                if asset.status == DownloadAssetWireStatus::Error
                    && asset.url.is_some()
                    && !asset.inline
                {
                    asset.status = DownloadAssetWireStatus::Pending;
                    asset.error = None;
                    keys.push(asset.key.clone());
                }
            }
            if !keys.is_empty() {
                storage::save_index(&self.paths, &inner.index)
                    .await
                    .map_err(|err| DownloadControlError::Internal(err.to_string()))?;
            }
            keys
        };
        let count = keys.len();
        if count > 0 {
            self.spawn_assets(id, keys);
            self.emit(DownloadManagerEvent::StateChanged {
                id: id.to_owned(),
                status: None,
                queue_reason: QueueReason::None,
                removed: false,
            });
        }
        Ok(count)
    }

    /// Stops active work and deletes media, assets, and index record for `id`.
    /// Defers physical deletion while offline playback holds the file open.
    ///
    /// # Errors
    ///
    /// Returns [`DownloadControlError`] if the ID does not exist or persistence fails.
    pub async fn remove(&self, id: &str) -> Result<(), DownloadControlError> {
        let (cancel, mut waiters, remove_paths, deferred) = {
            let mut inner = self.inner.lock().await;
            prune_retiring_workers(&mut inner.retiring_workers);
            if !inner.index.items.contains_key(id) {
                return Err(DownloadControlError::NotFound);
            }
            let retired = inner.workers.remove(id);
            let cancel = retired.as_ref().map(|w| w.cancel.clone());
            if let Some(worker) = retired {
                push_retiring(&mut inner, id, worker.done);
            }
            let waiters = inner.retiring_workers.get(id).cloned().unwrap_or_default();
            let next_gen = self.next_generation.fetch_add(1, Ordering::AcqRel);
            inner.generations.insert(id.to_owned(), next_gen);

            let in_use = inner.playback_refs.get(id).copied().unwrap_or(0) > 0;
            // Stage index mutations against a clone so failed persistence never leaves
            // the in-memory record or shared-asset refcounts discarded.
            let mut staged = inner.index.clone();
            let (paths_to_delete, deferred) = if in_use {
                if let Some(item) = staged.items.get_mut(id) {
                    item.pending_removal = true;
                    item.queue_reason = QueueReason::RemovalDeferred;
                    item.speed = 0;
                }
                (Vec::new(), true)
            } else {
                let removed = staged.items.remove(id);
                let mut paths_to_delete = Vec::new();
                if let Some(item) = removed {
                    for asset in item.assets {
                        if let Some(shared_key) = asset.shared_hash
                            && let Some(path) =
                                storage::release_shared_asset(&self.paths, &mut staged, &shared_key)
                        {
                            paths_to_delete.push(path);
                        }
                    }
                }
                (paths_to_delete, false)
            };
            if let Err(err) = storage::save_index(&self.paths, &staged).await {
                if let Some(token) = cancel {
                    token.cancel();
                }
                return Err(DownloadControlError::Internal(err.to_string()));
            }
            inner.index = staged;
            inner.reserved_bytes.remove(id);
            (cancel, waiters, paths_to_delete, deferred)
        };

        if let Some(token) = cancel {
            token.cancel();
        }
        // Wait for any retiring worker to close files before deleting them on disk.
        for rx in &mut waiters {
            let _ = rx.wait_for(|&done| done).await;
        }
        if deferred {
            self.emit(DownloadManagerEvent::StateChanged {
                id: id.to_owned(),
                status: None,
                queue_reason: QueueReason::RemovalDeferred,
                removed: true,
            });
            return Ok(());
        }

        self.delete_item_files(id, remove_paths).await;
        self.emit(DownloadManagerEvent::StateChanged {
            id: id.to_owned(),
            status: None,
            queue_reason: QueueReason::None,
            removed: true,
        });
        self.schedule_notify.notify_one();
        Ok(())
    }

    async fn delete_item_files(&self, id: &str, shared_paths: Vec<PathBuf>) {
        if let Some(media) = self.paths.media_path(id) {
            let _ = tokio::fs::remove_file(media).await;
        }
        if let Some(part) = self.paths.partial_path(id) {
            let _ = tokio::fs::remove_file(part).await;
        }
        if let Some(dir) = self.paths.item_assets_dir(id) {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
        for path in shared_paths {
            let _ = tokio::fs::remove_file(path).await;
        }
    }

    /// Acquires an active offline playback guard for `id` if the file is finished and exists.
    ///
    /// # Errors
    ///
    /// Returns [`MediaStreamError`] if the download is missing, pending removal, not finished,
    /// or its persisted media file cannot be stat'd.
    pub async fn acquire_offline_playback(
        self: &Arc<Self>,
        id: &str,
    ) -> Result<(PathBuf, u64, String, OfflinePlaybackGuard), MediaStreamError> {
        let mut inner = self.inner.lock().await;
        let Some(item) = inner.index.items.get_mut(id) else {
            return Err(MediaStreamError::NotFound);
        };
        if item.pending_removal {
            return Err(MediaStreamError::NotFound);
        }
        if item.status != DownloadWireStatus::Finished {
            return Err(MediaStreamError::NotFinished);
        }
        let Some(path) = self.paths.media_path(id) else {
            return Err(MediaStreamError::Unavailable);
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            item.media_published = false;
            item.queue_reason = QueueReason::FileMissing;
            return Err(MediaStreamError::Unavailable);
        };
        if !meta.is_file() {
            return Err(MediaStreamError::Unavailable);
        }
        let ct = item.content_type.clone().unwrap_or_else(|| {
            types::guess_media_content_type(item.file_name.as_deref()).to_owned()
        });
        *inner.playback_refs.entry(id.to_owned()).or_insert(0) += 1;
        drop(inner);
        Ok((
            path,
            meta.len(),
            ct,
            OfflinePlaybackGuard {
                manager: Arc::clone(self),
                id: id.to_owned(),
            },
        ))
    }

    fn try_release_playback_ref(&self, id: &str) -> bool {
        if let Ok(mut inner) = self.inner.try_lock() {
            if let Some(count) = inner.playback_refs.get_mut(id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    inner.playback_refs.remove(id);
                }
            }
            return true;
        }
        false
    }

    async fn release_playback_ref_and_finalize(&self, id: &str) {
        let remove_paths = {
            let mut inner = self.inner.lock().await;
            if let Some(count) = inner.playback_refs.get_mut(id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    inner.playback_refs.remove(id);
                }
            }
            if inner.playback_refs.get(id).copied().unwrap_or(0) > 0 {
                return;
            }
            if !inner
                .index
                .items
                .get(id)
                .is_some_and(|item| item.pending_removal)
            {
                return;
            }
            let removed = inner.index.items.remove(id);
            let mut paths_to_delete = Vec::new();
            if let Some(item) = removed {
                for asset in item.assets {
                    if let Some(shared_key) = asset.shared_hash
                        && let Some(path) = storage::release_shared_asset(
                            &self.paths,
                            &mut inner.index,
                            &shared_key,
                        )
                    {
                        paths_to_delete.push(path);
                    }
                }
            }
            let _ = storage::save_index(&self.paths, &inner.index).await;
            paths_to_delete
        };
        self.delete_item_files(id, remove_paths).await;
    }

    /// Resolves a finished asset's disk path, MIME type, and byte length.
    pub async fn resolve_asset(&self, id: &str, key: &str) -> Option<(PathBuf, String, u64)> {
        let inner = self.inner.lock().await;
        let item = inner.index.items.get(id)?;
        if item.pending_removal {
            return None;
        }
        let asset = item
            .assets
            .iter()
            .find(|a| a.key == key && a.status == DownloadAssetWireStatus::Finished)?;
        let path = self.paths.resolve_asset_path(&inner.index, id, asset)?;
        let meta = std::fs::metadata(&path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let ct = asset
            .content_type
            .clone()
            .unwrap_or_else(|| types::guess_asset_content_type(None, key, asset.url.as_deref()));
        Some((path, ct, meta.len()))
    }

    /// Pauses currently running downloads for OS suspend, preserving manual pauses.
    pub async fn checkpoint_for_sleep(&self) {
        self.sleeping.store(true, Ordering::Release);
        self.checkpoint_active_with_reason(QueueReason::PausedForSleep)
            .await;
    }

    /// Rechecks destination volume and resumes only jobs paused for sleep.
    pub async fn resume_after_wake(&self) {
        self.sleeping.store(false, Ordering::Release);
        let drive_ok = storage::is_dir_writable(&self.paths.root);
        let woken_ids = {
            let mut inner = self.inner.lock().await;
            let mut woken = Vec::new();
            for item in inner.index.items.values_mut() {
                if item.pending_removal {
                    continue;
                }
                if item.status == DownloadWireStatus::Paused
                    && item.queue_reason == QueueReason::PausedForSleep
                {
                    if drive_ok {
                        item.status = DownloadWireStatus::Running;
                        item.queue_reason = QueueReason::WaitingForSlot;
                        item.speed = 0;
                        woken.push(item.id.clone());
                    } else {
                        item.queue_reason = QueueReason::DriveUnavailable;
                    }
                }
            }
            let _ = storage::save_index(&self.paths, &inner.index).await;
            woken
        };
        for id in woken_ids {
            self.emit(DownloadManagerEvent::StateChanged {
                id,
                status: Some(DownloadWireStatus::Running),
                queue_reason: QueueReason::WaitingForSlot,
                removed: false,
            });
        }
        self.schedule_notify.notify_one();
    }

    /// Checkpoints all active workers for graceful application shutdown.
    pub async fn checkpoint_for_shutdown(&self) {
        self.shutting_down.store(true, Ordering::Release);
        self.checkpoint_active_with_reason(QueueReason::PausedForShutdown)
            .await;
    }

    async fn checkpoint_active_with_reason(&self, reason: QueueReason) {
        let cancels: Vec<CancellationToken> = {
            let mut inner = self.inner.lock().await;
            let drained: Vec<(String, ActiveWorker)> = inner.workers.drain().collect();
            let mut cancels = Vec::with_capacity(drained.len());
            for (id, worker) in drained {
                push_retiring(&mut inner, &id, worker.done);
                cancels.push(worker.cancel);
            }
            for item in inner.index.items.values_mut() {
                if item.status == DownloadWireStatus::Running && !item.pending_removal {
                    item.queue_reason = reason;
                    item.speed = 0;
                    if let Some(partial) = self.paths.partial_path(&item.id)
                        && let Ok(meta) = std::fs::metadata(&partial)
                    {
                        item.downloaded = meta.len();
                        item.progress = types::compute_progress(item.downloaded, item.total);
                    }
                }
            }
            // Never persist an empty degraded index over a quarantined recovery state.
            if !(inner.index_degraded && inner.index.items.is_empty()) {
                let _ = storage::save_index(&self.paths, &inner.index).await;
            }
            cancels
        };
        for token in cancels {
            token.cancel();
        }
    }

    async fn yield_workers_for_torrent(&self, info_hash: &str) {
        let hash_lower = info_hash.to_ascii_lowercase();
        let cancels: Vec<(String, CancellationToken)> = {
            let mut inner = self.inner.lock().await;
            let to_yield: Vec<String> = inner
                .workers
                .iter()
                .filter(|(_, w)| w.torrent_hash.as_deref() == Some(hash_lower.as_str()))
                .map(|(id, _)| id.clone())
                .collect();
            let mut cancels = Vec::new();
            for id in to_yield {
                if let Some(worker) = inner.workers.remove(&id) {
                    push_retiring(&mut inner, &id, worker.done);
                    cancels.push((id.clone(), worker.cancel));
                }
                let next_gen = self.next_generation.fetch_add(1, Ordering::AcqRel);
                inner.generations.insert(id.clone(), next_gen);
                if let Some(item) = inner.index.items.get_mut(&id) {
                    item.queue_reason = QueueReason::WaitingForPlayback;
                    item.speed = 0;
                    if let Some(partial) = self.paths.partial_path(&id)
                        && let Ok(meta) = std::fs::metadata(&partial)
                    {
                        item.downloaded = meta.len();
                        item.progress = types::compute_progress(item.downloaded, item.total);
                    }
                }
            }
            if !cancels.is_empty() {
                let _ = storage::save_index(&self.paths, &inner.index).await;
            }
            cancels
        };
        for (id, token) in cancels {
            token.cancel();
            self.emit(DownloadManagerEvent::StateChanged {
                id,
                status: Some(DownloadWireStatus::Running),
                queue_reason: QueueReason::WaitingForPlayback,
                removed: false,
            });
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "scheduler coordinates global limit, per-torrent serialization, and playback contention atomically"
    )]
    async fn schedule_tick(self: &Arc<Self>) {
        type Candidate = (String, Option<String>, Option<(u32, u32)>, i64);
        if self.shutting_down.load(Ordering::Acquire) || self.sleeping.load(Ordering::Acquire) {
            return;
        }
        let max_concurrent = self.max_concurrent.load(Ordering::Acquire).max(1);
        let candidates: Vec<Candidate> = {
            let mut inner = self.inner.lock().await;
            prune_retiring_workers(&mut inner.retiring_workers);
            if inner.workers.len() >= max_concurrent {
                return;
            }
            inner
                .index
                .items
                .values()
                .filter(|item| {
                    item.status == DownloadWireStatus::Running
                        && !item.pending_removal
                        && !inner.workers.contains_key(&item.id)
                        && !inner.retiring_workers.contains_key(&item.id)
                })
                .map(|item| {
                    let hash = match &item.source {
                        ResolvedSource::Torrent { info_hash, .. } => Some(info_hash.clone()),
                        _ => None,
                    };
                    (item.id.clone(), hash, item.episode_order, item.created_at)
                })
                .collect()
        };
        if candidates.is_empty() {
            return;
        }

        // Sort so pack episodes download in episode order, then oldest first.
        let mut sorted = candidates;
        sorted.sort_by_key(|(id, _, ep, created)| (*ep, *created, id.clone()));

        let mut launched_count = 0usize;
        let mut reason_updates: Vec<(String, QueueReason)> = Vec::new();

        for (id, hash, _, _) in sorted {
            let busy_slots = {
                let inner = self.inner.lock().await;
                inner.workers.len()
            };
            if busy_slots >= max_concurrent {
                break;
            }
            if let Some(ref info_hash) = hash {
                let pack_busy = {
                    let inner = self.inner.lock().await;
                    inner
                        .workers
                        .values()
                        .any(|w| w.torrent_hash.as_deref() == Some(info_hash.as_str()))
                };
                if pack_busy {
                    reason_updates.push((id, QueueReason::WaitingForPackTurn));
                    continue;
                }
                if self.download_engine.has_active_playback(info_hash).await {
                    reason_updates.push((id, QueueReason::WaitingForPlayback));
                    continue;
                }
            }

            let mut inner = self.inner.lock().await;
            prune_retiring_workers(&mut inner.retiring_workers);
            if inner.workers.len() >= max_concurrent
                || inner.workers.contains_key(&id)
                || inner.retiring_workers.contains_key(&id)
            {
                continue;
            }
            if let Some(ref info_hash) = hash
                && inner
                    .workers
                    .values()
                    .any(|w| w.torrent_hash.as_deref() == Some(info_hash.as_str()))
            {
                reason_updates.push((id, QueueReason::WaitingForPackTurn));
                continue;
            }
            let Some(item) = inner.index.items.get_mut(&id) else {
                continue;
            };
            if item.status != DownloadWireStatus::Running || item.pending_removal {
                continue;
            }
            item.queue_reason = QueueReason::None;
            let generation = self.next_generation.fetch_add(1, Ordering::AcqRel);
            let cancel = CancellationToken::new();
            let (done_tx, done_rx) = tokio::sync::watch::channel(false);
            inner.generations.insert(id.clone(), generation);
            inner.workers.insert(
                id.clone(),
                ActiveWorker {
                    generation,
                    cancel: cancel.clone(),
                    torrent_hash: hash,
                    done: done_rx,
                },
            );
            let manager = Arc::clone(self);
            let worker_id = id.clone();
            let schedule_notify = Arc::clone(&self.schedule_notify);
            tokio::spawn(async move {
                let _done_guard = WorkerDoneGuard {
                    done_tx,
                    schedule_notify,
                };
                manager
                    .run_download_worker(worker_id, generation, cancel)
                    .await;
            });
            launched_count += 1;
        }
        let _ = launched_count;

        if !reason_updates.is_empty() {
            let mut inner = self.inner.lock().await;
            for (id, reason) in reason_updates {
                if let Some(item) = inner.index.items.get_mut(&id)
                    && item.status == DownloadWireStatus::Running
                    && item.queue_reason != reason
                {
                    item.queue_reason = reason;
                    self.emit(DownloadManagerEvent::StateChanged {
                        id,
                        status: Some(DownloadWireStatus::Running),
                        queue_reason: reason,
                        removed: false,
                    });
                }
            }
        }
    }

    async fn is_current_worker(&self, id: &str, generation: u64) -> bool {
        let inner = self.inner.lock().await;
        inner
            .workers
            .get(id)
            .is_some_and(|w| w.generation == generation)
    }

    async fn finish_worker_slot(&self, id: &str, generation: u64) {
        let mut inner = self.inner.lock().await;
        if inner
            .workers
            .get(id)
            .is_some_and(|w| w.generation == generation)
        {
            inner.workers.remove(id);
        }
        drop(inner);
        self.schedule_notify.notify_one();
    }

    async fn run_download_worker(
        self: Arc<Self>,
        id: String,
        generation: u64,
        cancel: CancellationToken,
    ) {
        let source = {
            let inner = self.inner.lock().await;
            let Some(item) = inner.index.items.get(&id) else {
                return;
            };
            if item.status != DownloadWireStatus::Running || item.pending_removal {
                return;
            }
            item.source.clone()
        };

        let result = match source {
            ResolvedSource::Http {
                url,
                headers,
                etag,
                last_modified,
            } => {
                self.run_http_transfer(&id, generation, &cancel, url, headers, etag, last_modified)
                    .await
            }
            ResolvedSource::Torrent {
                info_hash,
                requested_idx,
                resolved_file_idx,
                filters,
                trackers,
            } => {
                self.run_torrent_transfer(
                    &id,
                    generation,
                    &cancel,
                    info_hash,
                    requested_idx,
                    resolved_file_idx,
                    filters,
                    trackers,
                )
                .await
            }
            ResolvedSource::Unsupported { reason } => Err(reason),
        };

        if let Err(error) = result
            && !cancel.is_cancelled()
            && self.is_current_worker(&id, generation).await
        {
            self.mark_error(&id, generation, error).await;
        }
        self.finish_worker_slot(&id, generation).await;
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "resumable HTTP transfer keeps Range/If-Range validation, checkpointing, and atomic publish in one flow"
    )]
    async fn run_http_transfer(
        &self,
        id: &str,
        generation: u64,
        cancel: &CancellationToken,
        url_str: String,
        extra_headers: Vec<(String, String)>,
        saved_etag: Option<String>,
        saved_last_modified: Option<String>,
    ) -> Result<(), String> {
        let parsed_url = Url::parse(&url_str).map_err(|_| "invalid download URL".to_owned())?;
        let Some(partial_path) = self.paths.partial_path(id) else {
            return Err("invalid download id".to_owned());
        };
        let Some(final_path) = self.paths.media_path(id) else {
            return Err("invalid download id".to_owned());
        };

        let validator = saved_etag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                saved_last_modified
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
        let existing_len = if validator.is_some() {
            std::fs::metadata(&partial_path).map_or(0, |m| m.len())
        } else {
            // Without a resume validator, restart from byte zero rather than mixing
            // a saved prefix with a potentially changed resource.
            let _ = std::fs::remove_file(&partial_path);
            0
        };
        let range = (existing_len > 0).then_some((existing_len, validator));

        let request_fut = async {
            if self.allow_loopback_http_for_tests
                && matches!(
                    parsed_url.host_str(),
                    Some("127.0.0.1" | "localhost" | "::1")
                )
            {
                let mut req = self.http_client.get(parsed_url.clone());
                if let Some((offset, val)) = range {
                    req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
                    if let Some(val) = val {
                        req = req.header(reqwest::header::IF_RANGE, val);
                    }
                }
                let r = req
                    .send()
                    .await
                    .map_err(|err| format!("request failed: {}", err.without_url()))?;
                Ok((parsed_url, r))
            } else {
                fetch::get_public_following_redirects(
                    &self.http_client,
                    parsed_url,
                    &extra_headers,
                    range,
                    None,
                    self.dns_lookup,
                )
                .await
            }
        };
        let (final_url, mut resp) = tokio::select! {
            () = cancel.cancelled() => return Ok(()),
            res = request_fut => res?,
        };

        if cancel.is_cancelled() {
            return Ok(());
        }

        let status = resp.status();
        let response_ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        if fetch::is_unplayable_media_response(response_ct.as_deref(), &final_url) {
            return Err(
                "Source returned a web page or streaming manifest instead of a media file"
                    .to_owned(),
            );
        }

        let new_etag = fetch::extract_strong_etag(resp.headers());
        let new_last_modified = fetch::extract_last_modified(resp.headers());

        // Handle 416 Range Not Satisfiable by verifying existing length against total.
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            let total = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.strip_prefix("bytes */"))
                .and_then(|s| s.trim().parse::<u64>().ok());
            if let Some(total) = total
                && existing_len == total
                && total > 0
            {
                self.finalize_completed_file(
                    id,
                    generation,
                    &partial_path,
                    &final_path,
                    total,
                    response_ct,
                )
                .await?;
                return Ok(());
            }
            // Otherwise clear stale partial and fail cleanly so retry starts fresh.
            let _ = std::fs::remove_file(&partial_path);
            return Err("Server rejected resume range; retry to restart download".to_owned());
        }

        if !status.is_success() {
            return Err(format!("Source returned HTTP {}", status.as_u16()));
        }

        let (append, mut downloaded, expected_total) =
            if status == reqwest::StatusCode::PARTIAL_CONTENT && existing_len > 0 {
                let range_hdr = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| "Missing Content-Range on 206 response".to_owned())?;
                let (start, _end, total) = fetch::parse_content_range(range_hdr)
                    .ok_or_else(|| "Invalid Content-Range header".to_owned())?;
                let validator_changed = if let Some(old_etag) = saved_etag.as_deref() {
                    new_etag.as_deref().is_some_and(|new| old_etag != new)
                } else if let Some(old_lm) = saved_last_modified.as_deref() {
                    new_last_modified
                        .as_deref()
                        .is_some_and(|new| old_lm != new)
                } else {
                    true
                };
                if start != existing_len || validator_changed {
                    // Never concatenate mismatched versions.
                    let _ = std::fs::remove_file(&partial_path);
                    return Err(
                        "Source file changed while paused; retry to restart download".to_owned(),
                    );
                }
                (true, existing_len, total.unwrap_or(0))
            } else {
                // 200 OK (or server ignored Range): restart cleanly from byte 0.
                let total = resp.content_length().unwrap_or(0);
                (false, 0u64, total)
            };

        {
            let mut inner = self.inner.lock().await;
            let reserve = if let Some(item) = inner.index.items.get_mut(id) {
                if expected_total > 0 {
                    item.total = expected_total;
                }
                if let Some(ct) = &response_ct {
                    item.content_type = Some(ct.clone());
                }
                if let ResolvedSource::Http {
                    etag,
                    last_modified,
                    ..
                } = &mut item.source
                {
                    if new_etag.is_some() {
                        *etag = new_etag;
                    }
                    if new_last_modified.is_some() {
                        *last_modified = new_last_modified;
                    }
                }
                item.downloaded = downloaded;
                item.progress = types::compute_progress(downloaded, item.total);
                (expected_total > 0).then(|| expected_total.saturating_sub(downloaded))
            } else {
                None
            };
            if let Some(remaining) = reserve {
                inner.reserved_bytes.insert(id.to_owned(), remaining);
            }
        }

        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true);
        if append {
            opts.append(true);
        } else {
            opts.truncate(true);
        }
        let mut file = opts
            .open(&partial_path)
            .await
            .map_err(|err| format!("failed to open destination file: {err}"))?;

        let mut last_emit = Instant::now();
        let mut last_checkpoint = Instant::now();
        let mut last_bytes = downloaded;
        let mut speed_window_start = Instant::now();

        loop {
            tokio::select! {
                () = cancel.cancelled() => {
                    let _ = file.flush().await;
                    let _ = file.sync_all().await;
                    self.update_progress_checkpoint(id, generation, downloaded, expected_total, 0, true).await;
                    return Ok(());
                }
                chunk_res = resp.chunk() => {
                    match chunk_res {
                        Ok(Some(chunk)) => {
                            file.write_all(&chunk)
                                .await
                                .map_err(|err| format!("failed writing download data: {err}"))?;
                            downloaded = downloaded.saturating_add(u64::try_from(chunk.len()).unwrap_or(0));
                            let now = Instant::now();
                            if now.duration_since(last_emit) >= PROGRESS_EMIT_INTERVAL {
                                let elapsed = now.duration_since(speed_window_start).as_secs_f64();
                                #[expect(
                                    clippy::as_conversions,
                                    clippy::cast_possible_truncation,
                                    clippy::cast_precision_loss,
                                    clippy::cast_sign_loss,
                                    reason = "speed estimate clamped non-negative bytes/sec"
                                )]
                                let speed = if elapsed > 0.05 {
                                    (downloaded.saturating_sub(last_bytes) as f64 / elapsed).max(0.0) as u64
                                } else {
                                    0
                                };
                                last_emit = now;
                                if elapsed >= 1.0 {
                                    last_bytes = downloaded;
                                    speed_window_start = now;
                                }
                                let persist = now.duration_since(last_checkpoint) >= CHECKPOINT_INTERVAL;
                                if persist {
                                    last_checkpoint = now;
                                }
                                self.update_progress_checkpoint(id, generation, downloaded, expected_total, speed, persist).await;
                            }
                        }
                        Ok(None) => break,
                        Err(err) => {
                            let _ = file.flush().await;
                            return Err(format!("stream interrupted: {}", err.without_url()));
                        }
                    }
                }
            }
        }

        file.flush()
            .await
            .map_err(|err| format!("failed to flush downloaded file: {err}"))?;
        file.sync_all()
            .await
            .map_err(|err| format!("failed to sync downloaded file: {err}"))?;
        drop(file);

        // Known-length mismatch removes corrupt incomplete file and yields error (server 4.25.2).
        if expected_total > 0 && downloaded != expected_total {
            let _ = std::fs::remove_file(&partial_path);
            return Err(format!(
                "download size mismatch (received {downloaded} of {expected_total} bytes)"
            ));
        }

        self.finalize_completed_file(
            id,
            generation,
            &partial_path,
            &final_path,
            downloaded,
            response_ct,
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "torrent transfer resolves exact file index from package filters, reuses complete cache safely, and streams partial files in background mode"
    )]
    async fn run_torrent_transfer(
        &self,
        id: &str,
        generation: u64,
        cancel: &CancellationToken,
        info_hash: String,
        requested_idx: String,
        saved_file_idx: Option<usize>,
        filters: Vec<String>,
        trackers: Vec<String>,
    ) -> Result<(), String> {
        let Some(partial_path) = self.paths.partial_path(id) else {
            return Err("invalid download id".to_owned());
        };
        let Some(final_path) = self.paths.media_path(id) else {
            return Err("invalid download id".to_owned());
        };

        let engine_fs = if self.download_engine_disk_backed {
            Arc::clone(&self.download_engine)
        } else {
            Arc::clone(&self.engine)
        };

        let engine = if let Some(e) = engine_fs.get_engine(&info_hash).await {
            e
        } else {
            let magnet = format!("magnet:?xt=urn:btih:{info_hash}");
            let source = enginefs::backend::TorrentSource::Url(magnet);
            tokio::select! {
                () = cancel.cancelled() => return Ok(()),
                res = engine_fs.add_torrent(source, Some(trackers)) => {
                    res.map_err(|err| format!("failed to start torrent engine: {err}"))?
                }
            }
        };

        let files = tokio::select! {
            () = cancel.cancelled() => return Ok(()),
            files = engine.handle.get_files() => files,
        };
        if files.is_empty() {
            return Err("torrent metadata did not provide any files".to_owned());
        }
        let candidates: Vec<compat::FileCandidate<'_>> = files
            .iter()
            .enumerate()
            .map(|(index, file)| compat::FileCandidate {
                index,
                name: &file.name,
                length: file.length,
            })
            .collect();
        let file_idx = match saved_file_idx.filter(|&i| i < files.len()) {
            Some(idx) => idx,
            None => compat::resolve_file_idx(&requested_idx, &candidates, &filters)?,
        };
        let file_info = files
            .get(file_idx)
            .ok_or_else(|| "resolved torrent file index out of range".to_owned())?;
        let file_size = file_info.length;
        let file_name = file_info.name.clone();
        let content_type = Some(types::guess_media_content_type(Some(&file_name)).to_owned());

        // Persist resolved exact index before transferring so resumes always hit the same episode.
        {
            let mut inner = self.inner.lock().await;
            if let Some(item) = inner.index.items.get_mut(id) {
                item.total = file_size;
                item.file_name = Some(file_name.clone());
                item.content_type.clone_from(&content_type);
                if let ResolvedSource::Torrent {
                    resolved_file_idx, ..
                } = &mut item.source
                {
                    *resolved_file_idx = Some(file_idx);
                }
                inner.reserved_bytes.insert(id.to_owned(), file_size);
                let _ = storage::save_index(&self.paths, &inner.index).await;
            }
        }

        // Fast path: verified complete file already in disk-backed torrent cache ->
        // protect from eviction and copy independently without transferring peer bytes.
        if self.download_engine_disk_backed
            && engine.handle.is_file_complete(file_idx).await
            && let Some(src_path_str) = engine.handle.get_file_path(file_idx).await
        {
            let src_path = PathBuf::from(src_path_str);
            let _copy_guard = engine_fs.protect_copy_file(&info_hash, src_path.clone());
            if let Ok(meta) = tokio::fs::metadata(&src_path).await
                && meta.is_file()
                && meta.len() == file_size
                && file_size > 0
            {
                self.copy_complete_cache_file(
                    id,
                    generation,
                    cancel,
                    &src_path,
                    &partial_path,
                    &final_path,
                    file_size,
                    content_type,
                )
                .await?;
                return Ok(());
            }
        }

        // Check foreground playback again immediately before opening a reader.
        if engine_fs.has_active_playback(&info_hash).await {
            self.yield_workers_for_torrent(&info_hash).await;
            return Ok(());
        }

        let existing_len = std::fs::metadata(&partial_path).map_or(0, |m| m.len().min(file_size));
        let mut downloaded = existing_len;
        let Some(mut reader) = (tokio::select! {
            () = cancel.cancelled() => return Ok(()),
            reader = engine.get_file_with_intent(file_idx, existing_len, 0, PlaybackIntent::Background) => reader,
        }) else {
            return Err("failed to open torrent file reader".to_owned());
        };
        if existing_len > 0
            && let Err(err) = reader.seek(std::io::SeekFrom::Start(existing_len)).await
        {
            return Err(format!("failed seeking torrent reader: {err}"));
        }

        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true);
        if existing_len > 0 {
            opts.append(true);
        } else {
            opts.truncate(true);
        }
        let mut out = opts
            .open(&partial_path)
            .await
            .map_err(|err| format!("failed opening partial file: {err}"))?;

        let mut buf = vec![0u8; COPY_CHUNK_BYTES];
        let mut last_emit = Instant::now();
        let mut last_checkpoint = Instant::now();
        let mut last_bytes = downloaded;
        let mut speed_window_start = Instant::now();

        loop {
            tokio::select! {
                () = cancel.cancelled() => {
                    let _ = out.flush().await;
                    let _ = out.sync_all().await;
                    self.update_progress_checkpoint(id, generation, downloaded, file_size, 0, true).await;
                    return Ok(());
                }
                read_res = reader.read(&mut buf) => {
                    match read_res {
                        Ok(0) => break,
                        Ok(n) => {
                            out.write_all(&buf[..n])
                                .await
                                .map_err(|err| format!("failed writing torrent data: {err}"))?;
                            downloaded = downloaded.saturating_add(u64::try_from(n).unwrap_or(0));
                            let now = Instant::now();
                            if now.duration_since(last_emit) >= PROGRESS_EMIT_INTERVAL {
                                let elapsed = now.duration_since(speed_window_start).as_secs_f64();
                                #[expect(
                                    clippy::as_conversions,
                                    clippy::cast_possible_truncation,
                                    clippy::cast_precision_loss,
                                    clippy::cast_sign_loss,
                                    reason = "speed estimate clamped non-negative bytes/sec"
                                )]
                                let speed = if elapsed > 0.05 {
                                    (downloaded.saturating_sub(last_bytes) as f64 / elapsed).max(0.0) as u64
                                } else {
                                    0
                                };
                                last_emit = now;
                                if elapsed >= 1.0 {
                                    last_bytes = downloaded;
                                    speed_window_start = now;
                                }
                                let persist = now.duration_since(last_checkpoint) >= CHECKPOINT_INTERVAL;
                                if persist {
                                    last_checkpoint = now;
                                }
                                self.update_progress_checkpoint(id, generation, downloaded, file_size, speed, persist).await;
                            }
                        }
                        Err(err) => {
                            let _ = out.flush().await;
                            if cancel.is_cancelled() {
                                return Ok(());
                            }
                            return Err(format!("torrent read failed: {err}"));
                        }
                    }
                }
            }
        }

        out.flush()
            .await
            .map_err(|err| format!("failed flushing torrent download: {err}"))?;
        out.sync_all()
            .await
            .map_err(|err| format!("failed syncing torrent download: {err}"))?;
        drop(out);

        if file_size > 0 && downloaded != file_size {
            return Err(format!(
                "torrent download incomplete ({downloaded} of {file_size} bytes)"
            ));
        }

        self.finalize_completed_file(
            id,
            generation,
            &partial_path,
            &final_path,
            downloaded,
            content_type,
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "cache copy helper keeps guard lifetime across async copy and atomic publish"
    )]
    async fn copy_complete_cache_file(
        &self,
        id: &str,
        generation: u64,
        cancel: &CancellationToken,
        src_path: &Path,
        partial_path: &Path,
        final_path: &Path,
        file_size: u64,
        content_type: Option<String>,
    ) -> Result<(), String> {
        let mut src = tokio::fs::File::open(src_path)
            .await
            .map_err(|err| format!("failed opening cached file: {err}"))?;
        let mut dst = tokio::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(partial_path)
            .await
            .map_err(|err| format!("failed creating destination file: {err}"))?;
        let mut buf = vec![0u8; COPY_CHUNK_BYTES];
        let mut copied = 0u64;
        let mut last_emit = Instant::now();
        loop {
            if cancel.is_cancelled() {
                let _ = tokio::fs::remove_file(partial_path).await;
                return Ok(());
            }
            let n = src
                .read(&mut buf)
                .await
                .map_err(|err| format!("failed reading cached file: {err}"))?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])
                .await
                .map_err(|err| format!("failed writing copied file: {err}"))?;
            copied = copied.saturating_add(u64::try_from(n).unwrap_or(0));
            if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
                last_emit = Instant::now();
                self.update_progress_checkpoint(id, generation, copied, file_size, 0, false)
                    .await;
            }
        }
        dst.flush()
            .await
            .map_err(|err| format!("failed flushing copied file: {err}"))?;
        dst.sync_all()
            .await
            .map_err(|err| format!("failed syncing copied file: {err}"))?;
        drop(dst);
        if copied != file_size {
            let _ = tokio::fs::remove_file(partial_path).await;
            return Err("cached file size changed during copy".to_owned());
        }
        self.finalize_completed_file(
            id,
            generation,
            partial_path,
            final_path,
            copied,
            content_type,
        )
        .await
    }

    async fn finalize_completed_file(
        &self,
        id: &str,
        generation: u64,
        partial_path: &Path,
        final_path: &Path,
        size: u64,
        content_type: Option<String>,
    ) -> Result<(), String> {
        let updated = {
            let mut inner = self.inner.lock().await;
            if inner
                .workers
                .get(id)
                .is_none_or(|w| w.generation != generation)
            {
                return Ok(());
            }
            if inner
                .index
                .items
                .get(id)
                .is_none_or(|item| item.pending_removal)
            {
                return Ok(());
            }
            tokio::fs::rename(partial_path, final_path)
                .await
                .map_err(|err| format!("failed publishing completed file: {err}"))?;
            #[cfg(unix)]
            if let Some(parent) = final_path.parent()
                && let Ok(dir) = tokio::fs::File::open(parent).await
            {
                let _ = dir.sync_all().await;
            }
            let Some(item) = inner.index.items.get_mut(id) else {
                return Ok(());
            };
            item.status = DownloadWireStatus::Finished;
            item.queue_reason = QueueReason::None;
            item.total = size;
            item.downloaded = size;
            item.progress = 100.0;
            item.speed = 0;
            item.error = None;
            item.media_published = true;
            if content_type.is_some() {
                item.content_type = content_type;
            }
            inner.reserved_bytes.remove(id);
            let _ = storage::save_index(&self.paths, &inner.index).await;
            true
        };
        if updated {
            self.emit(DownloadManagerEvent::StateChanged {
                id: id.to_owned(),
                status: Some(DownloadWireStatus::Finished),
                queue_reason: QueueReason::None,
                removed: false,
            });
            // Probe exact saved file tracks outside the completion transaction so
            // pause/shutdown cannot leave a published `.bin` stuck in Running.
            if let Ok(probed) = enginefs::engine::probe_file_tracks(final_path).await {
                let updated_tracks = {
                    let mut inner = self.inner.lock().await;
                    if let Some(item) = inner.index.items.get_mut(id)
                        && !item.pending_removal
                        && item.status == DownloadWireStatus::Finished
                    {
                        item.probed_tracks = Some(probed);
                        let _ = storage::save_index(&self.paths, &inner.index).await;
                        true
                    } else {
                        false
                    }
                };
                if updated_tracks {
                    self.emit(DownloadManagerEvent::StateChanged {
                        id: id.to_owned(),
                        status: None,
                        queue_reason: QueueReason::None,
                        removed: false,
                    });
                }
            }
        }
        Ok(())
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "persist controls whether this progress checkpoint flushes index.json"
    )]
    async fn update_progress_checkpoint(
        &self,
        id: &str,
        generation: u64,
        downloaded: u64,
        total: u64,
        speed: u64,
        persist: bool,
    ) {
        let event = {
            let mut inner = self.inner.lock().await;
            if inner
                .workers
                .get(id)
                .is_none_or(|w| w.generation != generation)
            {
                return;
            }
            let Some(item) = inner.index.items.get_mut(id) else {
                return;
            };
            if item.status != DownloadWireStatus::Running || item.pending_removal {
                return;
            }
            item.downloaded = downloaded;
            if total > 0 {
                item.total = total;
            }
            item.progress = types::compute_progress(downloaded, item.total);
            item.speed = speed;
            let event = DownloadManagerEvent::Progress {
                id: id.to_owned(),
                owner_profile_id: item.owner_profile_id.clone(),
                progress: item.progress,
                downloaded: item.downloaded,
                total: item.total,
                speed,
                queue_reason: item.queue_reason,
            };
            if persist {
                let _ = storage::save_index(&self.paths, &inner.index).await;
            }
            event
        };
        self.emit(event);
    }

    async fn mark_error(&self, id: &str, generation: u64, error: String) {
        let changed = {
            let mut inner = self.inner.lock().await;
            if inner
                .workers
                .get(id)
                .is_none_or(|w| w.generation != generation)
            {
                return;
            }
            let Some(item) = inner.index.items.get_mut(id) else {
                return;
            };
            if item.pending_removal {
                return;
            }
            item.status = DownloadWireStatus::Error;
            item.queue_reason = QueueReason::None;
            item.speed = 0;
            item.error = Some(error);
            inner.reserved_bytes.remove(id);
            let _ = storage::save_index(&self.paths, &inner.index).await;
            true
        };
        if changed {
            self.emit(DownloadManagerEvent::StateChanged {
                id: id.to_owned(),
                status: Some(DownloadWireStatus::Error),
                queue_reason: QueueReason::None,
                removed: false,
            });
        }
    }

    fn spawn_assets(self: &Arc<Self>, id: &str, keys: Vec<String>) {
        for key in keys {
            let manager = Arc::clone(self);
            let id = id.to_owned();
            tokio::spawn(async move {
                manager.fetch_and_persist_asset(id, key).await;
            });
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "single-flight asset fetch, validation, shared refcount persistence, and status transition"
    )]
    async fn fetch_and_persist_asset(&self, id: String, key: String) {
        let (url, owner_profile_id) = {
            let inner = self.inner.lock().await;
            let Some(item) = inner.index.items.get(&id) else {
                return;
            };
            if item.pending_removal {
                return;
            }
            let Some(asset) = item
                .assets
                .iter()
                .find(|a| a.key == key && a.status == DownloadAssetWireStatus::Pending)
            else {
                return;
            };
            let Some(url) = asset.url.clone() else {
                return;
            };
            (url, item.owner_profile_id.clone())
        };

        let is_shared_kind = matches!(key.as_str(), "poster" | "background" | "logo");
        let flight_key = if is_shared_kind {
            format!(
                "{}:{url}",
                owner_profile_id.as_deref().unwrap_or("ownerless")
            )
        } else {
            format!("{id}:{key}")
        };
        let lock = self
            .asset_inflight
            .entry(flight_key.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone();
        let flight = lock.lock().await;

        let cache_lookup = self.image_cache.read().await.clone();
        let fetched = if self.allow_loopback_http_for_tests
            && Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .is_some_and(|h| matches!(h.as_str(), "127.0.0.1" | "localhost" | "::1"))
        {
            match self
                .http_client
                .get(&url)
                .timeout(fetch::ASSET_TIMEOUT)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    let ct = resp
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .map(ToOwned::to_owned);
                    match resp.bytes().await {
                        Ok(bytes) if !bytes.is_empty() && bytes.len() <= types::MAX_ASSET_BYTES => {
                            Ok((
                                bytes.to_vec(),
                                types::guess_asset_content_type(ct.as_deref(), &key, Some(&url)),
                            ))
                        }
                        _ => Err("invalid test asset response".to_owned()),
                    }
                }
                Ok(resp) => Err(format!("asset returned HTTP {}", resp.status().as_u16())),
                Err(err) => Err(format!("asset fetch failed: {}", err.without_url())),
            }
        } else {
            fetch::fetch_asset_bytes(
                &self.http_client,
                &url,
                &key,
                cache_lookup.as_deref(),
                self.dns_lookup,
            )
            .await
        };

        let mut inner = self.inner.lock().await;
        let Some(item) = inner.index.items.get(&id) else {
            return;
        };
        if item.pending_removal {
            return;
        }
        let mut stale_shared_to_delete = Vec::new();
        match fetched {
            Ok((bytes, content_type)) => {
                if is_shared_kind {
                    match storage::store_shared_asset(
                        &self.paths,
                        &mut inner.index,
                        owner_profile_id.as_deref(),
                        &content_type,
                        &bytes,
                    )
                    .await
                    {
                        Ok((shared_key, size)) => {
                            let prev = if let Some(item) = inner.index.items.get_mut(&id)
                                && let Some(asset) = item.assets.iter_mut().find(|a| a.key == key)
                            {
                                let prev = asset.shared_hash.replace(shared_key);
                                asset.status = DownloadAssetWireStatus::Finished;
                                asset.size = Some(size);
                                asset.content_type = Some(content_type);
                                asset.error = None;
                                prev
                            } else {
                                None
                            };
                            if let Some(prev) = prev
                                && let Some(path) = storage::release_shared_asset(
                                    &self.paths,
                                    &mut inner.index,
                                    &prev,
                                )
                            {
                                stale_shared_to_delete.push(path);
                            }
                        }
                        Err(err) => {
                            if let Some(item) = inner.index.items.get_mut(&id)
                                && let Some(asset) = item.assets.iter_mut().find(|a| a.key == key)
                            {
                                asset.status = DownloadAssetWireStatus::Error;
                                asset.error = Some(err.to_string());
                            }
                        }
                    }
                } else if let Some(target) = self.paths.item_asset_path(&id, &key) {
                    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                    match storage::write_bytes_atomic(&target, &bytes).await {
                        Ok(()) => {
                            if let Some(item) = inner.index.items.get_mut(&id)
                                && let Some(asset) = item.assets.iter_mut().find(|a| a.key == key)
                            {
                                asset.status = DownloadAssetWireStatus::Finished;
                                asset.size = Some(size);
                                asset.content_type = Some(content_type);
                                asset.error = None;
                            }
                        }
                        Err(err) => {
                            if let Some(item) = inner.index.items.get_mut(&id)
                                && let Some(asset) = item.assets.iter_mut().find(|a| a.key == key)
                            {
                                asset.status = DownloadAssetWireStatus::Error;
                                asset.error = Some(err.to_string());
                            }
                        }
                    }
                }
            }
            Err(error) => {
                if let Some(item) = inner.index.items.get_mut(&id)
                    && let Some(asset) = item.assets.iter_mut().find(|a| a.key == key)
                {
                    asset.status = DownloadAssetWireStatus::Error;
                    asset.error = Some(error);
                }
            }
        }
        let _ = storage::save_index(&self.paths, &inner.index).await;
        drop(inner);
        drop(flight);
        self.asset_inflight.remove(&flight_key);
        for path in stale_shared_to_delete {
            let _ = tokio::fs::remove_file(path).await;
        }
        self.emit(DownloadManagerEvent::StateChanged {
            id,
            status: None,
            queue_reason: QueueReason::None,
            removed: false,
        });
    }

    fn emit(&self, event: DownloadManagerEvent) {
        let _ = self.event_tx.send(event);
    }
}

fn recover_published_media_if_valid(paths: &DownloadPaths, item: &mut StoredDownload) -> bool {
    let has_partial = paths
        .partial_path(&item.id)
        .is_some_and(|partial| std::fs::metadata(partial).is_ok_and(|m| m.is_file()));
    if has_partial {
        return false;
    }
    let Some(final_len) = paths.media_path(&item.id).and_then(|final_path| {
        let meta = std::fs::metadata(final_path).ok()?;
        let valid =
            meta.is_file() && meta.len() > 0 && (item.total == 0 || meta.len() == item.total);
        valid.then_some(meta.len())
    }) else {
        return false;
    };
    item.status = DownloadWireStatus::Finished;
    item.queue_reason = QueueReason::None;
    item.total = final_len;
    item.downloaded = final_len;
    item.progress = 100.0;
    item.error = None;
    item.media_published = true;
    true
}

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "records whether index.json parsed cleanly before startup orphan sweep"
)]
fn reconcile_on_startup(
    paths: &DownloadPaths,
    index: &mut types::DownloadsIndexFile,
    index_loaded_cleanly: bool,
) {
    let drive_ok = storage::is_dir_writable(&paths.root);
    let current_vol = storage::volume_identity(&paths.root);

    for item in index.items.values_mut() {
        item.speed = 0;
        if item.pending_removal {
            continue;
        }
        let vol_ok =
            item.volume_id.is_none() || current_vol.is_none() || item.volume_id == current_vol;
        if item.status == DownloadWireStatus::Finished {
            if vol_ok {
                let readable = paths
                    .media_path(&item.id)
                    .is_some_and(|path| is_readable_regular_file(&path));
                item.media_published = readable;
                item.queue_reason = if readable {
                    QueueReason::None
                } else {
                    QueueReason::FileMissing
                };
            } else {
                item.media_published = false;
                item.queue_reason = QueueReason::DriveUnavailable;
            }
            continue;
        }
        if !drive_ok || !vol_ok {
            item.queue_reason = QueueReason::DriveUnavailable;
            if item.status == DownloadWireStatus::Running {
                item.status = DownloadWireStatus::Paused;
            }
            continue;
        }

        match item.status {
            DownloadWireStatus::Finished => {}
            DownloadWireStatus::Paused | DownloadWireStatus::Running => {
                if recover_published_media_if_valid(paths, item) {
                    continue;
                }
                if item.status == DownloadWireStatus::Paused {
                    if let Some(partial) = paths.partial_path(&item.id)
                        && let Ok(meta) = std::fs::metadata(&partial)
                    {
                        item.downloaded = meta.len();
                        item.progress = types::compute_progress(item.downloaded, item.total);
                    }
                    if item.queue_reason == QueueReason::PausedForShutdown {
                        item.status = DownloadWireStatus::Running;
                        item.queue_reason = QueueReason::WaitingForSlot;
                    }
                } else {
                    if let Some(partial) = paths.partial_path(&item.id)
                        && let Ok(meta) = std::fs::metadata(&partial)
                    {
                        if item.total > 0 {
                            item.downloaded = meta.len().min(item.total);
                            item.progress = types::compute_progress(item.downloaded, item.total);
                        } else {
                            // Unknown totals restart cleanly (matching server.js 4.25.2).
                            let _ = std::fs::remove_file(&partial);
                            item.downloaded = 0;
                            item.progress = 0.0;
                        }
                    } else {
                        item.downloaded = 0;
                        item.progress = 0.0;
                    }
                    item.queue_reason = QueueReason::WaitingForSlot;
                }
            }
            DownloadWireStatus::Error => {
                item.queue_reason = QueueReason::None;
            }
        }
    }

    // Remove items whose deferred removal was already persisted before exit.
    let pending_remove_ids: Vec<String> = index
        .items
        .values()
        .filter(|i| i.pending_removal)
        .map(|i| i.id.clone())
        .collect();
    for id in pending_remove_ids {
        index.items.remove(&id);
        if let Some(p) = paths.media_path(&id) {
            let _ = std::fs::remove_file(p);
        }
        if let Some(p) = paths.partial_path(&id) {
            let _ = std::fs::remove_file(p);
        }
        if let Some(d) = paths.item_assets_dir(&id) {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    let orphan_shared = storage::reconcile_shared_asset_refs(paths, index);
    for path in orphan_shared {
        let _ = std::fs::remove_file(path);
    }
    if drive_ok && index_loaded_cleanly {
        storage::sweep_orphans(paths, index);
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn extract_owner_profile_id(package: Option<&Value>) -> Option<String> {
    package?
        .get("owner")?
        .get("profileId")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn extract_episode_order(package: Option<&Value>) -> Option<(u32, u32)> {
    let video = package?.get("video")?;
    let season = video.get("season").and_then(Value::as_u64)?;
    let episode = video.get("episode").and_then(Value::as_u64)?;
    Some((u32::try_from(season).ok()?, u32::try_from(episode).ok()?))
}

fn extract_total_hint(package: Option<&Value>) -> u64 {
    package
        .and_then(|p| p.get("stream"))
        .and_then(|s| s.get("behaviorHints"))
        .and_then(|b| b.get("videoSize"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

fn extract_display_names(url: &str, package: Option<&Value>) -> (Option<String>, Option<String>) {
    let file_name = package
        .and_then(|p| p.get("stream"))
        .and_then(|s| s.get("behaviorHints"))
        .and_then(|b| b.get("filename"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            Url::parse(url).ok().and_then(|u| {
                u.path_segments()
                    .and_then(std::iter::Iterator::last)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        urlencoding::decode(s)
                            .map_or_else(|_| s.to_owned(), std::borrow::Cow::into_owned)
                    })
            })
        });
    let name = package
        .and_then(|p| p.get("meta"))
        .and_then(|m| m.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    (file_name, name)
}

#[expect(
    clippy::too_many_lines,
    clippy::fn_params_excessive_bools,
    reason = "resolves torrent trackers/filters, /proxy/ unwrapped HTTPS URLs, and direct HTTP sources in one place"
)]
fn resolve_source(
    url_str: &str,
    package: Option<&Value>,
    allow_loopback_http_for_tests: bool,
) -> Result<ResolvedSource, String> {
    // 1. Prefer structured torrent info from `package.stream` because Core strips
    // query parameters (trackers and `f=` file filters) from download URLs!
    if let Some(stream) = package.and_then(|p| p.get("stream")) {
        if let Some(info_hash) = stream
            .get("infoHash")
            .and_then(Value::as_str)
            .filter(|h| compat::is_info_hash(h))
        {
            let requested_idx = stream
                .get("fileIdx")
                .and_then(Value::as_u64)
                .map_or_else(|| "-1".to_owned(), |i| i.to_string());
            let filters = stream
                .get("behaviorHints")
                .and_then(|b| b.get("filename"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| vec![s.to_owned()])
                .unwrap_or_default();
            let mut trackers = stream
                .get("sources")
                .and_then(Value::as_array)
                .map(|arr| {
                    compat::normalize_tracker_sources(
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect(),
                    )
                })
                .unwrap_or_default();
            if let Ok(parsed) = Url::parse(url_str) {
                trackers.extend(compat::normalize_tracker_sources(compat::query_values(
                    parsed.query(),
                    "tr",
                )));
            }
            return Ok(ResolvedSource::Torrent {
                info_hash: info_hash.to_ascii_lowercase(),
                requested_idx,
                resolved_file_idx: None,
                filters,
                trackers,
            });
        }

        // 2. Recover original HTTPS URL and proxy headers when Core wrapped the stream in `/proxy/`.
        if let Some(orig_url_str) = stream.get("url").and_then(Value::as_str)
            && let Ok(orig_url) = Url::parse(orig_url_str)
            && matches!(orig_url.scheme(), "http" | "https")
        {
            let is_loopback_proxy =
                Url::parse(url_str).is_ok_and(|u| u.path().starts_with("/proxy"));
            if is_loopback_proxy || url_str == orig_url_str {
                if !allow_loopback_http_for_tests && crate::net::is_non_public_host(&orig_url) {
                    return Err("Download source must point to a public host".to_owned());
                }
                let headers = if orig_url.scheme() == "https" {
                    extract_proxy_request_headers(stream)
                } else {
                    Vec::new()
                };
                return Ok(ResolvedSource::Http {
                    url: orig_url.to_string(),
                    headers,
                    etag: None,
                    last_modified: None,
                });
            }
        }
    }

    // 3. Direct URL inspection (torrent loopback path or direct public HTTP(S)).
    let parsed = Url::parse(url_str).map_err(|_| "Invalid download URL".to_owned())?;
    if let Ok((info_hash, requested_idx)) = compat::parse_media_url(url_str)
        && compat::is_info_hash(&info_hash)
    {
        let trackers =
            compat::normalize_tracker_sources(compat::query_values(parsed.query(), "tr"));
        let filters = compat::query_values(parsed.query(), "f")
            .into_iter()
            .filter(|f| !f.is_empty())
            .collect();
        return Ok(ResolvedSource::Torrent {
            info_hash: info_hash.to_ascii_lowercase(),
            requested_idx,
            resolved_file_idx: None,
            filters,
            trackers,
        });
    }

    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!(
            "Unsupported download URL scheme: {}",
            parsed.scheme()
        ));
    }
    if !allow_loopback_http_for_tests && crate::net::is_non_public_host(&parsed) {
        return Err("Download URL must point to a public host".to_owned());
    }

    Ok(ResolvedSource::Http {
        url: parsed.to_string(),
        headers: Vec::new(),
        etag: None,
        last_modified: None,
    })
}

fn extract_proxy_request_headers(stream: &Value) -> Vec<(String, String)> {
    let Some(obj) = stream
        .get("behaviorHints")
        .and_then(|b| b.get("proxyHeaders"))
        .and_then(|p| p.get("request"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    obj.iter()
        .filter_map(|(k, v)| {
            let val = v.as_str()?.trim();
            let key = k.trim();
            if key.is_empty() || key.contains(['\r', '\n', ':']) || val.contains(['\r', '\n']) {
                return None;
            }
            Some((key.to_owned(), val.to_owned()))
        })
        .collect()
}
