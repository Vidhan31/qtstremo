//! In-memory piece cache for streaming-first architecture
//!
//! Downloaded pieces go to memory first for immediate streaming,
//! with optional background writes to disk.

use moka::sync::Cache;
use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tracing::{debug, warn};

/// In-memory cache for downloaded pieces
/// Key: (`info_hash`, `piece_index`)
/// Value: Raw piece data
pub type PieceCache = Cache<(String, i32), Arc<Vec<u8>>>;

/// Configuration for piece caching behavior
#[derive(Debug, Clone, Default)]
pub struct PieceCacheConfig {
    /// Maximum memory to use for piece cache (bytes)
    /// 0 = unlimited (dynamic sizing based on available RAM)
    pub max_memory_bytes: u64,
    /// Whether to write pieces to disk in background
    /// When true, pieces are persisted; when false, memory-only caching
    pub disk_cache_enabled: bool,
    /// Path for disk cache (optional)
    pub disk_cache_path: Option<PathBuf>,
}

impl PieceCacheConfig {
    /// Create config from `EngineCacheConfig`
    pub fn from_engine_config(
        engine_config: &crate::backend::priorities::EngineCacheConfig,
        cache_path: PathBuf,
    ) -> Self {
        Self {
            // Dynamic: 0 = unlimited, let moka evict based on TTI
            // For disk-backed cache, use 5% of disk cache size up to 512MB
            max_memory_bytes: if engine_config.size > 0 {
                (engine_config.size / 20).min(512 * 1024 * 1024)
            } else {
                0 // Unlimited memory cache
            },
            disk_cache_enabled: engine_config.enabled && engine_config.size > 0,
            disk_cache_path: Some(cache_path),
        }
    }
}

/// Per-piece serialization state for background disk writes.
#[derive(Debug, Default)]
struct PieceWriteSlot {
    latest_sequence: AtomicU64,
    io_lock: tokio::sync::Mutex<()>,
}

/// Manages piece caching with memory-first, optional disk persistence
#[derive(Debug)]
pub struct PieceCacheManager {
    cache: PieceCache,
    config: PieceCacheConfig,
    /// Track which pieces have been written to disk, tagged with the
    /// generation they were written under. A background write that
    /// completes after `clear_torrent` invalidated its generation must
    /// not make `has_piece` claim the piece again.
    disk_written: Arc<RwLock<HashSet<(String, i32, u64)>>>,
    /// Track in-flight `read_piece` requests to avoid duplicates
    pending_requests: RwLock<HashSet<(String, i32)>>,
    /// Per-torrent disk generation. Pieces live under `gen-<n>` so clearing a
    /// torrent (which bumps the generation) can never delete pieces written
    /// after the clear, and in-flight pre-clear writes land in the old,
    /// soon-to-be-removed generation directory.
    disk_generation: Arc<RwLock<HashMap<String, u64>>>,
    /// Per-piece write serialization so out-of-order background tasks cannot
    /// overwrite a newer piece payload with an older one.
    write_slots: RwLock<HashMap<(String, i32), Arc<PieceWriteSlot>>>,
    /// Sequence for unique temp-file names and write ordering.
    write_sequence: AtomicU64,
}

impl PieceCacheManager {
    /// Creates a new [`PieceCacheManager`] using `config`.
    pub fn new(config: PieceCacheConfig) -> Self {
        // Moka cache with advanced eviction policies:
        // 1. Size-based: uses weigher with max_capacity for memory limit (if > 0)
        // 2. Time-to-idle: expire entries not accessed for 5 minutes
        // This ensures memory is freed for pieces not being actively streamed
        let weigher = |_key: &(String, i32), value: &Arc<Vec<u8>>| {
            u32::try_from(value.len()).unwrap_or(u32::MAX)
        };
        let cache = if config.max_memory_bytes > 0 {
            // Bounded cache
            Cache::builder()
                .weigher(weigher)
                .max_capacity(config.max_memory_bytes)
                .time_to_idle(std::time::Duration::from_secs(300)) // 5 minute idle timeout
                .support_invalidation_closures()
                .build()
        } else {
            // Unbounded cache - only TTI eviction
            Cache::builder()
                .weigher(weigher)
                .time_to_idle(std::time::Duration::from_secs(300)) // 5 minute idle timeout
                .support_invalidation_closures()
                .build()
        };

        debug!(
            "PieceCacheManager: Created with max_memory={}, disk_enabled={}",
            if config.max_memory_bytes > 0 {
                format!("{}MB", config.max_memory_bytes / (1024 * 1024))
            } else {
                "unlimited".to_string()
            },
            config.disk_cache_enabled
        );

        Self {
            cache,
            config,
            disk_written: Arc::new(RwLock::new(HashSet::new())),
            pending_requests: RwLock::new(HashSet::new()),
            disk_generation: Arc::new(RwLock::new(HashMap::new())),
            write_slots: RwLock::new(HashMap::new()),
            write_sequence: AtomicU64::new(0),
        }
    }

    /// An info-hash (already lowercased) is used as a single path component;
    /// reject anything that could escape the cache root.
    fn valid_disk_component(hash: &str) -> bool {
        !hash.is_empty() && hash != "." && hash != ".." && !hash.contains(['/', '\\', '\0'])
    }

    fn write_slot(&self, key: &(String, i32)) -> Arc<PieceWriteSlot> {
        if let Some(slot) = self.write_slots.read().get(key) {
            return Arc::clone(slot);
        }
        let mut slots = self.write_slots.write();
        Arc::clone(
            slots
                .entry(key.clone())
                .or_insert_with(|| Arc::new(PieceWriteSlot::default())),
        )
    }

    /// Atomically replace `piece_path` with `temp_path`.
    ///
    /// On Windows, `MoveFileExW` / `SetFileInformationByHandle` can fail with
    /// `ERROR_ACCESS_DENIED` (5) or `ERROR_SHARING_VIOLATION` (32) while a
    /// concurrent reader has `piece_path` open, so retry briefly unless a newer
    /// write has already superseded `sequence`.
    async fn rename_piece_file(
        temp_path: &Path,
        piece_path: &Path,
        slot: &PieceWriteSlot,
        sequence: u64,
    ) -> std::io::Result<()> {
        const MAX_WINDOWS_RETRIES: u32 = 25;
        let mut attempt = 0_u32;
        loop {
            match tokio::fs::rename(temp_path, piece_path).await {
                Ok(()) => return Ok(()),
                Err(err)
                    if cfg!(windows)
                        && attempt < MAX_WINDOWS_RETRIES
                        && slot.latest_sequence.load(Ordering::Acquire) == sequence
                        && (err.kind() == std::io::ErrorKind::PermissionDenied
                            || matches!(err.raw_os_error(), Some(5 | 32))) =>
                {
                    attempt += 1;
                    let delay_ms = u64::from(attempt.min(10)) * 2;
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn current_generation(&self, hash_lower: &str) -> u64 {
        if let Some(generation) = self.disk_generation.read().get(hash_lower).copied() {
            return generation;
        }

        // First lookup in this process: generations are not persisted
        // anywhere, so resume at the newest `gen-<n>` directory already on
        // disk instead of silently restarting at 0, which would hide
        // pieces persisted by an earlier process after a clear bumped the
        // generation. Older generations are obsolete once a newer one
        // exists, so schedule their removal.
        let (recovered, obsolete) = self.recovered_generation(hash_lower);
        if !obsolete.is_empty()
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            handle.spawn(async move {
                for dir in obsolete {
                    if let Err(error) = tokio::fs::remove_dir_all(&dir).await
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        warn!(error = %error, "failed to remove obsolete piece-cache generation");
                    }
                }
            });
        }

        let mut generations = self.disk_generation.write();
        *generations
            .entry(hash_lower.to_owned())
            .or_insert(recovered)
    }

    /// Scans one torrent's cache directory for `gen-<n>` subdirectories and
    /// returns the highest generation plus the older (obsolete) ones.
    fn recovered_generation(&self, hash_lower: &str) -> (u64, Vec<PathBuf>) {
        if !Self::valid_disk_component(hash_lower) {
            return (0, Vec::new());
        }
        let Some(root) = self.config.disk_cache_path.as_ref() else {
            return (0, Vec::new());
        };
        let Ok(entries) = std::fs::read_dir(root.join(hash_lower)) else {
            return (0, Vec::new());
        };

        let mut generation_dirs: Vec<(u64, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(generation) = name
                .strip_prefix("gen-")
                .and_then(|suffix| suffix.parse::<u64>().ok())
            else {
                continue;
            };
            generation_dirs.push((generation, path));
        }

        let recovered = generation_dirs
            .iter()
            .map(|(generation, _)| *generation)
            .max()
            .unwrap_or(0);
        let obsolete = generation_dirs
            .into_iter()
            .filter(|(generation, _)| *generation < recovered)
            .map(|(_, path)| path)
            .collect();
        (recovered, obsolete)
    }

    /// Path of a piece on disk in the torrent's current generation, paired
    /// with the exact generation captured when constructing the path.
    fn disk_piece_path_and_generation(
        &self,
        hash_lower: &str,
        piece_idx: i32,
    ) -> Option<(PathBuf, u64)> {
        if !Self::valid_disk_component(hash_lower) {
            return None;
        }
        let root = self.config.disk_cache_path.as_ref()?;
        let generation = self.current_generation(hash_lower);
        let path = root
            .join(hash_lower)
            .join(format!("gen-{generation}"))
            .join(format!("piece_{piece_idx:06}.bin"));
        Some((path, generation))
    }

    #[cfg(test)]
    fn disk_piece_path(&self, hash_lower: &str, piece_idx: i32) -> Option<PathBuf> {
        self.disk_piece_path_and_generation(hash_lower, piece_idx)
            .map(|(path, _)| path)
    }

    /// Store a piece in memory cache and optionally persist to disk in background.
    pub fn put_piece(&self, info_hash: &str, piece_idx: i32, data: Vec<u8>) {
        let key = (info_hash.to_lowercase(), piece_idx);
        let data_len = data.len();
        let data = Arc::new(data);

        self.cache.insert(key.clone(), Arc::clone(&data));

        // Clear from pending requests since it's now cached
        self.pending_requests.write().remove(&key);

        debug!(
            "PieceCache: Stored piece {} for {} ({} bytes) - memory-first",
            piece_idx, info_hash, data_len
        );

        // Only write to disk if:
        // 1. Disk cache is enabled
        // 2. max_memory_bytes > 0 (bounded cache, so we need disk backup)
        // 3. disk_cache_path is set
        if self.config.disk_cache_enabled && self.config.max_memory_bytes > 0 {
            match self.disk_piece_path_and_generation(&key.0, piece_idx) {
                Some((piece_path, generation)) => {
                    let sequence = self.write_sequence.fetch_add(1, Ordering::Relaxed) + 1;
                    let slot = self.write_slot(&key);
                    slot.latest_sequence.fetch_max(sequence, Ordering::AcqRel);

                    // Write to a unique sibling temp file, then rename, so a
                    // concurrent reader only ever sees a complete piece or
                    // the previous complete piece — never a partial write.
                    let temp_path = piece_path
                        .with_file_name(format!(".tmp-{}-{sequence}.bin", std::process::id()));

                    let disk_written = Arc::clone(&self.disk_written);
                    let disk_generation = Arc::clone(&self.disk_generation);
                    let data_clone = data;
                    let key_clone = key;

                    tokio::spawn(async move {
                        if slot.latest_sequence.load(Ordering::Acquire) != sequence {
                            return;
                        }
                        let _io_guard = slot.io_lock.lock().await;
                        if slot.latest_sequence.load(Ordering::Acquire) != sequence {
                            return;
                        }
                        if disk_generation
                            .read()
                            .get(&key_clone.0)
                            .copied()
                            .unwrap_or(0)
                            != generation
                        {
                            return;
                        }

                        if let Some(parent) = piece_path.parent()
                            && let Err(e) = tokio::fs::create_dir_all(parent).await
                        {
                            warn!(info_hash = %key_clone.0, piece = key_clone.1, error = %e, "Failed to create piece cache dir");
                            return;
                        }

                        let write_result = async {
                            tokio::fs::write(&temp_path, &*data_clone).await?;
                            Self::rename_piece_file(&temp_path, &piece_path, &slot, sequence).await
                        }
                        .await;

                        match write_result {
                            Ok(()) => {
                                if disk_generation
                                    .read()
                                    .get(&key_clone.0)
                                    .copied()
                                    .unwrap_or(0)
                                    != generation
                                {
                                    let _ = tokio::fs::remove_file(&piece_path).await;
                                    return;
                                }
                                let mut written = disk_written.write();
                                written.insert((key_clone.0.clone(), key_clone.1, generation));
                                debug!(
                                    info_hash = %key_clone.0,
                                    piece = key_clone.1,
                                    file = %piece_path.file_name().map_or_else(
                                        || "<root>".to_owned(),
                                        |name| name.to_string_lossy().into_owned()
                                    ),
                                    "PieceCache: Background disk write"
                                );
                            }
                            Err(e) => {
                                let _ = tokio::fs::remove_file(&temp_path).await;
                                warn!(info_hash = %key_clone.0, piece = key_clone.1, error = %e, "Failed to write piece to disk");
                            }
                        }
                    });
                }
                None => {
                    warn!(info_hash = %key.0, piece = key.1, "PieceCache: skipping disk write for unsafe info-hash component");
                }
            }
        }
    }

    /// Store a verified piece without requiring an async executor hop (alias for `put_piece`).
    pub fn put_piece_now(&self, info_hash: &str, piece_idx: i32, data: Vec<u8>) {
        self.put_piece(info_hash, piece_idx, data);
    }

    /// Get a piece from cache (memory first, then disk)
    pub async fn get_piece(&self, info_hash: &str, piece_idx: i32) -> Option<Arc<Vec<u8>>> {
        let key = (info_hash.to_lowercase(), piece_idx);

        // Try memory cache first (fast path)
        if let Some(data) = self.cache.get(&key) {
            return Some(data);
        }

        // Fall back to disk cache (current generation only)
        if self.config.disk_cache_enabled
            && let Some((piece_path, _)) = self.disk_piece_path_and_generation(&key.0, piece_idx)
        {
            match tokio::fs::read(&piece_path).await {
                Ok(data) => {
                    let data = Arc::new(data);
                    // Re-populate memory cache
                    self.cache.insert(key, Arc::clone(&data));
                    debug!(
                        "PieceCache: Loaded piece {} from disk for {}",
                        piece_idx, info_hash
                    );
                    return Some(data);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    // Permission/corruption problems must not look exactly
                    // like a cache miss (which silently re-downloads).
                    warn!(info_hash = %key.0, piece = piece_idx, error = %error, "PieceCache: disk read failed");
                }
            }
        }

        None
    }

    /// Nonblocking hot-cache lookup for `AsyncRead::poll_read`.
    pub fn get_cached_piece(&self, info_hash: &str, piece_idx: i32) -> Option<Arc<Vec<u8>>> {
        self.cache.get(&(info_hash.to_lowercase(), piece_idx))
    }

    /// Check if piece is available (in memory or disk)
    pub fn has_piece(&self, info_hash: &str, piece_idx: i32) -> bool {
        let key = (info_hash.to_lowercase(), piece_idx);

        if self.cache.contains_key(&key) {
            return true;
        }

        // Check disk written set (fast check without I/O). Only markers
        // from the torrent's current generation count: a marker landing
        // after clear_torrent invalidated its generation describes a
        // piece in a directory that is being removed.
        let generation = self.current_generation(&key.0);
        let disk_written = self.disk_written.read();
        disk_written.contains(&(key.0, key.1, generation))
    }

    /// Mark a piece as pending (returns false if already pending)
    /// Used for request coalescing - prevents duplicate `read_piece()` calls
    pub fn mark_pending(&self, info_hash: &str, piece_idx: i32) -> bool {
        let key = (info_hash.to_lowercase(), piece_idx);
        let mut pending = self.pending_requests.write();
        pending.insert(key)
    }

    /// Check if a piece request is already pending
    pub fn is_pending(&self, info_hash: &str, piece_idx: i32) -> bool {
        let key = (info_hash.to_lowercase(), piece_idx);
        let pending = self.pending_requests.read();
        pending.contains(&key)
    }

    /// Get cache statistics
    pub fn stats(&self) -> (u64, u64) {
        (self.cache.entry_count(), self.cache.weighted_size())
    }

    /// Clear all cached pieces for a specific torrent
    pub fn clear_torrent(&self, info_hash: &str) {
        let info_hash_lower = info_hash.to_lowercase();

        if let Err(error) = self.cache.invalidate_entries_if({
            let info_hash_lower = info_hash_lower.clone();
            move |(hash, _), _| hash == &info_hash_lower
        }) {
            warn!(
                "Failed to invalidate cached pieces for {}: {}",
                info_hash, error
            );
        }
        self.cache.run_pending_tasks();

        // Clear from disk tracking
        let mut disk_written = self.disk_written.write();
        disk_written.retain(|(ih, _, _)| ih != &info_hash_lower);
        let mut pending = self.pending_requests.write();
        pending.retain(|(ih, _)| ih != &info_hash_lower);
        self.write_slots
            .write()
            .retain(|(ih, _), _| ih != &info_hash_lower);

        // Bump the disk generation and remove the old generation directory in
        // the background. Pieces written after the clear land in the new
        // generation, so the async removal can never delete them (the old
        // whole-directory removal raced exactly that way).
        if self.config.disk_cache_enabled
            && Self::valid_disk_component(&info_hash_lower)
            && let Some(ref disk_path) = self.config.disk_cache_path
        {
            // Recover any on-disk generation first (see
            // `current_generation`) so the bump advances past the
            // persisted generation instead of restarting at 0.
            let recovered_generation = self.current_generation(&info_hash_lower);
            let mut generations = self.disk_generation.write();
            let entry = generations
                .entry(info_hash_lower.clone())
                .or_insert(recovered_generation);
            let old_generation = *entry;
            *entry += 1;
            drop(generations);

            let old_dir = disk_path
                .join(&info_hash_lower)
                .join(format!("gen-{old_generation}"));
            tokio::spawn(async move {
                if let Err(error) = tokio::fs::remove_dir_all(&old_dir).await
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    warn!(error = %error, "PieceCache: failed to remove cleared generation directory");
                }
            });
            tracing::info!(
                info_hash = %info_hash_lower,
                cleared_generation = old_generation,
                "PieceCache: cleared torrent cache"
            );
        } else {
            tracing::info!(info_hash = %info_hash_lower, "PieceCache: cleared torrent cache (memory only)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn clearing_one_torrent_preserves_other_cached_pieces() {
        let cache = PieceCacheManager::new(PieceCacheConfig::default());
        cache.put_piece_now("torrent-a", 0, vec![1, 2, 3]);
        cache.put_piece_now("torrent-b", 0, vec![4, 5, 6]);

        cache.clear_torrent("torrent-a");

        assert!(cache.get_cached_piece("torrent-a", 0).is_none());
        assert_eq!(
            cache
                .get_cached_piece("torrent-b", 0)
                .as_deref()
                .map(Vec::as_slice),
            Some([4, 5, 6].as_slice())
        );
    }

    #[test]
    fn engine_config_scales_memory_and_gates_disk() {
        use crate::backend::priorities::EngineCacheConfig;

        let path = PathBuf::from("/tmp/stremio-piece-cache-test");
        let two_gib = PieceCacheConfig::from_engine_config(
            &EngineCacheConfig {
                size: 2 * 1024 * 1024 * 1024,
                enabled: true,
            },
            path.clone(),
        );
        assert_eq!(two_gib.max_memory_bytes, 107_374_182);
        assert!(two_gib.disk_cache_enabled);

        let huge = PieceCacheConfig::from_engine_config(
            &EngineCacheConfig {
                size: 100 * 1024 * 1024 * 1024,
                enabled: true,
            },
            path.clone(),
        );
        assert_eq!(huge.max_memory_bytes, 512 * 1024 * 1024);

        let disabled = PieceCacheConfig::from_engine_config(
            &EngineCacheConfig {
                size: 2 * 1024 * 1024 * 1024,
                enabled: false,
            },
            path.clone(),
        );
        assert_eq!(disabled.max_memory_bytes, 107_374_182);
        assert!(!disabled.disk_cache_enabled);

        let zero = PieceCacheConfig::from_engine_config(
            &EngineCacheConfig {
                size: 0,
                enabled: true,
            },
            path,
        );
        assert_eq!(zero.max_memory_bytes, 0);
        assert!(!zero.disk_cache_enabled);
    }

    #[test]
    fn info_hash_keys_are_case_insensitive() {
        let cache = PieceCacheManager::new(PieceCacheConfig::default());
        cache.put_piece_now("ABCDEF", 3, vec![1, 2, 3]);

        assert_eq!(
            cache
                .get_cached_piece("abcdef", 3)
                .as_deref()
                .map(Vec::as_slice),
            Some([1, 2, 3].as_slice())
        );
        assert!(cache.has_piece("AbCdEf", 3));
    }

    #[test]
    fn pending_marks_coalesce_and_clear_on_put() {
        let cache = PieceCacheManager::new(PieceCacheConfig::default());

        assert!(cache.mark_pending("ABCDEF", 3));
        assert!(!cache.mark_pending("abcdef", 3));
        assert!(cache.is_pending("abcdef", 3));

        cache.put_piece_now("abcdef", 3, vec![1]);
        assert!(!cache.is_pending("ABCDEF", 3));
        assert!(cache.mark_pending("abcdef", 3));
    }

    #[test]
    fn stats_report_entry_count_and_total_bytes() {
        let cache = PieceCacheManager::new(PieceCacheConfig::default());
        cache.put_piece_now("a", 0, vec![0; 6]);
        cache.put_piece_now("b", 1, vec![0; 4]);
        // Moka entry/weight counters settle during maintenance.
        cache.cache.run_pending_tasks();

        assert_eq!(cache.stats(), (2, 10));
    }

    #[test]
    fn clear_torrent_clears_pending_for_that_hash_only() {
        let cache = PieceCacheManager::new(PieceCacheConfig::default());
        cache.put_piece_now("torrent-a", 0, vec![1]);
        cache.put_piece_now("torrent-b", 0, vec![2]);
        assert!(cache.mark_pending("torrent-a", 1));
        assert!(cache.mark_pending("torrent-b", 1));

        cache.clear_torrent("TORRENT-A");

        assert!(cache.get_cached_piece("torrent-a", 0).is_none());
        assert!(!cache.is_pending("torrent-a", 1));
        assert!(cache.get_cached_piece("torrent-b", 0).is_some());
        assert!(cache.is_pending("torrent-b", 1));
    }

    fn disk_cache_root(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "stremio-piece-cache-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time")
                .as_nanos()
        ))
    }

    #[tokio::test]
    async fn get_piece_loads_from_disk_and_repopulates_memory() {
        let root = disk_cache_root("load");

        let cache = PieceCacheManager::new(PieceCacheConfig {
            max_memory_bytes: 1024 * 1024,
            disk_cache_enabled: true,
            disk_cache_path: Some(root.clone()),
        });
        let piece_path = cache.disk_piece_path("abcdef", 5).expect("disk piece path");
        tokio::fs::create_dir_all(piece_path.parent().expect("piece parent"))
            .await
            .expect("hash dir");
        tokio::fs::write(&piece_path, [7, 8, 9])
            .await
            .expect("seed disk piece");

        assert!(cache.get_cached_piece("ABCDEF", 5).is_none());
        let loaded = cache
            .get_piece("ABCDEF", 5)
            .await
            .expect("disk piece loads");
        assert_eq!(loaded.as_slice(), [7, 8, 9]);
        assert!(
            cache.get_cached_piece("abcdef", 5).is_some(),
            "disk hit must repopulate the memory cache"
        );

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn get_piece_ignores_disk_when_disk_cache_is_disabled() {
        let root = disk_cache_root("disabled");

        let cache = PieceCacheManager::new(PieceCacheConfig {
            max_memory_bytes: 1024 * 1024,
            disk_cache_enabled: false,
            disk_cache_path: Some(root.clone()),
        });
        let piece_path = cache.disk_piece_path("abcdef", 5).expect("disk piece path");
        tokio::fs::create_dir_all(piece_path.parent().expect("piece parent"))
            .await
            .expect("hash dir");
        tokio::fs::write(&piece_path, [7, 8, 9])
            .await
            .expect("seed disk piece");

        assert!(cache.get_piece("ABCDEF", 5).await.is_none());

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[test]
    fn has_piece_sees_disk_written_tracking_without_memory() {
        let cache = PieceCacheManager::new(PieceCacheConfig::default());
        let generation = cache.current_generation("hasha");
        cache
            .disk_written
            .write()
            .insert(("hasha".to_string(), 1, generation));

        assert!(cache.has_piece("HASHa", 1));
        assert!(!cache.has_piece("hasha", 2));
    }

    #[tokio::test]
    async fn disk_written_marker_from_invalidated_generation_is_rejected() {
        let root = disk_cache_root("stale-gen");
        let cache = disk_enabled_cache(root.clone());
        let stale_generation = cache.current_generation("hasha");
        cache
            .disk_written
            .write()
            .insert(("hasha".to_string(), 1, stale_generation));
        assert!(cache.has_piece("hasha", 1));

        // Clearing invalidates the generation (and drops its markers);
        // a late background write then re-inserts the stale marker.
        cache.clear_torrent("hasha");
        cache
            .disk_written
            .write()
            .insert(("hasha".to_string(), 1, stale_generation));
        assert!(
            !cache.has_piece("hasha", 1),
            "stale-generation marker must not satisfy has_piece"
        );

        let current_generation = cache.current_generation("hasha");
        assert_ne!(current_generation, stale_generation);
        cache
            .disk_written
            .write()
            .insert(("hasha".to_string(), 1, current_generation));
        assert!(
            cache.has_piece("hasha", 1),
            "current-generation marker must satisfy has_piece"
        );

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    fn disk_enabled_cache(root: PathBuf) -> PieceCacheManager {
        PieceCacheManager::new(PieceCacheConfig {
            // Bounded memory is what enables background disk writes.
            max_memory_bytes: 1024 * 1024,
            disk_cache_enabled: true,
            disk_cache_path: Some(root),
        })
    }

    async fn wait_for_disk_content(path: &std::path::Path, expected: &[u8]) -> Vec<u8> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Ok(data) = tokio::fs::read(path).await
                && data == expected
            {
                return data;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for complete disk piece at {path:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn concurrent_disk_reads_never_observe_a_partial_piece() {
        const FILL_A: u8 = 0xA5;
        const FILL_B: u8 = 0x5A;
        const LEN: usize = 4 * 1024 * 1024;

        let root = disk_cache_root("atomic");
        let cache = disk_enabled_cache(root.clone());
        let piece_path = cache.disk_piece_path("abcdef", 0).expect("piece path");
        cache.put_piece_now("abcdef", 0, vec![FILL_A; LEN]);
        wait_for_disk_content(&piece_path, &vec![FILL_A; LEN]).await;

        // Rewrite the same piece repeatedly while reading the file directly:
        // every successful read must be one complete payload or the other.
        for _ in 0..24 {
            cache.put_piece_now("abcdef", 0, vec![FILL_B; LEN]);
            if let Ok(data) = tokio::fs::read(&piece_path).await {
                assert_eq!(data.len(), LEN, "reader observed a partial piece");
                assert!(
                    data.iter().all(|byte| *byte == FILL_A)
                        || data.iter().all(|byte| *byte == FILL_B),
                    "reader observed a torn mix of two pieces"
                );
            }
            cache.put_piece_now("abcdef", 0, vec![FILL_A; LEN]);
        }
        wait_for_disk_content(&piece_path, &vec![FILL_A; LEN]).await;

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn clear_then_reput_keeps_new_disk_piece_and_removes_old_generation() {
        let root = disk_cache_root("clear-reput");
        let cache = disk_enabled_cache(root.clone());
        let old_path = cache.disk_piece_path("abcdef", 0).expect("old piece path");

        cache.put_piece_now("abcdef", 0, vec![1_u8; 4096]);
        wait_for_disk_content(&old_path, &vec![1_u8; 4096]).await;
        let old_generation_dir = old_path.parent().expect("generation dir").to_path_buf();

        cache.clear_torrent("abcdef");
        let new_path = cache.disk_piece_path("abcdef", 0).expect("new piece path");
        assert_ne!(old_path, new_path, "clear must move to a new generation");

        cache.put_piece_now("abcdef", 0, vec![2_u8; 4096]);
        wait_for_disk_content(&new_path, &vec![2_u8; 4096]).await;

        // The background removal of the old generation must eventually land
        // without having touched the new generation's piece.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while old_generation_dir.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "old generation dir was never removed"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            tokio::fs::read(&new_path)
                .await
                .expect("new piece survives"),
            vec![2_u8; 4096]
        );

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn restarted_manager_reads_pieces_persisted_in_bumped_generation() {
        let root = disk_cache_root("restart");
        {
            let cache = disk_enabled_cache(root.clone());
            let gen0_path = cache
                .disk_piece_path("abcdef", 0)
                .expect("gen-0 piece path");
            cache.put_piece_now("abcdef", 0, vec![1_u8; 4096]);
            wait_for_disk_content(&gen0_path, &vec![1_u8; 4096]).await;

            // The clear bumps the disk generation; the reput lands in
            // gen-1, which a fresh process must resume at instead of
            // looking only in gen-0.
            cache.clear_torrent("abcdef");
            let gen1_path = cache
                .disk_piece_path("abcdef", 0)
                .expect("gen-1 piece path");
            assert_ne!(gen0_path, gen1_path, "clear must move to a new generation");
            cache.put_piece_now("abcdef", 0, vec![2_u8; 4096]);
            wait_for_disk_content(&gen1_path, &vec![2_u8; 4096]).await;
        }

        let restarted = disk_enabled_cache(root.clone());
        assert!(
            restarted.get_cached_piece("abcdef", 0).is_none(),
            "restarted manager starts with an empty memory cache"
        );
        let loaded = restarted
            .get_piece("abcdef", 0)
            .await
            .expect("piece persisted in gen-1 must survive a restart");
        assert_eq!(loaded.as_slice(), vec![2_u8; 4096].as_slice());

        let _ = tokio::fs::remove_dir_all(&root).await;
    }

    #[tokio::test]
    async fn traversal_info_hash_never_writes_or_deletes_outside_root() {
        // Both roots live inside one unique TempDir: the sibling escape
        // target must not be a fixed path concurrent runs can share or
        // delete from under each other. Cleanup is the TempDir's job.
        let parent = tempfile::tempdir().expect("temp parent");
        let root = parent.path().join("cache");
        let sentinel_dir = parent.path().join("escape");
        let sentinel = sentinel_dir.join("keep.txt");
        tokio::fs::create_dir_all(&sentinel_dir)
            .await
            .expect("sentinel dir");
        tokio::fs::write(&sentinel, b"keep")
            .await
            .expect("sentinel");

        let cache = disk_enabled_cache(root.clone());
        cache.put_piece_now("../escape", 0, vec![9_u8; 1024]);
        cache.clear_torrent("../escape");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;

        assert!(sentinel.exists(), "traversal hash escaped the cache root");
        assert_eq!(
            tokio::fs::read(&sentinel).await.expect("sentinel readable"),
            b"keep"
        );
    }
}
