use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info, warn};

use crate::tracker_prober::TrackerProber;

const DEFAULT_TRACKERS_URL: &str =
    "https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt";
const REFRESH_INTERVAL: Duration = Duration::from_hours(24); // 24 hours
const REFRESH_CHECK_INTERVAL: Duration = Duration::from_secs(3600); // Check every hour

/// Outcome of a tracker refresh operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrackerRefreshOutcome {
    /// A non-empty tracker list was fetched, ranked, persisted (when storage is
    /// configured), and installed into memory.
    Updated,
    /// The upstream response contained no usable tracker entries, so the
    /// previously cached list was preserved unchanged.
    KeptExisting,
}

/// Trait for tracker persistence (implemented by `AppState` or similar).
/// This allows `enginefs` to persist trackers without depending on the `server` crate.
pub trait TrackerStorage: Send + Sync {
    /// Get cached trackers from settings
    fn get_cached_trackers(&self) -> Vec<String>;
    /// Get Unix timestamp when trackers were last updated
    fn get_last_updated(&self) -> i64;
    /// Get the URL to fetch tracker list from
    fn get_source_url(&self) -> String;
    /// Save trackers and timestamp to persistent storage, completing only after
    /// the write has succeeded or failed.
    fn save_trackers(
        &self,
        trackers: Vec<String>,
        timestamp: i64,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + '_>>;
}

/// Manages periodic fetching, caching, and refreshing of torrent tracker URLs.
#[derive(Clone)]
pub struct TrackerManager {
    trackers: Arc<RwLock<Vec<String>>>,
    storage: Option<Arc<dyn TrackerStorage>>,
    /// Serializes fetch → rank → persist → publish across overlapping refreshes
    /// so an older fetch cannot overwrite or acknowledge behind a newer one.
    refresh_lock: Arc<Mutex<()>>,
}

impl std::fmt::Debug for TrackerManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackerManager")
            .field("has_storage", &self.storage.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for TrackerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TrackerManager {
    /// Create a new `TrackerManager` without persistence (legacy behavior)
    pub fn new() -> Self {
        let instance = Self {
            trackers: Arc::new(RwLock::new(Vec::new())),
            storage: None,
            refresh_lock: Arc::new(Mutex::new(())),
        };

        // Initial fetch and periodic refresh
        let manager = instance.clone();
        tokio::spawn(async move {
            // Initial fetch
            if let Err(e) = manager
                .refresh_trackers_internal(DEFAULT_TRACKERS_URL)
                .await
            {
                warn!(error = %e, "Failed to fetch initial trackers");
            }

            let mut interval = tokio::time::interval_at(
                tokio::time::Instant::now() + REFRESH_CHECK_INTERVAL,
                REFRESH_CHECK_INTERVAL,
            );
            loop {
                interval.tick().await;
                if let Err(e) = manager
                    .refresh_trackers_internal(DEFAULT_TRACKERS_URL)
                    .await
                {
                    warn!(error = %e, "Failed to refresh trackers");
                }
            }
        });

        instance
    }

    /// Create a new `TrackerManager` with persistence support
    pub fn new_with_storage(storage: Arc<dyn TrackerStorage>) -> Self {
        let instance = Self {
            trackers: Arc::new(RwLock::new(Vec::new())),
            storage: Some(storage),
            refresh_lock: Arc::new(Mutex::new(())),
        };

        // Initial load from cache + periodic refresh
        let manager = instance.clone();
        tokio::spawn(async move {
            // Try to load from cache first
            manager.load_from_cache().await;

            // Check if refresh is needed
            if let Err(e) = manager.refresh_if_needed().await {
                warn!(error = %e, "Failed initial tracker refresh");
            }

            // Periodic check for refresh
            let mut interval = tokio::time::interval_at(
                tokio::time::Instant::now() + REFRESH_CHECK_INTERVAL,
                REFRESH_CHECK_INTERVAL,
            );
            loop {
                interval.tick().await;
                if let Err(e) = manager.refresh_if_needed().await {
                    warn!(error = %e, "Failed to refresh trackers");
                }
            }
        });

        instance
    }

    /// Load trackers from cache (settings)
    async fn load_from_cache(&self) {
        if let Some(ref storage) = self.storage {
            let cached = storage.get_cached_trackers();
            if !cached.is_empty() {
                info!(count = cached.len(), "Loaded cached trackers from settings");
                let mut guard = self.trackers.write().await;
                *guard = cached;
            }
        }
    }

    fn now_unix_secs() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .cast_signed()
    }

    /// Check if trackers need refresh (older than 24 hours) and refresh if needed
    async fn refresh_if_needed(&self) -> anyhow::Result<TrackerRefreshOutcome> {
        let Some(ref storage) = self.storage else {
            // No storage, just fetch
            return self.refresh_trackers_internal(DEFAULT_TRACKERS_URL).await;
        };

        let last_updated = storage.get_last_updated();
        let now = Self::now_unix_secs();

        let age_secs = now - last_updated;

        // Check if trackers are fresh (less than 24 hours old)
        if age_secs < REFRESH_INTERVAL.as_secs().cast_signed() {
            // Ensure we have trackers loaded
            let guard = self.trackers.read().await;
            if !guard.is_empty() {
                debug!(
                    age_hours = age_secs / 3600,
                    "Trackers still fresh, skipping refresh"
                );
                return Ok(TrackerRefreshOutcome::KeptExisting);
            }
            drop(guard);

            // Trackers empty, try to load from cache
            let cached = storage.get_cached_trackers();
            if !cached.is_empty() {
                let mut guard = self.trackers.write().await;
                *guard = cached;
                return Ok(TrackerRefreshOutcome::KeptExisting);
            }
        }

        self.fetch_and_persist(storage, now).await
    }

    /// Fetch, rank, persist, and publish trackers unconditionally.
    async fn fetch_and_persist(
        &self,
        storage: &Arc<dyn TrackerStorage>,
        now: i64,
    ) -> anyhow::Result<TrackerRefreshOutcome> {
        let _refresh_guard = self.refresh_lock.lock().await;
        let source_url = storage.get_source_url();
        let log_source = url::Url::parse(&source_url).map_or_else(
            |_| "<invalid-url>".to_owned(),
            |parsed| parsed.origin().ascii_serialization(),
        );
        info!(origin = %log_source, "Fetching and ranking trackers");

        let raw_trackers = self.fetch_trackers(&source_url).await?;
        if raw_trackers.is_empty() {
            warn!("Fetched empty tracker list; keeping existing cache");
            return Ok(TrackerRefreshOutcome::KeptExisting);
        }

        debug!(
            count = raw_trackers.len(),
            "Fetched raw trackers, ranking by RTT"
        );

        // Rank trackers by RTT
        let ranked = TrackerProber::rank_trackers(raw_trackers).await;

        // Filter out unreachable trackers (those with max duration from failed probes)
        // Keep top 20 fastest trackers
        let top_trackers: Vec<String> = ranked.into_iter().take(20).collect();

        info!(count = top_trackers.len(), "Ranked and cached top trackers");

        // Persist before publishing to memory so callers only see success once
        // the new list is durably stored and won't revert after a restart.
        storage.save_trackers(top_trackers.clone(), now).await?;

        // Update in-memory cache
        let mut guard = self.trackers.write().await;
        *guard = top_trackers;

        Ok(TrackerRefreshOutcome::Updated)
    }

    /// Internal refresh without persistence (legacy behavior)
    async fn refresh_trackers_internal(&self, url: &str) -> anyhow::Result<TrackerRefreshOutcome> {
        let _refresh_guard = self.refresh_lock.lock().await;
        let raw_trackers = self.fetch_trackers(url).await?;
        if raw_trackers.is_empty() {
            return Ok(TrackerRefreshOutcome::KeptExisting);
        }
        debug!(count = raw_trackers.len(), "Fetched trackers");
        let mut guard = self.trackers.write().await;
        *guard = raw_trackers;
        Ok(TrackerRefreshOutcome::Updated)
    }

    /// Fetch trackers from URL with a bounded deadline covering both connect and body read.
    async fn fetch_trackers(&self, url: &str) -> anyhow::Result<Vec<String>> {
        const TRACKER_FETCH_TIMEOUT: Duration = Duration::from_secs(30);

        tokio::time::timeout(TRACKER_FETCH_TIMEOUT, async {
            let response = reqwest::get(url)
                .await
                .map_err(|err| anyhow::anyhow!("{}", err.without_url()))?
                .error_for_status()
                .map_err(|err| anyhow::anyhow!("{}", err.without_url()))?;
            let text = response
                .text()
                .await
                .map_err(|err| anyhow::anyhow!("{}", err.without_url()))?;

            let mut trackers = Vec::new();
            for line in text.lines() {
                let line = line.trim();
                if !line.is_empty() {
                    trackers.push(line.to_string());
                }
            }

            Ok(trackers)
        })
        .await
        .map_err(|_| anyhow::anyhow!("tracker list fetch timed out"))?
    }

    /// Get the current list of trackers
    pub async fn get_trackers(&self) -> Vec<String> {
        let guard = self.trackers.read().await;
        if guard.is_empty() {
            // Fallback if empty (shouldn't happen if fetch works, but good to have)
            Vec::new()
        } else {
            guard.clone()
        }
    }

    /// Force refresh trackers now (useful for manual refresh via API).
    ///
    /// # Errors
    ///
    /// Returns an error if fetching, parsing, or persisting the remote tracker list fails.
    pub async fn force_refresh(&self) -> anyhow::Result<TrackerRefreshOutcome> {
        let Some(ref storage) = self.storage else {
            return self.refresh_trackers_internal(DEFAULT_TRACKERS_URL).await;
        };
        // Bypass the freshness check directly instead of clearing storage to
        // timestamp 0 first: async storage writers race `get_last_updated()`,
        // and clearing upfront wipes cached trackers if the fetch fails.
        self.fetch_and_persist(storage, Self::now_unix_secs()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct FakeStorage {
        cached: Mutex<Vec<String>>,
        last_updated: Mutex<i64>,
        source_url: String,
        save_calls: AtomicUsize,
    }

    impl FakeStorage {
        fn new(cached: Vec<String>, last_updated: i64, source_url: String) -> Arc<Self> {
            Arc::new(Self {
                cached: Mutex::new(cached),
                last_updated: Mutex::new(last_updated),
                source_url,
                save_calls: AtomicUsize::new(0),
            })
        }
    }

    impl TrackerStorage for FakeStorage {
        fn get_cached_trackers(&self) -> Vec<String> {
            self.cached.lock().expect("cached lock").clone()
        }

        fn get_last_updated(&self) -> i64 {
            *self.last_updated.lock().expect("last_updated lock")
        }

        fn get_source_url(&self) -> String {
            self.source_url.clone()
        }

        fn save_trackers(
            &self,
            trackers: Vec<String>,
            timestamp: i64,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + '_>> {
            self.save_calls.fetch_add(1, Ordering::SeqCst);
            *self.cached.lock().expect("cached lock") = trackers;
            *self.last_updated.lock().expect("last_updated lock") = timestamp;
            Box::pin(async { Ok(()) })
        }
    }

    async fn serve_once_body(body: String) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut req = [0u8; 512];
                let _ = socket.read(&mut req).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });
        (format!("http://{addr}/trackers.txt"), hits)
    }

    fn now_unix_secs() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .cast_signed()
    }

    fn manager_for_test(storage: Arc<impl TrackerStorage + 'static>) -> TrackerManager {
        TrackerManager {
            trackers: Arc::new(RwLock::new(Vec::new())),
            storage: Some(storage),
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    #[tokio::test]
    async fn fresh_cache_skips_fetch_and_hydrates_empty_memory() {
        let (url, hits) = serve_once_body("http://127.0.0.1:9999/a\n".to_owned()).await;
        let fresh_ts = now_unix_secs() - (REFRESH_INTERVAL.as_secs().cast_signed() - 60);
        let storage = FakeStorage::new(vec!["udp://cached.example:1337".to_owned()], fresh_ts, url);
        let manager = manager_for_test(Arc::clone(&storage));

        // First refresh hydrates from storage without hitting HTTP.
        manager.refresh_if_needed().await.expect("hydrate");
        assert_eq!(
            manager.get_trackers().await,
            vec!["udp://cached.example:1337"]
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(storage.save_calls.load(Ordering::SeqCst), 0);

        // Second refresh sees populated memory + fresh timestamp and skips both reload and HTTP.
        storage.cached.lock().expect("lock").clear();
        manager.refresh_if_needed().await.expect("still fresh");
        assert_eq!(
            manager.get_trackers().await,
            vec!["udp://cached.example:1337"]
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn future_timestamp_is_treated_as_fresh() {
        let (url, hits) = serve_once_body("http://127.0.0.1:9999/a\n".to_owned()).await;
        let future_ts = now_unix_secs() + 3600;
        let storage = FakeStorage::new(vec!["udp://skew.example:80".to_owned()], future_ts, url);
        let manager = manager_for_test(storage);

        manager.refresh_if_needed().await.expect("skew fresh");
        assert_eq!(manager.get_trackers().await, vec!["udp://skew.example:80"]);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn fresh_timestamp_with_empty_cache_still_fetches() {
        let (url, hits) =
            serve_once_body("  udp://t1.example:80  \n\n   \nudp://t2.example:80\r\n".to_owned())
                .await;
        let storage = FakeStorage::new(Vec::new(), now_unix_secs(), url);
        let manager = manager_for_test(Arc::clone(&storage));

        manager.refresh_if_needed().await.expect("fetch when empty");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(storage.save_calls.load(Ordering::SeqCst), 1);
        let got = manager.get_trackers().await;
        assert_eq!(got.len(), 2);
        assert!(got.contains(&"udp://t1.example:80".to_owned()));
        assert!(got.contains(&"udp://t2.example:80".to_owned()));
    }

    #[tokio::test]
    async fn stale_cache_boundary_fetches_and_empty_response_keeps_existing() {
        let (empty_url, empty_hits) = serve_once_body("   \n\n\t\r\n".to_owned()).await;
        let exact_stale_ts = now_unix_secs() - REFRESH_INTERVAL.as_secs().cast_signed();
        let storage = FakeStorage::new(
            vec!["udp://keep.example:1337".to_owned()],
            exact_stale_ts,
            empty_url,
        );
        let manager = manager_for_test(Arc::clone(&storage));
        manager.load_from_cache().await;

        let outcome = manager.refresh_if_needed().await.expect("empty fetch ok");
        assert_eq!(outcome, TrackerRefreshOutcome::KeptExisting);
        assert_eq!(empty_hits.load(Ordering::SeqCst), 1);
        assert_eq!(storage.save_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            manager.get_trackers().await,
            vec!["udp://keep.example:1337"]
        );
    }

    #[tokio::test]
    async fn fetch_trackers_trims_and_skips_blank_lines_and_internal_refresh_ignores_empty() {
        let (url, _) = serve_once_body("  a  \n\n\t\n  b\r\n".to_owned()).await;
        let (empty_url, _) = serve_once_body("\n  \n".to_owned()).await;
        let manager = TrackerManager {
            trackers: Arc::new(RwLock::new(Vec::new())),
            storage: None,
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
        };

        let first = manager
            .refresh_trackers_internal(&url)
            .await
            .expect("non-empty refresh");
        assert_eq!(first, TrackerRefreshOutcome::Updated);
        assert_eq!(manager.get_trackers().await, vec!["a", "b"]);

        let second = manager
            .refresh_trackers_internal(&empty_url)
            .await
            .expect("empty refresh");
        assert_eq!(second, TrackerRefreshOutcome::KeptExisting);
        assert_eq!(manager.get_trackers().await, vec!["a", "b"]);
    }

    #[tokio::test]
    async fn force_refresh_bypasses_fresh_timestamp_without_clearing_cache() {
        let (url, hits) = serve_once_body("udp://fresh.example:1337\n".to_owned()).await;
        let storage = FakeStorage::new(
            vec!["udp://old.example:1337".to_owned()],
            now_unix_secs(),
            url,
        );
        let manager = manager_for_test(Arc::clone(&storage));
        manager.load_from_cache().await;

        manager.force_refresh().await.expect("force refresh");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            manager.get_trackers().await,
            vec!["udp://fresh.example:1337"]
        );
        assert_eq!(
            storage.save_calls.load(Ordering::SeqCst),
            1,
            "force_refresh must persist only once after a successful fetch"
        );
    }

    #[tokio::test]
    async fn force_refresh_ignores_stale_async_storage_timestamp() {
        // Mirrors TrackerStorageBridge: save_trackers does not immediately
        // change what get_last_updated() returns on the next line.
        struct DeferredSaveStorage {
            source_url: String,
            saved: Mutex<Vec<(Vec<String>, i64)>>,
        }

        impl TrackerStorage for DeferredSaveStorage {
            fn get_cached_trackers(&self) -> Vec<String> {
                vec!["udp://old.example:1337".to_owned()]
            }

            fn get_last_updated(&self) -> i64 {
                now_unix_secs()
            }

            fn get_source_url(&self) -> String {
                self.source_url.clone()
            }

            fn save_trackers(
                &self,
                trackers: Vec<String>,
                timestamp: i64,
            ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + '_>> {
                self.saved
                    .lock()
                    .expect("saved lock")
                    .push((trackers, timestamp));
                Box::pin(async { Ok(()) })
            }
        }

        let (url, hits) = serve_once_body("udp://updated.example:1337\n".to_owned()).await;
        let storage = Arc::new(DeferredSaveStorage {
            source_url: url,
            saved: Mutex::new(Vec::new()),
        });
        let manager = manager_for_test(Arc::clone(&storage));
        manager.load_from_cache().await;

        manager.force_refresh().await.expect("force refresh");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            manager.get_trackers().await,
            vec!["udp://updated.example:1337"]
        );
        let saved = storage.saved.lock().expect("saved lock");
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].0, vec!["udp://updated.example:1337"]);
        assert!(saved[0].1 > 0);
    }

    #[tokio::test]
    async fn force_refresh_failure_preserves_existing_cached_trackers() {
        // Bind then drop a listener so the port refuses connections immediately.
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        drop(listener);
        let storage = FakeStorage::new(
            vec!["udp://keep.example:1337".to_owned()],
            now_unix_secs(),
            format!("http://{addr}/trackers.txt"),
        );
        let manager = manager_for_test(Arc::clone(&storage));
        manager.load_from_cache().await;

        assert!(manager.force_refresh().await.is_err());
        assert_eq!(storage.save_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            storage.get_cached_trackers(),
            vec!["udp://keep.example:1337"]
        );
        assert_eq!(
            manager.get_trackers().await,
            vec!["udp://keep.example:1337"]
        );
    }

    #[tokio::test]
    async fn force_refresh_save_failure_preserves_in_memory_trackers() {
        struct FailingSaveStorage {
            source_url: String,
        }

        impl TrackerStorage for FailingSaveStorage {
            fn get_cached_trackers(&self) -> Vec<String> {
                vec!["udp://old.example:1337".to_owned()]
            }

            fn get_last_updated(&self) -> i64 {
                0
            }

            fn get_source_url(&self) -> String {
                self.source_url.clone()
            }

            fn save_trackers(
                &self,
                _trackers: Vec<String>,
                _timestamp: i64,
            ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + '_>> {
                Box::pin(async { Err(anyhow::anyhow!("disk full")) })
            }
        }

        let (url, hits) = serve_once_body("udp://new.example:1337\n".to_owned()).await;
        let storage = Arc::new(FailingSaveStorage { source_url: url });
        let manager = manager_for_test(storage);
        manager.load_from_cache().await;

        assert!(manager.force_refresh().await.is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(manager.get_trackers().await, vec!["udp://old.example:1337"]);
    }
}
