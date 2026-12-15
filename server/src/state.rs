use crate::routes::system::ServerSettings;
use enginefs::EngineFS;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::RwLock;

use crate::local_addon::LocalIndex;

/// Peer socket address of the current request, when the transport
/// provided one (`into_make_service_with_connect_info`).
///
/// Unlike axum's `ConnectInfo` extractor this never rejects: routers
/// served without connect-info (in-process dispatch, plain
/// `axum::serve` in tests) yield `None`, and local-only handlers fail
/// closed on `None` instead of returning a 500.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PeerAddr(pub Option<SocketAddr>);

impl<S> axum::extract::FromRequestParts<S> for PeerAddr
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> impl std::future::Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(Ok(Self(
            parts
                .extensions
                .get::<axum::extract::ConnectInfo<SocketAddr>>()
                .map(|connect_info| connect_info.0),
        )))
    }
}

/// Shared server state passed to Axum route handlers.
#[derive(Clone)]
pub struct AppState {
    /// Primary memory-backed torrent engine.
    pub engine: Arc<EngineFS>,
    /// Secondary (optionally disk-backed) torrent engine for downloads and streams.
    pub download_engine: Arc<EngineFS>,
    /// Whether `download_engine` uses disk-backed storage.
    pub download_engine_disk_backed: bool,
    /// Active server settings protected by an async `RwLock`.
    pub settings: Arc<RwLock<ServerSettings>>,
    /// Path to the persisted `settings.json` file.
    pub settings_path: PathBuf,
    /// Server configuration directory.
    pub config_dir: PathBuf,
    /// Server log directory.
    pub log_dir: PathBuf,
    /// Base HTTP URL of the running server.
    pub base_url: String,
    /// Bound socket address of the HTTP server.
    pub http_addr: SocketAddr,
    /// Whether update installation may exit the process.
    pub update_install_exit_enabled: bool,
    /// Self-update manager.
    pub updater: Arc<crate::updater::UpdateManager>,
    /// Local media file indexer.
    pub local_index: LocalIndex,
    /// Active archive extraction sessions keyed by ID.
    pub archive_cache: Arc<dashmap::DashMap<String, crate::archives::ArchiveSession>>,
    /// Discovered SSDP/DLNA casting devices.
    pub devices: Arc<RwLock<Vec<crate::ssdp::Device>>>,
    /// Serializes whole settings updates (snapshot → patch → save →
    /// apply/rollback) so overlapping failed updates cannot roll a
    /// rejected patch back over a newer one. Also shared with
    /// `TrackerStorageBridge` (the server wiring swaps in the same
    /// lock) so tracker saves cannot overwrite an accepted update
    /// with the pre-update snapshot. Lock order: update → save.
    pub settings_update_lock: Arc<tokio::sync::Mutex<()>>,
    /// Serializes `save_settings` snapshot + file write so an older
    /// snapshot can never overwrite a newer one on disk. Always acquired
    /// after `settings_update_lock` when both are held.
    pub settings_save_lock: Arc<tokio::sync::Mutex<()>>,
    /// Shared outbound HTTP client.
    pub http_client: reqwest::Client,
    /// HTTP client configured to accept invalid TLS certs for proxy routes.
    pub proxy_http_client: reqwest::Client,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("base_url", &self.base_url)
            .field("http_addr", &self.http_addr)
            .field(
                "download_engine_disk_backed",
                &self.download_engine_disk_backed,
            )
            .finish_non_exhaustive()
    }
}

static SETTINGS_WRITE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Mode for a new settings temp file (Unix): never looser than `0600`
/// (the file can contain `bt_proxy_password`), and stricter existing
/// destination permissions (e.g. `0400`) are preserved.
#[cfg(unix)]
async fn settings_temp_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    match tokio::fs::metadata(path).await {
        Ok(metadata) => metadata.permissions().mode() & 0o600,
        Err(_) => 0o600,
    }
}

/// Write `contents` to `path` atomically: fully write a unique sibling temp
/// file (created `0600` on Unix — see [`settings_temp_mode`] — so the
/// rename never loosens a restrictive destination), then rename it over
/// the destination. Readers (including a racing second writer) only ever
/// observe a complete previous or next file, never a truncated/interleaved one.
async fn write_settings_atomic(path: &Path, contents: &str) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;

    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let sequence = SETTINGS_WRITE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = path.with_extension(format!("json.tmp-{}-{sequence}", std::process::id()));

    let write_result = async {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            options.mode(settings_temp_mode(path).await);
        }
        let mut file = options.open(&temp_path).await?;
        file.write_all(contents.as_bytes()).await?;
        file.flush().await?;
        // Durable before the rename commits it: a crash after rename
        // must not resurrect a zero-filled destination. A failure here
        // is still pre-commit, so the caller may safely roll back.
        file.sync_all().await?;
        Ok::<(), std::io::Error>(())
    }
    .await;
    if let Err(err) = write_result {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return Err(err.into());
    }

    match tokio::fs::rename(&temp_path, path).await {
        Ok(()) => {
            // The rename has committed the new contents; syncing the
            // parent directory only hardens crash durability of the
            // rename itself. A failure here must NOT surface as an
            // error — callers treat Err as "destination unchanged" and
            // would roll in-memory state back past the committed write.
            #[cfg(unix)]
            if let Some(parent) = path.parent()
                && let Ok(dir) = tokio::fs::File::open(parent).await
                && let Err(err) = dir.sync_all().await
            {
                tracing::warn!(
                    "settings: parent directory sync after rename failed for {}: {err}",
                    path.display()
                );
            }
            Ok(())
        }
        Err(err) => {
            let _ = tokio::fs::remove_file(&temp_path).await;
            Err(err.into())
        }
    }
}

impl AppState {
    /// `EngineFS` that owns stream/HLS torrents: the disk-backed download engine when
    /// available, otherwise the memory-only engine. Mirrors the selection in
    /// `routes::stream` so HLS playback and the `/stream` loopback share one torrent
    /// instead of spinning up a redundant memory-only copy that never evicts pieces.
    pub fn stream_engine(&self) -> Arc<EngineFS> {
        if self.download_engine_disk_backed {
            Arc::clone(&self.download_engine)
        } else {
            Arc::clone(&self.engine)
        }
    }

    /// Creates a new [`AppState`] using `config_dir/logs` for logs.
    pub fn new(engine: Arc<EngineFS>, settings: ServerSettings, config_dir: PathBuf) -> Self {
        let log_dir = config_dir.join("logs");
        Self::new_with_shared_settings_and_log_dir(
            engine,
            Arc::new(RwLock::new(settings)),
            config_dir,
            log_dir,
        )
    }

    /// Creates a new [`AppState`] with externally shared settings.
    pub fn new_with_shared_settings(
        engine: Arc<EngineFS>,
        settings: Arc<RwLock<ServerSettings>>,
        config_dir: PathBuf,
    ) -> Self {
        let log_dir = config_dir.join("logs");
        Self::new_with_shared_settings_and_log_dir(engine, settings, config_dir, log_dir)
    }

    /// Creates a new [`AppState`] with explicit `settings` and `log_dir`.
    pub fn new_with_shared_settings_and_log_dir(
        engine: Arc<EngineFS>,
        settings: Arc<RwLock<ServerSettings>>,
        config_dir: PathBuf,
        log_dir: PathBuf,
    ) -> Self {
        Self::new_with_shared_settings_log_dir_and_download_engine(
            Arc::clone(&engine),
            engine,
            false,
            settings,
            config_dir,
            log_dir,
        )
    }

    /// Creates a new [`AppState`] with separate streaming and download engines.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Constructor mirrors distinct boolean feature flags"
    )]
    pub fn new_with_shared_settings_log_dir_and_download_engine(
        engine: Arc<EngineFS>,
        download_engine: Arc<EngineFS>,
        download_engine_disk_backed: bool,
        settings: Arc<RwLock<ServerSettings>>,
        config_dir: PathBuf,
        log_dir: PathBuf,
    ) -> Self {
        let settings_path = config_dir.join("settings.json");
        let updater = Arc::new(crate::updater::UpdateManager::new(&config_dir));
        let http_client = reqwest::Client::builder()
            .pool_idle_timeout(Some(std::time::Duration::from_secs(90)))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let proxy_http_client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .pool_idle_timeout(Some(std::time::Duration::from_secs(90)))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            engine,
            download_engine,
            download_engine_disk_backed,
            settings,
            settings_path,
            config_dir,
            log_dir,
            base_url: "http://127.0.0.1:11470".to_string(),
            http_addr: SocketAddr::from(([127, 0, 0, 1], 11470)),
            update_install_exit_enabled: true,
            updater,
            local_index: LocalIndex::new(),
            archive_cache: Arc::new(dashmap::DashMap::new()),
            devices: Arc::new(RwLock::new(Vec::new())),
            settings_update_lock: Arc::new(tokio::sync::Mutex::new(())),
            settings_save_lock: Arc::new(tokio::sync::Mutex::new(())),
            http_client,
            proxy_http_client,
        }
    }

    /// Removes expired archive extraction sessions and deletes temporary files.
    pub fn prune_expired_archive_sessions(&self) {
        let now = std::time::Instant::now();
        let ttl = std::time::Duration::from_hours(2);
        self.archive_cache.retain(|_key, session| {
            if now.duration_since(session.last_accessed) > ttl {
                if session.is_temp {
                    let path = session.path.clone();
                    tokio::spawn(async move {
                        let _ = tokio::fs::remove_file(path).await;
                    });
                }
                false
            } else {
                true
            }
        });
    }

    /// Returns `true` if any archive session was accessed within the last 15 minutes.
    pub fn has_active_archive_sessions(&self) -> bool {
        let now = std::time::Instant::now();
        let active_window = std::time::Duration::from_mins(15);
        self.archive_cache
            .iter()
            .any(|entry| now.duration_since(entry.value().last_accessed) < active_window)
    }

    /// Builds an `AppState` over a real (empty) memory-backed engine rooted
    /// at `engine_root`, for handler-level tests that need a state without
    /// booting the whole server.
    #[cfg(test)]
    pub(crate) async fn test_app_state(
        engine_root: PathBuf,
        settings: ServerSettings,
        config_dir: PathBuf,
    ) -> Self {
        let engine = Arc::new(
            EngineFS::new(engine_root, enginefs::backend::BackendConfig::default())
                .await
                .expect("test engine"),
        );
        Self::new(engine, settings, config_dir)
    }

    /// Persists the given candidate [`ServerSettings`] to `settings.json`
    /// without touching the live settings, so a failed write leaves the
    /// in-memory state (and anything GETs can observe) unchanged.
    ///
    /// # Errors
    ///
    /// Returns an error if serialization or file I/O fails.
    pub async fn save_settings(&self, settings: &ServerSettings) -> anyhow::Result<()> {
        // Serialize + write under the save lock (acquired after the
        // update lock everywhere) so a newer candidate cannot be
        // overwritten on disk by an older snapshot landing afterwards.
        let _save_guard = self.settings_save_lock.lock().await;
        let json = serde_json::to_string_pretty(settings)?;

        write_settings_atomic(&self.settings_path, &json).await?;
        tracing::info!(
            file = %self.settings_path.file_name().map_or_else(|| "<root>".to_owned(), |name| name.to_string_lossy().into_owned()),
            "Settings saved"
        );
        Ok(())
    }

    /// Loads persisted settings from `config_dir/settings.json`, falling back to `defaults`.
    pub fn load_settings(
        config_dir: &std::path::Path,
        defaults: &ServerSettings,
    ) -> ServerSettings {
        let settings_path = config_dir.join("settings.json");
        let settings_name = settings_path.file_name().map_or_else(
            || "<root>".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );

        if !settings_path.exists() {
            tracing::info!("Using default settings (no {settings_name} yet)");
            return defaults.clone();
        }
        let content = match std::fs::read_to_string(&settings_path) {
            Ok(content) => content,
            Err(error) => {
                tracing::error!(file = %settings_name, error = %error, "failed to read settings file; using defaults");
                return defaults.clone();
            }
        };
        let mut settings = match serde_json::from_str::<ServerSettings>(&content) {
            Ok(settings) => settings,
            Err(error) => {
                tracing::error!(file = %settings_name, error = %error, "settings file is corrupt; using defaults instead of the saved configuration");
                return defaults.clone();
            }
        };
        tracing::info!(file = %settings_name, "Loaded settings");
        // Ensure the cache_root in the loaded settings matches what we expect from runtime?
        // Or do we respect the file?
        // User might have customized it in the file.
        // If it's the default value (empty or old default), maybe update it?
        // For now, let's respect the file, but if missing/empty, use our runtime defaults.
        if settings.cache_root.is_empty() {
            settings.cache_root.clone_from(&defaults.cache_root);
        }
        if settings.bt_max_connections == 0
            || settings.bt_max_connections >= enginefs::backend::LEGACY_UNLIMITED_BT_MAX_CONNECTIONS
        {
            tracing::info!(
                previous_bt_max_connections = settings.bt_max_connections,
                normalized_bt_max_connections = enginefs::backend::DEFAULT_BT_MAX_CONNECTIONS,
                "Normalizing legacy torrent connection setting for multi-client stability"
            );
            settings.bt_max_connections = enginefs::backend::DEFAULT_BT_MAX_CONNECTIONS;
        }
        settings
    }
}

/// Wrapper for `TrackerStorage` that bridges sync trait with async `AppState`
/// This is created before `EngineFS` and passed to it for tracker persistence
pub(crate) struct TrackerStorageBridge {
    settings: Arc<RwLock<ServerSettings>>,
    settings_path: PathBuf,
    /// The same lock `update_settings` holds across its whole
    /// snapshot → save → publish transaction, so a tracker refresh
    /// cannot snapshot the pre-update settings and persist them over
    /// an accepted update (which would silently revert on restart).
    settings_update_lock: Arc<tokio::sync::Mutex<()>>,
}

impl TrackerStorageBridge {
    pub(crate) fn new(
        settings: Arc<RwLock<ServerSettings>>,
        settings_path: PathBuf,
        settings_update_lock: Arc<tokio::sync::Mutex<()>>,
    ) -> Self {
        Self {
            settings,
            settings_path,
            settings_update_lock,
        }
    }
}

impl enginefs::TrackerStorage for TrackerStorageBridge {
    fn get_cached_trackers(&self) -> Vec<String> {
        // Use blocking_read for sync access from async context
        // This is safe because we're only reading small data
        let handle = tokio::runtime::Handle::try_current();
        match handle {
            Ok(h) => {
                // We're in an async context, use block_in_place
                tokio::task::block_in_place(|| {
                    h.block_on(async {
                        let settings = self.settings.read().await;
                        settings.cached_trackers.clone()
                    })
                })
            }
            Err(_) => {
                // Not in async context, shouldn't happen but return empty
                Vec::new()
            }
        }
    }

    fn get_last_updated(&self) -> i64 {
        let handle = tokio::runtime::Handle::try_current();
        match handle {
            Ok(h) => tokio::task::block_in_place(|| {
                h.block_on(async {
                    let settings = self.settings.read().await;
                    settings.trackers_last_updated
                })
            }),
            Err(_) => 0,
        }
    }

    fn get_source_url(&self) -> String {
        let handle = tokio::runtime::Handle::try_current();
        match handle {
            Ok(h) => tokio::task::block_in_place(|| {
                h.block_on(async {
                    let settings = self.settings.read().await;
                    settings.trackers_source_url.clone()
                })
            }),
            Err(_) => crate::routes::system::default_trackers_url(),
        }
    }

    fn save_trackers(&self, trackers: Vec<String>, timestamp: i64) {
        let settings = Arc::clone(&self.settings);
        let settings_path = self.settings_path.clone();
        let settings_update_lock = Arc::clone(&self.settings_update_lock);

        // Spawn async task to update and save
        tokio::spawn(async move {
            // Share the settings route's transaction lock: hold it
            // across snapshot, file write, and the in-memory update so
            // this writer serializes with `update_settings` instead of
            // racing its save-then-publish window with a stale snapshot.
            let _update_guard = settings_update_lock.lock().await;
            let mut guard = settings.write().await;
            guard.cached_trackers = trackers;
            guard.trackers_last_updated = timestamp;
            let json = match serde_json::to_string_pretty(&*guard) {
                Ok(j) => j,
                Err(e) => {
                    tracing::error!("Failed to serialize settings: {}", e);
                    return;
                }
            };

            // Same atomic write as `save_settings`: this callback races the
            // settings route as a second writer of the same file, and a torn
            // write would make the next load silently fall back to defaults.
            // The write guard stays held across the write (mirroring
            // `save_settings` holding its read guard) so this snapshot
            // cannot land on disk after a newer settings snapshot.
            match write_settings_atomic(&settings_path, &json).await {
                Ok(()) => tracing::debug!("Saved cached trackers to settings"),
                Err(e) => {
                    tracing::error!("Failed to save settings after tracker update: {}", e);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

    #[tokio::test]
    async fn atomic_write_produces_complete_file_without_temp_leftovers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested/settings.json");

        write_settings_atomic(&path, "{\"version\":1}")
            .await
            .expect("atomic write");
        assert_eq!(
            tokio::fs::read_to_string(&path).await.expect("read back"),
            "{\"version\":1}"
        );

        let mut entries = Vec::new();
        let mut read_dir = tokio::fs::read_dir(dir.path().join("nested"))
            .await
            .expect("read dir");
        while let Some(entry) = read_dir.next_entry().await.expect("dir entry") {
            entries.push(entry.file_name().to_string_lossy().into_owned());
        }
        entries.sort();
        assert_eq!(entries, ["settings.json"], "no temp files left behind");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tracker_save_waits_for_the_settings_update_lock() {
        use enginefs::TrackerStorage as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        let settings = Arc::new(RwLock::new(ServerSettings::default()));
        write_settings_atomic(
            &path,
            &serde_json::to_string_pretty(&*settings.read().await).expect("seed serializes"),
        )
        .await
        .expect("seed write");

        let update_lock = Arc::new(tokio::sync::Mutex::new(()));
        let bridge = TrackerStorageBridge::new(
            Arc::clone(&settings),
            path.clone(),
            Arc::clone(&update_lock),
        );
        // Hold the lock the way `update_settings` does across its
        // snapshot → save → publish window: the tracker writer must
        // not snapshot the pre-update settings and overwrite the file.
        let held = update_lock.lock().await;
        bridge.save_trackers(vec!["udp://tracker.example".to_owned()], 42);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let on_disk: ServerSettings =
            serde_json::from_str(&tokio::fs::read_to_string(&path).await.expect("read back"))
                .expect("seed parses");
        assert!(
            on_disk.cached_trackers.is_empty(),
            "tracker save must wait for the settings transaction"
        );

        drop(held);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let on_disk: ServerSettings =
                serde_json::from_str(&tokio::fs::read_to_string(&path).await.expect("read back"))
                    .expect("saved settings parse");
            if on_disk.cached_trackers == ["udp://tracker.example"] {
                assert_eq!(on_disk.trackers_last_updated, 42);
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "tracker save never landed after the lock was released"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_atomic_writers_never_tear_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        let payload_a = format!("{{\"a\":\"{}\"}}", "a".repeat(200_000));
        let payload_b = format!("{{\"b\":\"{}\"}}", "b".repeat(200_000));
        write_settings_atomic(&path, &payload_a)
            .await
            .expect("seed write");

        let done = Arc::new(AtomicBool::new(false));
        let reader_path = path.clone();
        let reader_done = Arc::clone(&done);
        let first_payload = payload_a.clone();
        let second_payload = payload_b.clone();
        let reader = tokio::spawn(async move {
            while !reader_done.load(AtomicOrdering::Relaxed) {
                if let Ok(content) = tokio::fs::read_to_string(&reader_path).await {
                    assert!(
                        content == first_payload || content == second_payload,
                        "reader observed a torn settings file ({} bytes)",
                        content.len()
                    );
                }
            }
        });

        let mut writers = Vec::new();
        for payload in [payload_a.clone(), payload_b.clone()] {
            let writer_path = path.clone();
            writers.push(tokio::spawn(async move {
                for _ in 0..25 {
                    write_settings_atomic(&writer_path, &payload)
                        .await
                        .expect("concurrent write");
                }
            }));
        }
        for writer in writers {
            writer.await.expect("writer task");
        }
        done.store(true, AtomicOrdering::Relaxed);
        reader.await.expect("reader task");

        let final_content = tokio::fs::read_to_string(&path).await.expect("final read");
        assert!(
            final_content == payload_a || final_content == payload_b,
            "final file is one complete payload"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn atomic_write_preserves_restrictive_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");

        // A brand-new settings file is created owner-only.
        write_settings_atomic(&path, "{\"v\":1}")
            .await
            .expect("first write");
        let mode = tokio::fs::metadata(&path)
            .await
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "new settings file must be 0600");

        // Replacing an existing 0600 file keeps 0600 (the rename must not
        // loosen it to the temp file's umask default), and a stricter
        // destination stays stricter.
        std::fs::write(&path, "seed").expect("seed");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .expect("chmod 0600");
        write_settings_atomic(&path, "{\"v\":2}")
            .await
            .expect("second write");
        let mode = tokio::fs::metadata(&path)
            .await
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "existing 0600 must survive the rename");

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400))
            .expect("chmod 0400");
        write_settings_atomic(&path, "{\"v\":3}")
            .await
            .expect("third write");
        let mode = tokio::fs::metadata(&path)
            .await
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o400,
            "stricter existing permissions must be preserved"
        );
    }

    #[test]
    fn load_settings_corrupt_file_falls_back_to_defaults() {
        // Characterization: unparsable settings.json is ignored wholesale
        // and the runtime defaults win. (A pin, not an endorsement: a torn
        // write used to be able to trigger this silently — atomic writes
        // above are what prevent reaching this path in practice.)
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("settings.json"), "{not json").expect("seed corrupt");

        let defaults = ServerSettings {
            cache_root: "/defaults/cache".to_owned(),
            ..ServerSettings::default()
        };
        let loaded = AppState::load_settings(dir.path(), &defaults);
        assert_eq!(loaded.cache_root, defaults.cache_root);
        assert_eq!(loaded.bt_max_connections, defaults.bt_max_connections);
    }

    #[test]
    fn load_settings_reads_valid_file_and_repairs_empty_cache_root() {
        let dir = tempfile::tempdir().expect("tempdir");
        let stored = ServerSettings {
            cache_root: String::new(),
            bt_max_connections: 50,
            ..ServerSettings::default()
        };
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::to_string_pretty(&stored).expect("serialize"),
        )
        .expect("seed valid");

        let defaults = ServerSettings {
            cache_root: "/defaults/cache".to_owned(),
            ..ServerSettings::default()
        };
        let loaded = AppState::load_settings(dir.path(), &defaults);
        assert_eq!(loaded.bt_max_connections, 50, "stored value wins");
        assert_eq!(
            loaded.cache_root, defaults.cache_root,
            "empty cache root is repaired from defaults"
        );
    }
}
