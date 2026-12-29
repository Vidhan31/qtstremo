//! `EngineFS`: torrent-backed virtual filesystem, piece cache, and HLS transcoder.

use crate::engine::Engine;

/// Lowercases an info hash for map lookups, borrowing the input when
/// it is already lowercase ASCII (the common case) instead of
/// allocating a fresh `String` per lookup.
pub(crate) fn lowercased_info_hash(info_hash: &str) -> std::borrow::Cow<'_, str> {
    if info_hash.is_ascii() && info_hash.bytes().all(|byte| !byte.is_ascii_uppercase()) {
        std::borrow::Cow::Borrowed(info_hash)
    } else {
        std::borrow::Cow::Owned(info_hash.to_lowercase())
    }
}
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tracing::debug;

/// Torrent backend traits, configuration, and statistics models.
pub mod backend;
/// Per-torrent streaming state and media inspection coordinator.
pub mod engine;
pub mod error;
/// Async readable/seekable torrent file stream handles.
pub mod files;
/// HLS media probing, playlist generation, and `ffmpeg` transcoding.
pub mod hls;
/// Hardware acceleration profile selection for HLS transcoding.
pub mod hwaccel;
pub mod metadata_cache;
pub mod metadata_pins;
pub mod piece_cache;
pub mod piece_waiter;
pub mod subtitle_signature;
pub mod subtitles;
/// HTTP and UDP tracker latency prober.
pub mod tracker_prober;
/// Persistent tracker list manager and refresh scheduler.
pub mod trackers;

// Re-export TrackerStorage and errors for use by server crate
pub use error::{EngineError, Result as EngineResult};
pub use trackers::{TrackerRefreshOutcome, TrackerStorage};

#[cfg(feature = "libtorrent")]
use crate::backend::libtorrent::LibtorrentBackend;

use crate::backend::{
    BackendMemoryDiagnostics, HotFilePriorityPlan, TorrentBackend, TorrentFilePriorityPlan,
    TorrentHandle, TorrentSource,
};

const INACTIVE_TORRENT_REMOVE_TIMEOUT: Duration = Duration::from_secs(300); // 5 minutes
const INACTIVE_TORRENT_PAUSE_GRACE: Duration = Duration::from_secs(15);
const HLS_PLAYBACK_LEASE_TTL: Duration = Duration::from_secs(300);
const LIBTORRENT_HLS_PLAYBACK_LEASE_TTL: Duration = Duration::from_secs(15);

static START_TIME: OnceLock<Instant> = OnceLock::new();

type EngineRegistry<H> = Arc<RwLock<HashMap<String, Arc<Engine<H>>>>>;

/// Returns monotonic seconds elapsed since process startup.
pub fn now_secs() -> u64 {
    START_TIME.get_or_init(Instant::now).elapsed().as_secs()
}

fn hls_playback_lease_ttl_secs() -> u64 {
    HLS_PLAYBACK_LEASE_TTL.as_secs()
}

fn playback_lease_is_active(lease: &PlaybackLease, now: u64) -> bool {
    lease.expires_at_secs > now
}

/// Fallback trackers seeded before the first `ngosang` refresh completes;
/// mirrors the default list bundled with upstream `stremio-server` 4.23.0.
pub(crate) const DEFAULT_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://open.tracker.cl:1337/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.qu.ax:6969/announce",
    "udp://tracker-udp.gbitt.info:80/announce",
    "udp://tracker.corpscorp.online:80/announce",
    "udp://tracker.bittor.pw:1337/announce",
    "udp://tracker.dler.org:6969/announce",
    "http://tracker2.dler.org:80/announce",
    "http://tracker.dler.com:6969/announce",
    "udp://tracker.ducks.party:1984/announce",
    "udp://tracker.tryhackx.org:6969/announce",
    "udp://explodie.org:6969/announce",
    "udp://tracker.nyaa.vc:6969/announce",
    "udp://tracker.gmi.gd:6969/announce",
    "udp://tracker.t-rb.org:6969/announce",
    "udp://tracker.ixuexi.click:6969/announce",
];

/// Activity transition emitted when foreground playback starts or ends on a torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackActivityEvent {
    /// A foreground playback reader started for this torrent info hash.
    Started {
        /// Lowercase hex info hash.
        info_hash: String,
    },
    /// The last foreground playback reader ended for this torrent info hash.
    Idle {
        /// Lowercase hex info hash.
        info_hash: String,
    },
}

/// Refcounted guard protecting a cached torrent file from eviction or idle engine
/// removal while an independent copy into permanent storage is running.
pub struct ActiveCopyGuard {
    info_hash: String,
    path: std::path::PathBuf,
    protected_paths: Arc<parking_lot::RwLock<HashMap<std::path::PathBuf, usize>>>,
    protected_hashes: Arc<parking_lot::RwLock<HashMap<String, usize>>>,
}

impl std::fmt::Debug for ActiveCopyGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveCopyGuard")
            .field("info_hash", &self.info_hash)
            .finish_non_exhaustive()
    }
}

impl Drop for ActiveCopyGuard {
    fn drop(&mut self) {
        {
            let mut paths = self.protected_paths.write();
            if let Some(count) = paths.get_mut(&self.path) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    paths.remove(&self.path);
                }
            }
        }
        {
            let mut hashes = self.protected_hashes.write();
            if let Some(count) = hashes.get_mut(&self.info_hash) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    hashes.remove(&self.info_hash);
                }
            }
        }
    }
}

/// Top-level `EngineFS` coordinator managing active torrent engines and stream leases.
pub struct BackendEngineFS<B: TorrentBackend> {
    /// Underlying torrent backend.
    pub backend: Arc<B>,
    engines: EngineRegistry<B::Handle>,
    cache_eviction: RwLock<()>,
    tracker_manager: Arc<crate::trackers::TrackerManager>,
    /// Directory used for piece disk caching.
    pub cache_dir: std::path::PathBuf,
    /// Directory used for torrent downloads.
    pub download_dir: std::path::PathBuf,
    /// Shared active-stream and playback-lease state.
    pub stream_state: Arc<RwLock<StreamState>>,
    priority_generation: Arc<AtomicU64>,
    /// When false, torrents are paused once their download completes.
    seeding_enabled: Arc<AtomicBool>,
    protected_copy_paths: Arc<parking_lot::RwLock<HashMap<std::path::PathBuf, usize>>>,
    protected_copy_hashes: Arc<parking_lot::RwLock<HashMap<String, usize>>>,
    playback_activity_tx: tokio::sync::broadcast::Sender<PlaybackActivityEvent>,
}

impl<B: TorrentBackend> std::fmt::Debug for BackendEngineFS<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendEngineFS")
            .field("cache_dir", &self.cache_dir)
            .field("download_dir", &self.download_dir)
            .finish_non_exhaustive()
    }
}

/// Shared state tracking active streams, HLS leases, and multi-file selections.
#[derive(Debug, Clone, Default)]
pub struct StreamState {
    /// Track active streams per `info_hash` for legacy compatibility
    pub active_streams: HashMap<String, usize>,
    /// Track active requests per specific streamed file so cleanup does not race probe retries.
    pub active_file_streams: HashMap<(String, usize), usize>,
    /// Tracks the most recently active streamed file for legacy diagnostics.
    pub active_file: Option<(String, usize)>,
    /// HLS playback is made of short segment reads. A lease keeps the file wanted
    /// while the player is buffered and no response body is currently open.
    pub active_playback_leases: HashMap<(String, usize), PlaybackLease>,
    /// For multi-file torrents, only the latest requested file is allowed to be
    /// wanted at a time. Single-file torrents bypass this selector.
    pub active_multifile_files: HashMap<String, MultiFileActiveSelection>,
}

/// Time-bounded keep-alive lease for HLS segment playback.
#[derive(Debug, Clone)]
pub struct PlaybackLease {
    /// Monotonic timestamp (seconds) of the most recent segment activity.
    pub last_seen_secs: u64,
    /// Monotonic timestamp (seconds) when this lease expires.
    pub expires_at_secs: u64,
}

/// Currently active file selection inside a multi-file torrent.
#[derive(Debug, Clone)]
pub struct MultiFileActiveSelection {
    /// Selected file index.
    pub file_idx: usize,
    /// Monotonic selection generation.
    pub generation: u64,
    /// Diagnostic label for what triggered the selection.
    pub source: &'static str,
    /// Monotonic timestamp (seconds) when the selection was last seen.
    pub last_seen_secs: u64,
}

/// Desired lifecycle mode for an active file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackMode {
    /// Prioritize real-time streaming playback.
    Streaming,
    /// Keep downloading in the background.
    KeepDownloading,
}

/// Diagnostic snapshot of active streams for a single `(info_hash, file_idx)`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActiveFileStreamSnapshot {
    /// Torrent info hash.
    pub info_hash: String,
    /// File index within the torrent.
    pub file_idx: usize,
    /// Number of open stream handles.
    pub count: usize,
}

/// Diagnostic snapshot identifying the most recently active file.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActiveFileSnapshot {
    /// Torrent info hash.
    pub info_hash: String,
    /// File index within the torrent.
    pub file_idx: usize,
}

/// Diagnostic snapshot of an active HLS playback lease.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActivePlaybackLeaseSnapshot {
    /// Torrent info hash.
    pub info_hash: String,
    /// File index within the torrent.
    pub file_idx: usize,
    /// Monotonic timestamp (seconds) of last activity.
    pub last_seen_secs: u64,
    /// Remaining seconds until expiration.
    pub expires_in_secs: u64,
}

/// Diagnostic snapshot of a multi-file torrent's active file selection.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MultiFileActiveSelectionSnapshot {
    /// Torrent info hash.
    pub info_hash: String,
    /// Selected file index.
    pub file_idx: usize,
    /// Monotonic selection generation.
    pub generation: u64,
    /// Diagnostic source label.
    pub source: String,
    /// Monotonic timestamp (seconds) of last activity.
    pub last_seen_secs: u64,
}

/// Aggregated stream, lease, and idle-torrent activity diagnostics.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StreamActivitySnapshot {
    /// Process uptime in seconds.
    pub uptime_secs: u64,
    /// Number of loaded torrent engines.
    pub engine_count: usize,
    /// Total active open stream handles across all engines.
    pub engine_active_streams: usize,
    /// Latest file priority generation counter.
    pub active_file_priority_generation: u64,
    /// Legacy per-torrent active stream counts.
    pub active_streams: HashMap<String, usize>,
    /// Per-file active stream counts.
    pub active_file_streams: Vec<ActiveFileStreamSnapshot>,
    /// Most recently active file, if any.
    pub active_file: Option<ActiveFileSnapshot>,
    /// Active HLS playback leases.
    pub active_playback_leases: Vec<ActivePlaybackLeaseSnapshot>,
    /// Active multi-file selections.
    pub active_multifile_selections: Vec<MultiFileActiveSelectionSnapshot>,
    /// Info hashes of torrents currently paused due to idle policy.
    pub idle_paused_torrents: Vec<String>,
}

/// Combined stream and backend memory diagnostics snapshot.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EngineDiagnosticsSnapshot {
    /// Process uptime in seconds.
    pub uptime_secs: u64,
    /// Stream activity summary.
    pub streams: StreamActivitySnapshot,
    /// Backend memory and cache usage summary.
    pub memory: BackendMemoryDiagnostics,
}

/// Default [`BackendEngineFS`] specialization backed by `libtorrent`.
#[cfg(feature = "libtorrent")]
pub type EngineFS = BackendEngineFS<LibtorrentBackend>;

impl<B: TorrentBackend + 'static> BackendEngineFS<B> {
    /// Creates a new [`BackendEngineFS`] wrapping `backend` and restored handles.
    pub fn new_with_backend(
        backend: B,
        restored_handles: HashMap<String, B::Handle>,
        cache_dir: std::path::PathBuf,
        download_dir: std::path::PathBuf,
    ) -> Self {
        Self::new_with_backend_and_storage(backend, restored_handles, cache_dir, download_dir, None)
    }

    /// Creates a new [`BackendEngineFS`] with optional persistent tracker storage.
    #[expect(
        clippy::too_many_lines,
        reason = "Spawns background tracker refresh and idle-torrent cleanup loops on startup"
    )]
    pub fn new_with_backend_and_storage(
        backend: B,
        restored_handles: HashMap<String, B::Handle>,
        cache_dir: std::path::PathBuf,
        download_dir: std::path::PathBuf,
        tracker_storage: Option<Arc<dyn crate::trackers::TrackerStorage>>,
    ) -> Self {
        let mut engines_map = HashMap::new();
        for (hash, handle) in restored_handles {
            engines_map.insert(
                hash.clone(),
                Arc::new(Engine::new_with_handle(handle, &hash)),
            );
        }

        let engines = Arc::new(RwLock::new(engines_map));

        // Create tracker manager with or without storage
        let tracker_manager = match tracker_storage {
            Some(storage) => Arc::new(crate::trackers::TrackerManager::new_with_storage(storage)),
            None => Arc::new(crate::trackers::TrackerManager::new()),
        };

        let (playback_activity_tx, _) = tokio::sync::broadcast::channel(64);
        let protected_copy_paths = Arc::new(parking_lot::RwLock::new(HashMap::new()));
        let protected_copy_hashes = Arc::new(parking_lot::RwLock::new(HashMap::new()));

        let efs = Self {
            backend: Arc::new(backend),
            engines: Arc::clone(&engines),
            cache_eviction: RwLock::new(()),
            tracker_manager,
            cache_dir,
            download_dir,
            stream_state: Arc::new(RwLock::new(StreamState::default())),
            priority_generation: Arc::new(AtomicU64::new(0)),
            seeding_enabled: Arc::new(AtomicBool::new(true)),
            protected_copy_paths: Arc::clone(&protected_copy_paths),
            protected_copy_hashes: Arc::clone(&protected_copy_hashes),
            playback_activity_tx,
        };

        let engines_clone = engines;
        let backend_clone = Arc::clone(&efs.backend);
        let stream_state_clone = Arc::clone(&efs.stream_state);
        let seeding_flag = Arc::clone(&efs.seeding_enabled);
        let protected_hashes_clone = protected_copy_hashes;
        tokio::spawn(async move {
            loop {
                // Run fairly frequently so seeding stops promptly after the
                // user disables it; torrent removal is still gated by the much
                // longer inactivity timeout below, so this only changes how
                // quickly the seeding-disabled pause reacts.
                tokio::time::sleep(Duration::from_secs(15)).await;
                let mut to_remove = Vec::new();
                let now = now_secs();

                let expired_leases = {
                    let mut state = stream_state_clone.write().await;
                    let expired = state
                        .active_playback_leases
                        .iter()
                        .filter(|(_, lease)| !playback_lease_is_active(lease, now))
                        .map(|(key, _)| key.clone())
                        .collect::<Vec<_>>();
                    for key in &expired {
                        state.active_playback_leases.remove(key);
                    }
                    expired
                };
                for (info_hash, file_idx) in expired_leases {
                    tracing::info!(
                        info_hash = %info_hash,
                        file_idx,
                        ttl_secs = hls_playback_lease_ttl_secs(),
                        "HLS playback lease expired"
                    );

                    let (still_active, active_selection) = {
                        let mut state = stream_state_clone.write().await;
                        let active = state
                            .active_file_streams
                            .get(&(info_hash.clone(), file_idx))
                            .copied()
                            .unwrap_or(0)
                            > 0;
                        if active {
                            (true, None)
                        } else {
                            let sel = match state.active_multifile_files.get(&info_hash).cloned() {
                                Some(selection) if selection.file_idx == file_idx => {
                                    state.active_multifile_files.remove(&info_hash);
                                    tracing::info!(
                                        info_hash = %info_hash,
                                        file_idx,
                                        generation = selection.generation,
                                        reason = "hls-lease-expired",
                                        "multifile_active_file_cleared"
                                    );
                                    None
                                }
                                Some(selection) => Some(selection),
                                None => None,
                            };
                            if let Some((ref h, idx)) = state.active_file
                                && h == &info_hash
                                && idx == file_idx
                            {
                                state.active_file = sel
                                    .as_ref()
                                    .map(|selection| (info_hash.clone(), selection.file_idx));
                            }
                            (false, sel)
                        }
                    };
                    if still_active {
                        continue;
                    }

                    let engine = {
                        let engines = engines_clone.read().await;
                        engines.get(&info_hash).cloned()
                    };
                    if let Some(engine) = engine {
                        if engine.handle.manages_playback_lifecycle() {
                            // The libtorrent coordinator expires its own
                            // generation-scoped HLS lease and performs the
                            // acknowledged pause. Shared delayed cleanup must
                            // not race it.
                            continue;
                        }
                        let reconciled = Self::reconcile_multifile_engine(
                            Arc::clone(&engine),
                            active_selection
                                .as_ref()
                                .map(|selection| selection.file_idx),
                            None,
                            active_selection
                                .as_ref()
                                .map_or(0, |selection| selection.generation),
                            "hls-lease-expired",
                        )
                        .await;
                        if reconciled {
                            continue;
                        }

                        if let Err(err) = engine.handle.clear_file_streaming(file_idx).await {
                            tracing::warn!(
                                info_hash = %info_hash,
                                file_idx,
                                error = %err,
                                "Failed to clear file priorities after HLS playback lease expired"
                            );
                        } else {
                            tracing::info!(
                                info_hash = %info_hash,
                                file_idx,
                                "Cleared file priorities after HLS playback lease expired"
                            );
                        }
                    }
                }

                {
                    // Snapshot the registry and drop the read guard
                    // before awaiting stream state below.
                    let engines_snapshot: Vec<(String, Arc<Engine<B::Handle>>)> = {
                        let read = engines_clone.read().await;
                        read.iter()
                            .map(|(hash, engine)| (hash.clone(), Arc::clone(engine)))
                            .collect()
                    };
                    for (hash, engine) in &engines_snapshot {
                        let engine_active_streams = engine
                            .active_streams
                            .load(std::sync::atomic::Ordering::Relaxed);
                        let last = engine
                            .last_accessed
                            .load(std::sync::atomic::Ordering::Relaxed);
                        let age_secs = now.saturating_sub(last);
                        if age_secs <= INACTIVE_TORRENT_REMOVE_TIMEOUT.as_secs() {
                            continue;
                        }

                        let (
                            active_stream_count,
                            active_file_stream_count,
                            active_playback_lease_count,
                            active_file_matches,
                            active_multifile_matches,
                        ) = {
                            let state = stream_state_clone.read().await;
                            let s_count = state.active_streams.get(hash).copied().unwrap_or(0);
                            let fs_count = state
                                .active_file_streams
                                .iter()
                                .filter(|((stream_hash, _), _)| stream_hash == hash)
                                .map(|(_, count)| *count)
                                .sum::<usize>();
                            let pl_count = state
                                .active_playback_leases
                                .iter()
                                .filter(|((stream_hash, _), lease)| {
                                    stream_hash == hash && playback_lease_is_active(lease, now)
                                })
                                .count();
                            let f_matches = state
                                .active_file
                                .as_ref()
                                .is_some_and(|(stream_hash, _)| stream_hash == hash);
                            let mf_matches = state.active_multifile_files.contains_key(hash);
                            (s_count, fs_count, pl_count, f_matches, mf_matches)
                        };

                        let has_copy_guard = protected_hashes_clone.read().contains_key(hash);
                        let skip_reason = if has_copy_guard {
                            Some("protected_copy")
                        } else if engine_active_streams > 0 {
                            Some("engine_active_streams")
                        } else if active_stream_count > 0 {
                            Some("active_streams")
                        } else if active_file_stream_count > 0 {
                            Some("active_file_streams")
                        } else if active_playback_lease_count > 0 {
                            Some("active_playback_leases")
                        } else if active_file_matches {
                            Some("active_file")
                        } else if active_multifile_matches {
                            Some("active_multifile_file")
                        } else {
                            None
                        };

                        if let Some(skip_reason) = skip_reason {
                            tracing::debug!(
                                info_hash = %hash,
                                age_secs,
                                engine_active_streams,
                                active_stream_count,
                                active_file_stream_count,
                                active_playback_lease_count,
                                active_multifile_matches,
                                removed = false,
                                skip_reason,
                                "Skipping inactive-engine cleanup"
                            );
                        } else {
                            tracing::debug!(
                                info_hash = %hash,
                                age_secs,
                                engine_active_streams,
                                active_stream_count,
                                active_file_stream_count,
                                active_playback_lease_count,
                                active_multifile_matches,
                                removed = true,
                                "Scheduling inactive-engine cleanup"
                            );
                            to_remove.push(hash.clone());
                        }
                    }
                }

                if !to_remove.is_empty() {
                    let mut write = engines_clone.write().await;
                    for hash in &to_remove {
                        debug!(info_hash = %hash, "Auto-removing inactive engine");
                        write.remove(hash);
                    }
                    drop(write);

                    // Actually stop the torrents in the backend session
                    for hash in to_remove {
                        if let Err(e) = backend_clone.remove_torrent(&hash).await {
                            tracing::warn!(
                                info_hash = %hash,
                                error = %e,
                                removed = false,
                                "Failed to remove inactive torrent from backend"
                            );
                        } else {
                            tracing::info!(
                                info_hash = %hash,
                                removed = true,
                                "Removed inactive torrent from backend"
                            );
                        }
                    }
                }

                // Stop all torrent activity when seeding is disabled and no
                // playback is active. A later playback request resumes the
                // torrent before making its requested file wanted.
                if !seeding_flag.load(Ordering::Relaxed) {
                    // Snapshot and drop the guard before awaiting
                    // handle stats/pause below.
                    let engines_snapshot: Vec<(String, Arc<Engine<B::Handle>>)> = {
                        let read = engines_clone.read().await;
                        read.iter()
                            .map(|(hash, engine)| (hash.clone(), Arc::clone(engine)))
                            .collect()
                    };
                    for (hash, engine) in &engines_snapshot {
                        if engine.handle.manages_playback_lifecycle() {
                            continue;
                        }
                        let (hash_active, file_active, playback_active, multifile_active) = {
                            let state = stream_state_clone.read().await;
                            let h_active = state.active_streams.get(hash).copied().unwrap_or(0) > 0;
                            let f_active = state
                                .active_file_streams
                                .iter()
                                .any(|((stream_hash, _), count)| stream_hash == hash && *count > 0);
                            let p_active = state.active_playback_leases.iter().any(
                                |((stream_hash, _), lease)| {
                                    stream_hash == hash && playback_lease_is_active(lease, now)
                                },
                            );
                            let m_active = state.active_multifile_files.contains_key(hash);
                            (h_active, f_active, p_active, m_active)
                        };
                        let reader_active = engine.active_streams.load(Ordering::Relaxed) > 0;
                        if hash_active
                            || file_active
                            || playback_active
                            || multifile_active
                            || reader_active
                        {
                            continue;
                        }

                        // A magnet that is still fetching its info dictionary
                        // must remain connected to the swarm. Inactive engines
                        // are removed by the separate cleanup policy.
                        if !engine.handle.stats().await.has_metadata {
                            continue;
                        }

                        if engine.idle_paused.swap(true, Ordering::Relaxed) {
                            continue;
                        }

                        tracing::info!(
                            info_hash = %hash,
                            "torrent_paused_idle"
                        );
                        if let Err(e) = engine.handle.pause_torrent().await {
                            tracing::warn!(
                                info_hash = %hash,
                                error = %e,
                                "Failed to pause idle torrent"
                            );
                            engine.idle_paused.store(false, Ordering::Relaxed);
                        }
                    }
                }
            }
        });

        efs
    }

    /// Adds a torrent from `source` with optional `extra_trackers`.
    ///
    /// # Errors
    ///
    /// Returns an error if the backend fails to add the torrent.
    pub async fn add_torrent(
        &self,
        source: TorrentSource,
        extra_trackers: Option<Vec<String>>,
    ) -> Result<Arc<Engine<B::Handle>>> {
        // Keep the addon's trackers first, followed by the cached RTT ranking
        // and the built-in fallback list. Deduplicate without changing order.
        let mut trackers = extra_trackers.unwrap_or_default();
        trackers.extend(self.tracker_manager.get_trackers().await);
        trackers.extend(DEFAULT_TRACKERS.iter().map(ToString::to_string));
        let mut seen = std::collections::HashSet::new();
        trackers.retain(|tracker| seen.insert(tracker.clone()));

        debug!(count = trackers.len(), "Adding torrent with trackers");

        let _admission = self.cache_eviction.read().await;
        let handle = self.backend.add_torrent(source, trackers).await?;
        let info_hash = handle.info_hash();

        let mut engines = self.engines.write().await;
        if let Some(engine) = engines.get(&info_hash) {
            engine.touch();
            return Ok(Arc::clone(engine));
        }

        let engine = Arc::new(Engine::new_with_handle(handle, &info_hash));
        engines.insert(info_hash.clone(), Arc::clone(&engine));
        Ok(engine)
    }

    /// Returns the engine for `info_hash`, if loaded, and updates its access timestamp.
    pub async fn get_engine(&self, info_hash: &str) -> Option<Arc<Engine<B::Handle>>> {
        let engines = self.engines.read().await;
        let engine = engines
            .get(lowercased_info_hash(info_hash).as_ref())
            .cloned();
        if let Some(engine) = &engine {
            engine.touch();
        }
        engine
    }

    /// Returns the existing engine for `info_hash`, or adds it as a magnet URI.
    ///
    /// # Errors
    ///
    /// Returns an error if adding the magnet torrent fails.
    pub async fn get_or_add_engine(&self, info_hash: &str) -> Result<Arc<Engine<B::Handle>>> {
        if let Some(engine) = self.get_engine(info_hash).await {
            return Ok(engine);
        }
        let magnet = format!("magnet:?xt=urn:btih:{info_hash}");
        self.add_torrent(TorrentSource::Url(magnet), None).await
    }

    /// Removes the torrent engine for `info_hash` from the in-memory registry.
    pub async fn remove_engine(&self, info_hash: &str) {
        let mut engines = self.engines.write().await;
        engines.remove(lowercased_info_hash(info_hash).as_ref());
    }

    /// Protects a cached torrent file path (and its owning engine) from
    /// eviction or idle cleanup until the returned guard is dropped.
    #[must_use]
    pub fn protect_copy_file(&self, info_hash: &str, path: std::path::PathBuf) -> ActiveCopyGuard {
        let info_hash = lowercased_info_hash(info_hash).into_owned();
        *self
            .protected_copy_paths
            .write()
            .entry(path.clone())
            .or_insert(0) += 1;
        *self
            .protected_copy_hashes
            .write()
            .entry(info_hash.clone())
            .or_insert(0) += 1;
        ActiveCopyGuard {
            info_hash,
            path,
            protected_paths: Arc::clone(&self.protected_copy_paths),
            protected_hashes: Arc::clone(&self.protected_copy_hashes),
        }
    }

    /// Snapshot of torrent file paths currently protected for independent copying.
    pub fn protected_copy_paths(&self) -> Vec<std::path::PathBuf> {
        self.protected_copy_paths.read().keys().cloned().collect()
    }

    /// Subscribes to foreground playback start/idle transitions across torrents.
    pub fn subscribe_playback_activity(
        &self,
    ) -> tokio::sync::broadcast::Receiver<PlaybackActivityEvent> {
        self.playback_activity_tx.subscribe()
    }

    /// Returns `true` when `info_hash` has any active foreground stream reader
    /// or unexpired HLS playback lease.
    pub async fn has_active_playback(&self, info_hash: &str) -> bool {
        let info_hash = lowercased_info_hash(info_hash);
        let now = now_secs();
        let state = self.stream_state.read().await;
        let has_stream = state
            .active_streams
            .get(info_hash.as_ref())
            .copied()
            .unwrap_or(0)
            > 0;
        let has_file_stream = state
            .active_file_streams
            .iter()
            .any(|((hash, _), count)| hash == info_hash.as_ref() && *count > 0);
        let has_lease = state
            .active_playback_leases
            .iter()
            .any(|((hash, _), lease)| {
                hash == info_hash.as_ref() && playback_lease_is_active(lease, now)
            });
        has_stream || has_file_stream || has_lease
    }

    /// Blocks torrent admission while the cache cleaner snapshots ownership
    /// and unlinks inactive files. Existing torrents remain available.
    pub async fn lock_cache_eviction(&self) -> tokio::sync::RwLockWriteGuard<'_, ()> {
        self.cache_eviction.write().await
    }

    /// Returns statistics snapshots for all active torrent engines.
    pub async fn get_all_statistics(&self) -> HashMap<String, crate::backend::EngineStats> {
        let engines_snapshot: Vec<(String, Arc<Engine<B::Handle>>)> = {
            let engines = self.engines.read().await;
            engines
                .iter()
                .map(|(hash, engine)| (hash.clone(), Arc::clone(engine)))
                .collect()
        };
        let mut stats = HashMap::new();
        for (hash, engine) in engines_snapshot {
            stats.insert(hash, engine.get_statistics().await);
        }
        stats
    }

    /// Lists the info hashes of all currently loaded torrent engines.
    pub async fn list_engines(&self) -> Vec<String> {
        let engines = self.engines.read().await;
        engines.keys().cloned().collect()
    }

    /// Builds a snapshot of active streams, HLS leases, and multi-file selections.
    pub async fn stream_activity_snapshot(&self) -> StreamActivitySnapshot {
        let engines = self.engines.read().await;
        let engine_count = engines.len();
        let engine_active_streams = engines
            .values()
            .map(|engine| {
                engine
                    .active_streams
                    .load(std::sync::atomic::Ordering::Relaxed)
            })
            .sum();
        let idle_paused_torrents = engines
            .iter()
            .filter(|(_, engine)| engine.idle_paused.load(Ordering::Relaxed))
            .map(|(hash, _)| hash.clone())
            .collect();
        drop(engines);

        let now = now_secs();
        let state = self.stream_state.read().await;
        let active_streams = state.active_streams.clone();
        let active_file_streams = state
            .active_file_streams
            .iter()
            .map(|((info_hash, file_idx), count)| ActiveFileStreamSnapshot {
                info_hash: info_hash.clone(),
                file_idx: *file_idx,
                count: *count,
            })
            .collect();
        let active_file =
            state
                .active_file
                .as_ref()
                .map(|(info_hash, file_idx)| ActiveFileSnapshot {
                    info_hash: info_hash.clone(),
                    file_idx: *file_idx,
                });
        let active_playback_leases = state
            .active_playback_leases
            .iter()
            .filter(|(_, lease)| playback_lease_is_active(lease, now))
            .map(
                |((info_hash, file_idx), lease)| ActivePlaybackLeaseSnapshot {
                    info_hash: info_hash.clone(),
                    file_idx: *file_idx,
                    last_seen_secs: lease.last_seen_secs,
                    expires_in_secs: lease.expires_at_secs.saturating_sub(now),
                },
            )
            .collect();
        let active_multifile_selections = state
            .active_multifile_files
            .iter()
            .map(|(info_hash, selection)| MultiFileActiveSelectionSnapshot {
                info_hash: info_hash.clone(),
                file_idx: selection.file_idx,
                generation: selection.generation,
                source: selection.source.to_string(),
                last_seen_secs: selection.last_seen_secs,
            })
            .collect();
        drop(state);

        StreamActivitySnapshot {
            uptime_secs: now,
            engine_count,
            engine_active_streams,
            active_file_priority_generation: self.priority_generation.load(Ordering::Relaxed),
            active_streams,
            active_file_streams,
            active_file,
            active_playback_leases,
            active_multifile_selections,
            idle_paused_torrents,
        }
    }

    /// Builds a combined stream-activity and backend-memory diagnostics snapshot.
    pub async fn diagnostics_snapshot(&self) -> EngineDiagnosticsSnapshot {
        let streams = self.stream_activity_snapshot().await;
        let memory = self.backend.memory_diagnostics().await;

        EngineDiagnosticsSnapshot {
            uptime_secs: now_secs(),
            streams,
            memory,
        }
    }

    /// Called when a stream starts for a torrent file.
    /// Several torrent files may be active at once; cleanup is per file stream.
    /// Records that a direct HTTP stream has started for `(info_hash, file_idx)`.
    pub async fn on_stream_start(&self, info_hash: &str, file_idx: usize) {
        let info_hash = info_hash.to_lowercase();
        let native_lifecycle = self
            .get_engine(&info_hash)
            .await
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle());
        if native_lifecycle {
            if let Some(engine) = self.get_engine(&info_hash).await {
                engine.touch();
            }
            self.stream_state.write().await.active_file = Some((info_hash.clone(), file_idx));
        } else {
            self.activate_file(&info_hash, file_idx, PlaybackMode::Streaming, "stream")
                .await;
        }

        // Also update legacy active_streams counter
        let was_idle = {
            let mut state = self.stream_state.write().await;
            let count = state.active_streams.entry(info_hash.clone()).or_insert(0);
            let idle = *count == 0;
            *count += 1;
            *state
                .active_file_streams
                .entry((info_hash.clone(), file_idx))
                .or_insert(0) += 1;
            idle
        };
        if was_idle {
            let _ = self
                .playback_activity_tx
                .send(PlaybackActivityEvent::Started {
                    info_hash: info_hash.clone(),
                });
        }

        tracing::debug!(
            "Stream started for {} file_idx={} (shared mode)",
            info_hash,
            file_idx
        );
    }

    async fn activate_file(
        &self,
        info_hash: &str,
        file_idx: usize,
        mode: PlaybackMode,
        source: &'static str,
    ) {
        let mut is_multifile = false;
        if let Some(engine) = self.get_engine(info_hash).await {
            engine.touch();
            if engine.handle.manages_playback_lifecycle() {
                self.stream_state.write().await.active_file =
                    Some((info_hash.to_string(), file_idx));
                return;
            }
            is_multifile = engine.handle.file_count().await > 1;

            // Any new playback activity must resume a torrent that was paused
            // by the idle seeding-disabled policy.
            if let Err(err) = engine.handle.resume_torrent().await {
                tracing::warn!(
                    info_hash = %info_hash,
                    file_idx,
                    error = %err,
                    source,
                    "Failed to resume torrent for active stream"
                );
            } else if engine.idle_paused.swap(false, Ordering::Relaxed) {
                tracing::info!(
                    info_hash = %info_hash,
                    file_idx,
                    source,
                    "torrent_resumed_for_stream"
                );
            }

            if mode == PlaybackMode::KeepDownloading
                && !is_multifile
                && let Err(err) = engine.handle.keep_file_downloading(file_idx).await
            {
                tracing::warn!(
                    info_hash = %info_hash,
                    file_idx,
                    error = %err,
                    source,
                    "Failed to keep HLS playback file downloading"
                );
            }
        }

        self.stream_state.write().await.active_file = Some((info_hash.to_string(), file_idx));

        if is_multifile {
            self.activate_multifile_file(info_hash, file_idx, None, source)
                .await;
        }
    }

    /// Marks `file_idx` as the sole active file for a multi-file torrent during playback.
    pub async fn activate_multifile_file_for_playback(
        &self,
        info_hash: &str,
        file_idx: usize,
        hot_file: Option<HotFilePriorityPlan>,
        source: &'static str,
    ) {
        let info_hash = info_hash.to_lowercase();
        if self
            .get_engine(&info_hash)
            .await
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle())
        {
            return;
        }
        self.activate_multifile_file(&info_hash, file_idx, hot_file, source)
            .await;
    }

    async fn activate_multifile_file(
        &self,
        info_hash: &str,
        file_idx: usize,
        hot_file: Option<HotFilePriorityPlan>,
        source: &'static str,
    ) {
        let Some(engine) = self.get_engine(info_hash).await else {
            return;
        };

        if engine.handle.file_count().await <= 1 {
            return;
        }

        let generation = self.priority_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let now = now_secs();
        let previous_file_idx = {
            let mut state = self.stream_state.write().await;
            let prev = state
                .active_multifile_files
                .insert(
                    info_hash.to_string(),
                    MultiFileActiveSelection {
                        file_idx,
                        generation,
                        source,
                        last_seen_secs: now,
                    },
                )
                .map(|selection| selection.file_idx);

            state
                .active_playback_leases
                .retain(|(hash, idx), _| hash.as_str() != info_hash || *idx == file_idx);
            state
                .active_file_streams
                .retain(|(hash, idx), _| hash.as_str() != info_hash || *idx == file_idx);
            state.active_file = Some((info_hash.to_string(), file_idx));
            prev
        };

        engine.touch();
        if let Err(err) = engine.handle.resume_torrent().await {
            tracing::warn!(
                info_hash = %info_hash,
                file_idx,
                generation,
                error = %err,
                source,
                "Failed to resume torrent for multi-file active file"
            );
        } else {
            engine.idle_paused.store(false, Ordering::Relaxed);
        }

        Self::reconcile_multifile_engine(engine, Some(file_idx), hot_file, generation, source)
            .await;

        tracing::debug!(
            info_hash = %info_hash,
            file_idx,
            previous_file_idx,
            generation,
            source,
            "multifile_active_file_selected"
        );
    }

    async fn reconcile_multifile_engine(
        engine: Arc<Engine<B::Handle>>,
        active_file: Option<usize>,
        hot_file: Option<HotFilePriorityPlan>,
        generation: u64,
        reason: &'static str,
    ) -> bool {
        if engine.handle.manages_playback_lifecycle() {
            return true;
        }
        if engine.handle.file_count().await <= 1 {
            return false;
        }

        if let Err(err) = engine
            .handle
            .reconcile_file_priorities(TorrentFilePriorityPlan {
                active_file,
                hot_file,
                generation,
                reason,
            })
            .await
        {
            tracing::warn!(
                info_hash = %engine.info_hash,
                generation,
                reason,
                error = %err,
                "Failed to reconcile multi-file priorities"
            );
        }

        true
    }

    /// Refresh an HLS playback lease. HLS segment reads are short-lived, so this
    /// keeps the requested file wanted while the player is buffered.
    pub async fn refresh_hls_playback(
        &self,
        info_hash: &str,
        file_idx: usize,
        source: &'static str,
    ) {
        let info_hash = info_hash.to_lowercase();
        let now = now_secs();
        let engine = self.get_engine(&info_hash).await;
        let native_lifecycle = engine
            .as_ref()
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle());
        let ttl = if native_lifecycle {
            LIBTORRENT_HLS_PLAYBACK_LEASE_TTL
        } else {
            HLS_PLAYBACK_LEASE_TTL
        };
        {
            let mut state = self.stream_state.write().await;
            state.active_playback_leases.insert(
                (info_hash.clone(), file_idx),
                PlaybackLease {
                    last_seen_secs: now,
                    expires_at_secs: now.saturating_add(ttl.as_secs()),
                },
            );
        }

        if let Some(engine) = engine {
            engine.touch();
            if native_lifecycle {
                self.stream_state.write().await.active_file = Some((info_hash.clone(), file_idx));
                if let Err(error) = engine.handle.refresh_hls_activity(file_idx, source).await {
                    tracing::warn!(
                        info_hash = %info_hash,
                        file_idx,
                        source,
                        %error,
                        "Failed to refresh libtorrent HLS playback"
                    );
                }
            } else {
                self.activate_file(&info_hash, file_idx, PlaybackMode::KeepDownloading, source)
                    .await;
            }
        }

        tracing::debug!(
            info_hash = %info_hash,
            file_idx,
            source,
            ttl_secs = ttl.as_secs(),
            "HLS playback lease refreshed"
        );
    }

    /// Refresh a lease only if playback is already known to be active. This is
    /// used by stats.json so a progress poll cannot create a new download.
    pub async fn refresh_existing_hls_playback(
        &self,
        info_hash: &str,
        file_idx: usize,
        source: &'static str,
    ) -> bool {
        let info_hash = info_hash.to_lowercase();
        let now = now_secs();
        let engine = self.get_engine(&info_hash).await;
        let native_lifecycle = engine
            .as_ref()
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle());
        let ttl = if native_lifecycle {
            LIBTORRENT_HLS_PLAYBACK_LEASE_TTL
        } else {
            HLS_PLAYBACK_LEASE_TTL
        };
        let refreshed = {
            let mut state = self.stream_state.write().await;
            let key = (info_hash.clone(), file_idx);
            match state.active_playback_leases.get_mut(&key) {
                Some(lease) if playback_lease_is_active(lease, now) => {
                    lease.last_seen_secs = now;
                    lease.expires_at_secs = now.saturating_add(ttl.as_secs());
                    true
                }
                Some(_) => {
                    state.active_playback_leases.remove(&key);
                    false
                }
                None => false,
            }
        };

        if refreshed {
            if let Some(engine) = engine {
                if native_lifecycle {
                    engine.touch();
                    if let Err(error) = engine.handle.refresh_hls_activity(file_idx, source).await {
                        tracing::warn!(
                            info_hash = %info_hash,
                            file_idx,
                            source,
                            %error,
                            "Failed to refresh existing libtorrent HLS playback"
                        );
                    }
                } else {
                    self.activate_file(&info_hash, file_idx, PlaybackMode::KeepDownloading, source)
                        .await;
                }
            }
            tracing::debug!(
                info_hash = %info_hash,
                file_idx,
                source,
                "Existing HLS playback lease refreshed"
            );
        }

        refreshed
    }

    /// End an HLS playback lease immediately when the client sends an explicit
    /// destroy signal. Silent page closes are handled by lease expiry.
    pub async fn end_hls_playback(&self, info_hash: &str, file_idx: usize, reason: &'static str) {
        let info_hash = info_hash.to_lowercase();
        let removed = {
            let mut state = self.stream_state.write().await;
            state
                .active_playback_leases
                .remove(&(info_hash.clone(), file_idx))
                .is_some()
        };

        let engine = self.get_engine(&info_hash).await;
        let native_lifecycle = engine
            .as_ref()
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle());

        if removed || native_lifecycle {
            tracing::info!(
                info_hash = %info_hash,
                file_idx,
                reason,
                "HLS playback lease ended"
            );
            if let Some(engine) = engine
                && native_lifecycle
            {
                if let Err(error) = engine.handle.end_hls_activity(file_idx, reason).await {
                    tracing::warn!(
                        info_hash = %info_hash,
                        file_idx,
                        reason,
                        %error,
                        "Failed to end libtorrent HLS playback"
                    );
                }
                return;
            }
            self.schedule_file_cleanup(info_hash.clone(), file_idx)
                .await;
            self.schedule_torrent_pause(info_hash);
        }
    }

    /// Called when a stream ends for a torrent file
    pub async fn on_stream_end(&self, info_hash: &str, file_idx: usize) {
        let info_hash = info_hash.to_lowercase();

        let (hash_streams_remaining, file_streams_remaining, remaining) = {
            let mut state = self.stream_state.write().await;
            let h_rem = if let Some(count) = state.active_streams.get_mut(&info_hash) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    state.active_streams.remove(&info_hash);
                    0
                } else {
                    *count
                }
            } else {
                0
            };

            let key = (info_hash.clone(), file_idx);
            let f_rem = if let Some(count) = state.active_file_streams.get_mut(&key) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    state.active_file_streams.remove(&key);
                    0
                } else {
                    *count
                }
            } else {
                0
            };

            let total = state.active_streams.values().sum::<usize>();
            (h_rem, f_rem, total)
        };

        let native_lifecycle = if let Some(engine) = self.get_engine(&info_hash).await {
            // Reset idle age so removal happens after the stream becomes
            // inactive, not after the stream originally started.
            engine.touch();
            engine.handle.manages_playback_lifecycle()
        } else {
            false
        };

        if !native_lifecycle && hash_streams_remaining == 0 && file_streams_remaining == 0 {
            self.schedule_torrent_pause(info_hash.clone());
        }

        if !native_lifecycle && file_streams_remaining == 0 {
            self.schedule_file_cleanup(info_hash.clone(), file_idx)
                .await;
        }
        if hash_streams_remaining == 0 && file_streams_remaining == 0 {
            let _ = self.playback_activity_tx.send(PlaybackActivityEvent::Idle {
                info_hash: info_hash.clone(),
            });
        }

        tracing::debug!(
            "Stream ended for {} file_idx={}, total active streams: {}, file streams remaining: {}",
            info_hash,
            file_idx,
            remaining,
            file_streams_remaining
        );
    }

    /// Promptly pause an idle torrent shortly after the last stream on it ends
    /// when seeding is disabled. A later playback request resumes it before
    /// selecting the requested file.
    fn schedule_torrent_pause(&self, info_hash: String) {
        // Dropping a Tokio JoinHandle detaches the task instead of cancelling it.
        drop(self.schedule_torrent_pause_after(info_hash, INACTIVE_TORRENT_PAUSE_GRACE));
    }

    fn schedule_torrent_pause_after(
        &self,
        info_hash: String,
        delay: Duration,
    ) -> tokio::task::JoinHandle<()> {
        let engines = Arc::clone(&self.engines);
        let stream_state = Arc::clone(&self.stream_state);
        let seeding_enabled = Arc::clone(&self.seeding_enabled);

        tokio::spawn(async move {
            tokio::time::sleep(delay).await;

            if seeding_enabled.load(Ordering::Relaxed) {
                return;
            }

            let (hash_active, file_active, playback_active, multifile_active) = {
                let now = now_secs();
                let state = stream_state.read().await;
                let h_active = state.active_streams.get(&info_hash).copied().unwrap_or(0) > 0;
                let f_active = state
                    .active_file_streams
                    .iter()
                    .any(|((hash, _), count)| hash == &info_hash && *count > 0);
                let p_active = state
                    .active_playback_leases
                    .iter()
                    .any(|((hash, _), lease)| {
                        hash == &info_hash && playback_lease_is_active(lease, now)
                    });
                let m_active = state.active_multifile_files.contains_key(&info_hash);
                (h_active, f_active, p_active, m_active)
            };
            if hash_active || file_active || playback_active || multifile_active {
                tracing::debug!(
                    info_hash = %info_hash,
                    hash_active,
                    file_active,
                    playback_active,
                    multifile_active,
                    "Skipping idle pause because stream activity resumed"
                );
                return;
            }

            let engine = {
                let engines = engines.read().await;
                engines.get(&info_hash).cloned()
            };
            if let Some(engine) = engine {
                let reader_active = engine.active_streams.load(Ordering::Relaxed) > 0;
                if reader_active {
                    tracing::debug!(
                        info_hash = %info_hash,
                        reader_active,
                        "Skipping idle pause because a file or metadata reader is active"
                    );
                    return;
                }
                if !engine.handle.stats().await.has_metadata {
                    tracing::debug!(
                        info_hash = %info_hash,
                        "Skipping idle pause while torrent metadata is unresolved"
                    );
                    return;
                }
                engine.touch();
                if engine.idle_paused.swap(true, Ordering::Relaxed) {
                    return;
                }
                tracing::info!(
                    info_hash = %info_hash,
                    "torrent_paused_idle"
                );
                if let Err(err) = engine.handle.pause_torrent().await {
                    tracing::warn!(
                        info_hash = %info_hash,
                        error = %err,
                        "Failed to pause inactive torrent after grace period"
                    );
                    engine.idle_paused.store(false, Ordering::Relaxed);
                }
            }
        })
    }

    async fn schedule_file_cleanup(&self, info_hash: String, file_idx: usize) {
        drop(
            self.schedule_file_cleanup_after(info_hash, file_idx, Duration::from_secs(5))
                .await,
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Delayed cleanup must atomically verify generation, active streams, and leases"
    )]
    async fn schedule_file_cleanup_after(
        &self,
        info_hash: String,
        file_idx: usize,
        delay: Duration,
    ) -> Option<tokio::task::JoinHandle<()>> {
        if self
            .get_engine(&info_hash)
            .await
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle())
        {
            return None;
        }
        let engines = Arc::clone(&self.engines);
        let stream_state = Arc::clone(&self.stream_state);
        let scheduled_generation = {
            let state = self.stream_state.read().await;
            state
                .active_multifile_files
                .get(&info_hash)
                .filter(|selection| selection.file_idx == file_idx)
                .map(|selection| selection.generation)
        };

        Some(tokio::spawn(async move {
            tokio::time::sleep(delay).await;

            let key = (info_hash.clone(), file_idx);
            let active_selection = {
                let now = now_secs();
                let mut state = stream_state.write().await;
                let still_active = state.active_file_streams.get(&key).copied().unwrap_or(0) > 0;
                if still_active {
                    tracing::debug!(
                        "Skipping delayed cleanup for {} idx={} because a new stream started",
                        info_hash,
                        file_idx
                    );
                    return;
                }
                let playback_active = state
                    .active_playback_leases
                    .get(&key)
                    .is_some_and(|lease| playback_lease_is_active(lease, now));
                if playback_active {
                    tracing::info!(
                        info_hash = %info_hash,
                        file_idx,
                        "Skipping delayed cleanup because HLS playback lease is active"
                    );
                    return;
                }

                let sel = match state.active_multifile_files.get(&info_hash).cloned() {
                    Some(selection) if selection.file_idx == file_idx => {
                        if scheduled_generation == Some(selection.generation) {
                            state.active_multifile_files.remove(&info_hash);
                            tracing::info!(
                                info_hash = %info_hash,
                                file_idx,
                                generation = selection.generation,
                                reason = "delayed-cleanup",
                                "multifile_active_file_cleared"
                            );
                            None
                        } else {
                            tracing::debug!(
                                info_hash = %info_hash,
                                file_idx,
                                scheduled_generation,
                                active_generation = selection.generation,
                                "Skipping delayed cleanup because multi-file selection is newer"
                            );
                            return;
                        }
                    }
                    Some(selection) => Some(selection),
                    None => None,
                };

                if let Some((ref h, idx)) = state.active_file
                    && h == &info_hash
                    && idx == file_idx
                {
                    tracing::info!(
                        "Delayed cleanup: clearing active file for {} file_idx={}",
                        info_hash,
                        file_idx
                    );
                    state.active_file = sel
                        .as_ref()
                        .map(|selection| (info_hash.clone(), selection.file_idx));
                }

                sel
            };

            let engine = {
                let engines = engines.read().await;
                engines.get(&info_hash).cloned()
            };
            if let Some(engine) = engine {
                let reconciled = Self::reconcile_multifile_engine(
                    Arc::clone(&engine),
                    active_selection
                        .as_ref()
                        .map(|selection| selection.file_idx),
                    None,
                    active_selection
                        .as_ref()
                        .map(|selection| selection.generation)
                        .or(scheduled_generation)
                        .unwrap_or(0),
                    "delayed-cleanup",
                )
                .await;
                if reconciled {
                    tracing::info!(
                        info_hash = %info_hash,
                        file_idx,
                        active_file = active_selection.as_ref().map(|selection| selection.file_idx),
                        "Delayed cleanup: reconciled multi-file priorities"
                    );
                    return;
                }

                if let Err(e) = engine.handle.clear_file_streaming(file_idx).await {
                    tracing::warn!(
                        "Failed to clear file priorities for {} idx={}: {}",
                        info_hash,
                        file_idx,
                        e
                    );
                } else {
                    tracing::info!(
                        "Delayed cleanup: cleared file priorities for {} idx={}",
                        info_hash,
                        file_idx
                    );
                }
            }
        }))
    }

    /// Get a reference to the backend for direct access
    pub fn get_backend(&self) -> &Arc<B> {
        &self.backend
    }
}

#[cfg(feature = "libtorrent")]
impl BackendEngineFS<LibtorrentBackend> {
    /// Creates a new memory-backed `libtorrent` [`EngineFS`] instance.
    ///
    /// # Errors
    ///
    /// Returns an error if the native `libtorrent` session fails to initialize.
    pub async fn new(
        root_dir: std::path::PathBuf,
        config: crate::backend::BackendConfig,
    ) -> Result<Self> {
        Self::new_with_storage(root_dir, config, None).await
    }

    /// Creates a new memory-backed `libtorrent` [`EngineFS`] with tracker persistence.
    ///
    /// # Errors
    ///
    /// Returns an error if the native `libtorrent` session fails to initialize.
    #[expect(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "Async signature kept for API symmetry with async constructors"
    )]
    pub async fn new_with_storage(
        root_dir: std::path::PathBuf,
        config: crate::backend::BackendConfig,
        tracker_storage: Option<Arc<dyn crate::trackers::TrackerStorage>>,
    ) -> Result<Self> {
        let download_dir = root_dir.join("libtorrent-downloads");
        let backend = LibtorrentBackend::new(download_dir.clone(), config)?;

        let efs = Self::new_with_backend_and_storage(
            backend,
            HashMap::new(),
            download_dir.clone(),
            download_dir,
            tracker_storage,
        );

        Ok(efs)
    }

    /// Creates a new disk-backed `libtorrent` [`EngineFS`] with tracker persistence.
    ///
    /// # Errors
    ///
    /// Returns an error if the native `libtorrent` session fails to initialize.
    #[expect(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "Async signature kept for API symmetry with async constructors"
    )]
    pub async fn new_disk_backed(
        root_dir: std::path::PathBuf,
        config: crate::backend::BackendConfig,
        tracker_storage: Option<Arc<dyn crate::trackers::TrackerStorage>>,
    ) -> Result<Self> {
        let download_dir = root_dir.join("torrent-cache");
        let backend = LibtorrentBackend::new_disk_backed(download_dir.clone(), config)?;

        Ok(Self::new_with_backend_and_storage(
            backend,
            HashMap::new(),
            download_dir.clone(),
            download_dir,
            tracker_storage,
        ))
    }

    /// Update session settings dynamically (called when user changes torrent profile)
    pub async fn update_speed_profile(&self, profile: &crate::backend::TorrentSpeedProfile) {
        self.backend
            .update_session_settings(profile, &crate::backend::TorrentPrivacyConfig::default())
            .await;
    }

    /// Update session settings dynamically (called when user changes torrent settings)
    pub async fn update_torrent_settings(
        &self,
        profile: &crate::backend::TorrentSpeedProfile,
        privacy: &crate::backend::TorrentPrivacyConfig,
    ) {
        self.backend.update_session_settings(profile, privacy).await;
    }

    /// Forces an immediate refresh and re-ranking of the cached tracker list.
    ///
    /// # Errors
    ///
    /// Returns an error if fetching, parsing, or persisting the configured tracker list fails.
    pub async fn refresh_trackers(&self) -> Result<TrackerRefreshOutcome> {
        self.tracker_manager.force_refresh().await
    }

    /// Updates the seeding policy for active and future torrents.
    pub fn set_seeding_enabled(&self, policy: impl Into<crate::backend::SeedingPolicy>) {
        let policy = policy.into();
        let enabled = policy.is_enabled();
        self.seeding_enabled.store(enabled, Ordering::Relaxed);
        self.backend.set_seeding_enabled(policy);
        tracing::info!(seeding_enabled = enabled, "Seeding policy updated");

        // When seeding is turned back on, resume torrents the seeding-disabled
        // policy had paused so they can seed again. Turning seeding off is
        // handled lazily by the periodic loop / schedule_torrent_pause.
        if enabled {
            let engines = Arc::clone(&self.engines);
            tokio::spawn(async move {
                let read = engines.read().await;
                for engine in read.values() {
                    if engine.handle.manages_playback_lifecycle() {
                        continue;
                    }
                    if engine.idle_paused.swap(false, Ordering::Relaxed)
                        && let Err(err) = engine.handle.resume_torrent().await
                    {
                        tracing::warn!(
                            info_hash = %engine.info_hash,
                            error = %err,
                            "Failed to resume torrent after re-enabling seeding"
                        );
                        engine.idle_paused.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    }

    /// Returns `true` when seeding is enabled.
    pub fn seeding_enabled(&self) -> bool {
        self.seeding_enabled.load(Ordering::Relaxed)
    }

    /// Mark the torrent as active without pausing other active torrents.
    pub async fn focus_torrent(&self, target_info_hash: &str) {
        if self
            .get_engine(&target_info_hash.to_lowercase())
            .await
            .is_some_and(|engine| engine.handle.manages_playback_lifecycle())
        {
            return;
        }
        self.backend.set_streaming_mode(true).await;
        // focus_torrent resumes the torrent and reannounces to the swarm. Only
        // do that when the torrent still needs the swarm (not finished) or when
        // seeding is enabled. A finished torrent with seeding disabled is served
        // from disk and must stay paused so it is not re-seeded.
        let needs_swarm = match self.get_engine(target_info_hash).await {
            Some(engine) => !engine.handle.is_finished().await,
            None => false,
        };
        if needs_swarm || self.seeding_enabled.load(Ordering::Relaxed) {
            self.backend.focus_torrent(target_info_hash).await;
        }
    }

    /// Resume all paused torrents (called when streaming ends)
    /// Also disables streaming mode (restores normal upload)
    pub async fn resume_all_torrents(&self) {
        self.backend.resume_all_torrents().await;
    }

    /// Pause all torrents (called when no active streams remain)
    pub async fn pause_all_torrents(&self) {
        self.backend.pause_all_torrents().await;
    }

    /// Enable or disable streaming mode (limits uploads during streaming)
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Simple boolean toggle matching legacy streaming mode API"
    )]
    pub async fn set_streaming_mode(&self, enabled: bool) {
        self.backend.set_streaming_mode(enabled).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{
        BackendFileInfo, EngineStats, FileStreamTrait, Growler, PeerSearch, PieceReadiness,
        StatsFile, StatsOptions, SwarmCap, TorrentFilePriorityPlan,
    };
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    const TEST_HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    #[derive(Default)]
    struct FakeCounters {
        keep_file_downloading: AtomicUsize,
        clear_file_streaming: AtomicUsize,
        resume_torrent: AtomicUsize,
        pause_torrent: AtomicUsize,
        reconcile_file_priorities: AtomicUsize,
        last_active_file: Mutex<Option<usize>>,
        last_generation: AtomicU64,
    }

    #[derive(Clone)]
    struct FakeHandle {
        info_hash: String,
        counters: Arc<FakeCounters>,
        file_count: usize,
    }

    struct FakeBackend {
        handle: FakeHandle,
    }

    #[expect(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "Fake mirrors the async trait signatures for tests"
    )]
    impl FakeBackend {
        async fn add_torrent(
            &self,
            _source: TorrentSource,
            _trackers: Vec<String>,
        ) -> EngineResult<FakeHandle> {
            Ok(self.handle.clone())
        }

        async fn get_torrent(&self, info_hash: &str) -> Option<FakeHandle> {
            (info_hash == self.handle.info_hash).then(|| self.handle.clone())
        }

        async fn remove_torrent(&self, _info_hash: &str) -> EngineResult<()> {
            Ok(())
        }

        async fn list_torrents(&self) -> Vec<String> {
            vec![self.handle.info_hash.clone()]
        }

        async fn memory_diagnostics(&self) -> BackendMemoryDiagnostics {
            BackendMemoryDiagnostics::default()
        }
    }

    #[expect(
        clippy::unused_async,
        clippy::unused_async_trait_impl,
        reason = "Fake mirrors the async trait signatures for tests"
    )]
    impl FakeHandle {
        fn info_hash(&self) -> String {
            self.info_hash.clone()
        }

        async fn stats(&self) -> EngineStats {
            let files = (0..self.file_count)
                .map(|idx| StatsFile {
                    name: format!("video-{idx}.mkv"),
                    path: format!("video-{idx}.mkv"),
                    length: 100,
                    offset: u64::try_from(idx).unwrap_or(0) * 100,
                    downloaded: 50,
                    progress: 0.5,
                })
                .collect();
            EngineStats {
                name: "fake".to_string(),
                info_hash: self.info_hash.clone(),
                files,
                sources: vec![],
                opts: StatsOptions {
                    connections: None,
                    dht: true,
                    growler: Growler::default(),
                    handshake_timeout: None,
                    path: String::new(),
                    peer_search: PeerSearch::default(),
                    swarm_cap: SwarmCap::default(),
                    timeout: None,
                    tracker: true,
                    r#virtual: false,
                },
                download_speed: 0.0,
                upload_speed: 0.0,
                downloaded: 50,
                uploaded: 0,
                unchoked: 0,
                peers: 0,
                queued: 0,
                unique: 0,
                connection_tries: 0,
                peer_search_running: false,
                stream_len: 100,
                stream_name: "video.mkv".to_string(),
                stream_progress: 0.5,
                swarm_connections: 0,
                swarm_paused: false,
                swarm_size: 0,
                is_finished: false,
                has_metadata: self.file_count > 0,
            }
        }

        async fn add_trackers(&self, _trackers: Vec<String>) -> EngineResult<()> {
            Ok(())
        }

        async fn resume_torrent(&self) -> EngineResult<()> {
            self.counters.resume_torrent.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn pause_torrent(&self) -> EngineResult<()> {
            self.counters.pause_torrent.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn keep_file_downloading(&self, _file_idx: usize) -> EngineResult<()> {
            self.counters
                .keep_file_downloading
                .fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn reconcile_file_priorities(
            &self,
            plan: TorrentFilePriorityPlan,
        ) -> EngineResult<()> {
            self.counters
                .reconcile_file_priorities
                .fetch_add(1, Ordering::SeqCst);
            *self.counters.last_active_file.lock().unwrap() = plan.active_file;
            self.counters
                .last_generation
                .store(plan.generation, Ordering::SeqCst);
            Ok(())
        }

        async fn get_file_reader(
            &self,
            _file_idx: usize,
            _start_offset: u64,
            _priority: u8,
            _bitrate: Option<u64>,
            _intent: crate::backend::priorities::PlaybackIntent,
        ) -> EngineResult<Box<dyn FileStreamTrait>> {
            Err(EngineError::Other("not implemented".to_string()))
        }

        async fn get_files(&self) -> Vec<BackendFileInfo> {
            (0..self.file_count)
                .map(|idx| BackendFileInfo {
                    name: format!("video-{idx}.mkv"),
                    length: 100,
                })
                .collect()
        }

        async fn get_file_path(&self, _file_idx: usize) -> Option<String> {
            None
        }

        async fn prepare_file_for_streaming(&self, _file_idx: usize) -> EngineResult<()> {
            Ok(())
        }

        async fn clear_file_streaming(&self, _file_idx: usize) -> EngineResult<()> {
            self.counters
                .clear_file_streaming
                .fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn wait_for_piece_ready(
            &self,
            _file_idx: usize,
            _offset: u64,
            _timeout: Duration,
            _intent: crate::backend::priorities::PlaybackIntent,
        ) -> EngineResult<PieceReadiness> {
            Ok(PieceReadiness {
                ready: true,
                piece: 0,
                ready_pieces: 1,
                target_pieces: 1,
                elapsed_ms: 0,
                peers: 0,
                download_rate: 0,
                reason: "fake".to_string(),
            })
        }
    }

    impl TorrentBackend for FakeBackend {
        type Handle = FakeHandle;

        fn add_torrent(
            &self,
            source: TorrentSource,
            trackers: Vec<String>,
        ) -> impl std::future::Future<Output = EngineResult<Self::Handle>> + Send {
            self.add_torrent(source, trackers)
        }

        fn get_torrent(
            &self,
            info_hash: &str,
        ) -> impl std::future::Future<Output = Option<Self::Handle>> + Send {
            self.get_torrent(info_hash)
        }

        fn remove_torrent(
            &self,
            info_hash: &str,
        ) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.remove_torrent(info_hash)
        }

        fn list_torrents(&self) -> impl std::future::Future<Output = Vec<String>> + Send {
            self.list_torrents()
        }

        fn memory_diagnostics(
            &self,
        ) -> impl std::future::Future<Output = BackendMemoryDiagnostics> + Send {
            self.memory_diagnostics()
        }
    }

    impl TorrentHandle for FakeHandle {
        fn info_hash(&self) -> String {
            FakeHandle::info_hash(self)
        }

        fn stats(&self) -> impl std::future::Future<Output = EngineStats> + Send {
            self.stats()
        }

        fn add_trackers(
            &self,
            trackers: Vec<String>,
        ) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.add_trackers(trackers)
        }

        fn resume_torrent(&self) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.resume_torrent()
        }

        fn pause_torrent(&self) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.pause_torrent()
        }

        fn keep_file_downloading(
            &self,
            file_idx: usize,
        ) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.keep_file_downloading(file_idx)
        }

        fn reconcile_file_priorities(
            &self,
            plan: TorrentFilePriorityPlan,
        ) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.reconcile_file_priorities(plan)
        }

        fn get_file_reader(
            &self,
            file_idx: usize,
            start_offset: u64,
            priority: u8,
            bitrate: Option<u64>,
            intent: crate::backend::priorities::PlaybackIntent,
        ) -> impl std::future::Future<Output = EngineResult<Box<dyn FileStreamTrait>>> + Send
        {
            self.get_file_reader(file_idx, start_offset, priority, bitrate, intent)
        }

        fn get_files(&self) -> impl std::future::Future<Output = Vec<BackendFileInfo>> + Send {
            self.get_files()
        }

        fn get_file_path(
            &self,
            file_idx: usize,
        ) -> impl std::future::Future<Output = Option<String>> + Send {
            self.get_file_path(file_idx)
        }

        fn prepare_file_for_streaming(
            &self,
            file_idx: usize,
        ) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.prepare_file_for_streaming(file_idx)
        }

        fn clear_file_streaming(
            &self,
            file_idx: usize,
        ) -> impl std::future::Future<Output = EngineResult<()>> + Send {
            self.clear_file_streaming(file_idx)
        }

        fn wait_for_piece_ready(
            &self,
            file_idx: usize,
            offset: u64,
            timeout: Duration,
            intent: crate::backend::priorities::PlaybackIntent,
        ) -> impl std::future::Future<Output = EngineResult<PieceReadiness>> + Send {
            self.wait_for_piece_ready(file_idx, offset, timeout, intent)
        }
    }

    fn test_enginefs() -> (BackendEngineFS<FakeBackend>, Arc<FakeCounters>) {
        test_enginefs_with_file_count(1)
    }

    fn test_enginefs_with_file_count(
        file_count: usize,
    ) -> (BackendEngineFS<FakeBackend>, Arc<FakeCounters>) {
        let counters = Arc::new(FakeCounters::default());
        let handle = FakeHandle {
            info_hash: TEST_HASH.to_string(),
            counters: Arc::clone(&counters),
            file_count,
        };
        let mut restored = HashMap::new();
        restored.insert(TEST_HASH.to_string(), handle.clone());
        let root = std::env::temp_dir().join("enginefs-hls-lease-tests");
        let enginefs = BackendEngineFS::new_with_backend(
            FakeBackend { handle },
            restored,
            root.join("cache"),
            root.join("downloads"),
        );
        (enginefs, counters)
    }

    #[tokio::test]
    async fn refresh_existing_hls_playback_does_not_create_lease() {
        let (enginefs, counters) = test_enginefs();

        let refreshed = enginefs
            .refresh_existing_hls_playback(TEST_HASH, 0, "stats-json")
            .await;

        assert!(!refreshed);
        assert_eq!(counters.keep_file_downloading.load(Ordering::SeqCst), 0);
        assert!(
            enginefs
                .stream_activity_snapshot()
                .await
                .active_playback_leases
                .is_empty()
        );
    }

    #[tokio::test]
    async fn refresh_hls_playback_creates_lease_and_keeps_file_wanted() {
        let (enginefs, counters) = test_enginefs();

        enginefs.refresh_hls_playback(TEST_HASH, 0, "test").await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert_eq!(snapshot.active_playback_leases.len(), 1);
        assert_eq!(counters.keep_file_downloading.load(Ordering::SeqCst), 1);
        assert_eq!(counters.resume_torrent.load(Ordering::SeqCst), 1);
        assert_eq!(snapshot.active_file.map(|active| active.file_idx), Some(0));
    }

    #[tokio::test]
    async fn multi_file_selects_only_requested_file() {
        let (enginefs, counters) = test_enginefs_with_file_count(3);

        enginefs.on_stream_start(TEST_HASH, 1).await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 1);
        assert_eq!(*counters.last_active_file.lock().unwrap(), Some(1));
        assert_eq!(counters.keep_file_downloading.load(Ordering::SeqCst), 0);
        assert_eq!(counters.reconcile_file_priorities.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn multi_file_latest_request_wins() {
        let (enginefs, counters) = test_enginefs_with_file_count(3);

        enginefs.on_stream_start(TEST_HASH, 1).await;
        enginefs.on_stream_start(TEST_HASH, 2).await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 2);
        assert_eq!(*counters.last_active_file.lock().unwrap(), Some(2));
        assert!(
            snapshot
                .active_file_streams
                .iter()
                .all(|stream| stream.file_idx == 2)
        );
        assert_eq!(counters.reconcile_file_priorities.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn hls_lease_switch_removes_sibling_lease() {
        let (enginefs, _counters) = test_enginefs_with_file_count(3);

        enginefs.refresh_hls_playback(TEST_HASH, 1, "test").await;
        enginefs.refresh_hls_playback(TEST_HASH, 2, "test").await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert_eq!(snapshot.active_playback_leases.len(), 1);
        assert_eq!(snapshot.active_playback_leases[0].file_idx, 2);
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 2);
    }

    #[tokio::test]
    async fn stats_cannot_switch_active_multifile_file() {
        let (enginefs, _counters) = test_enginefs_with_file_count(3);

        enginefs.refresh_hls_playback(TEST_HASH, 1, "test").await;
        let refreshed = enginefs
            .refresh_existing_hls_playback(TEST_HASH, 2, "stats-json")
            .await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert!(!refreshed);
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 1);
        assert_eq!(snapshot.active_playback_leases.len(), 1);
        assert_eq!(snapshot.active_playback_leases[0].file_idx, 1);
    }

    #[tokio::test]
    async fn stats_refreshes_current_multifile_file() {
        let (enginefs, _counters) = test_enginefs_with_file_count(3);

        enginefs.refresh_hls_playback(TEST_HASH, 1, "test").await;
        let refreshed = enginefs
            .refresh_existing_hls_playback(TEST_HASH, 1, "stats-json")
            .await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert!(refreshed);
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 1);
        assert_eq!(snapshot.active_playback_leases.len(), 1);
        assert_eq!(snapshot.active_playback_leases[0].file_idx, 1);
    }

    #[tokio::test]
    async fn old_cleanup_cannot_clear_newer_multifile_active_file() {
        let (enginefs, counters) = test_enginefs_with_file_count(3);

        enginefs.refresh_hls_playback(TEST_HASH, 1, "test").await;
        enginefs
            .schedule_file_cleanup(TEST_HASH.to_string(), 1)
            .await;
        enginefs.refresh_hls_playback(TEST_HASH, 2, "test").await;
        tokio::time::sleep(Duration::from_secs(6)).await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 2);
        assert_eq!(*counters.last_active_file.lock().unwrap(), Some(2));
        assert_eq!(counters.clear_file_streaming.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn paused_torrent_resumes_for_requested_multifile_file() {
        let (enginefs, counters) = test_enginefs_with_file_count(3);
        {
            let engine = enginefs.get_engine(TEST_HASH).await.unwrap();
            engine.idle_paused.store(true, Ordering::Relaxed);
        }

        enginefs.on_stream_start(TEST_HASH, 2).await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert_eq!(snapshot.active_multifile_selections.len(), 1);
        assert_eq!(snapshot.active_multifile_selections[0].file_idx, 2);
        assert_eq!(*counters.last_active_file.lock().unwrap(), Some(2));
        assert!(
            counters.resume_torrent.load(Ordering::SeqCst) > 0,
            "request should resume an idle-paused torrent"
        );
    }

    #[tokio::test]
    async fn idle_pause_skips_active_multifile_selection() {
        let (enginefs, counters) = test_enginefs_with_file_count(3);
        enginefs.seeding_enabled.store(false, Ordering::Relaxed);

        enginefs.on_stream_start(TEST_HASH, 1).await;
        {
            let mut state = enginefs.stream_state.write().await;
            state.active_streams.clear();
            state.active_file_streams.clear();
        }
        enginefs
            .schedule_torrent_pause_after(TEST_HASH.to_string(), Duration::from_millis(10))
            .await
            .unwrap();

        assert_eq!(counters.pause_torrent.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn idle_pause_runs_when_no_activity_remains() {
        let (enginefs, counters) = test_enginefs_with_file_count(3);
        enginefs.seeding_enabled.store(false, Ordering::Relaxed);

        enginefs
            .schedule_torrent_pause_after(TEST_HASH.to_string(), Duration::from_millis(10))
            .await
            .unwrap();

        assert_eq!(counters.pause_torrent.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn idle_pause_skips_torrent_awaiting_metadata() {
        let (enginefs, counters) = test_enginefs_with_file_count(0);
        enginefs.seeding_enabled.store(false, Ordering::Relaxed);

        enginefs
            .schedule_torrent_pause_after(TEST_HASH.to_string(), Duration::from_millis(10))
            .await
            .unwrap();

        assert_eq!(counters.pause_torrent.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn single_file_bypasses_multifile_selector() {
        let (enginefs, counters) = test_enginefs();

        enginefs.on_stream_start(TEST_HASH, 0).await;

        let snapshot = enginefs.stream_activity_snapshot().await;
        assert!(snapshot.active_multifile_selections.is_empty());
        assert_eq!(counters.reconcile_file_priorities.load(Ordering::SeqCst), 0);
        assert_eq!(counters.keep_file_downloading.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn active_hls_lease_prevents_delayed_cleanup() {
        let (enginefs, counters) = test_enginefs();

        enginefs.refresh_hls_playback(TEST_HASH, 0, "test").await;
        let cleanup = enginefs
            .schedule_file_cleanup_after(TEST_HASH.to_string(), 0, Duration::from_millis(10))
            .await
            .expect("cleanup task");
        cleanup.await.expect("cleanup task completed");

        assert_eq!(counters.clear_file_streaming.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn expired_hls_lease_allows_delayed_cleanup() {
        let (enginefs, counters) = test_enginefs();

        enginefs.refresh_hls_playback(TEST_HASH, 0, "test").await;
        {
            let mut state = enginefs.stream_state.write().await;
            state
                .active_playback_leases
                .get_mut(&(TEST_HASH.to_string(), 0))
                .unwrap()
                .expires_at_secs = now_secs();
        }
        let cleanup = enginefs
            .schedule_file_cleanup_after(TEST_HASH.to_string(), 0, Duration::from_millis(10))
            .await
            .expect("cleanup task");
        cleanup.await.expect("cleanup task completed");

        assert_eq!(counters.clear_file_streaming.load(Ordering::SeqCst), 1);
    }
}
