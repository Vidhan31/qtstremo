//! Metadata cache for video file Cues/index information
//!
//! Caches duration and keyframe positions extracted from MKV Cues
//! to enable instant playback on subsequent requests.

use moka::sync::Cache;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Cached metadata for a video file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFileMetadata {
    /// Video duration in milliseconds (if known)
    pub duration_ms: Option<u64>,
    /// Byte offset of Cues/index in the file
    pub cues_offset: Option<u64>,
    /// Keyframe byte offsets for seek prioritization
    pub keyframe_offsets: Vec<u64>,
    /// File size (for validation)
    pub file_size: u64,
}

impl CachedFileMetadata {
    /// Creates an empty metadata entry for a file of `file_size` bytes.
    pub fn new(file_size: u64) -> Self {
        Self {
            duration_ms: None,
            cues_offset: None,
            keyframe_offsets: Vec::new(),
            file_size,
        }
    }
}

/// Key for the metadata cache: (`info_hash`, `file_index`)
pub type MetadataCacheKey = (String, usize);

/// Bounded entry count for the metadata cache. Entries are small
/// (offset/length lists per file); eviction only drops cached Cues
/// data, which is recomputed on the next probe.
const MAX_METADATA_ENTRIES: u64 = 1024;

/// Thread-safe bounded metadata cache (same `moka` stack as the
/// piece cache).
#[derive(Debug)]
pub struct MetadataCache {
    cache: Cache<MetadataCacheKey, Arc<CachedFileMetadata>>,
}

impl MetadataCache {
    /// Create a new metadata cache
    pub fn new() -> Self {
        Self {
            cache: Cache::builder().max_capacity(MAX_METADATA_ENTRIES).build(),
        }
    }

    /// Get cached metadata for a file
    pub fn get(&self, info_hash: &str, file_index: usize) -> Option<Arc<CachedFileMetadata>> {
        let key = (info_hash.to_string(), file_index);
        self.cache.get(&key)
    }

    /// Store metadata for a file
    pub fn insert(&self, info_hash: &str, file_index: usize, metadata: CachedFileMetadata) {
        let key = (info_hash.to_string(), file_index);
        self.cache.insert(key, Arc::new(metadata));
    }

    /// Check if metadata exists for a file
    pub fn contains(&self, info_hash: &str, file_index: usize) -> bool {
        let key = (info_hash.to_string(), file_index);
        self.cache.contains_key(&key)
    }

    /// Update just the keyframe offsets for a file
    pub fn update_keyframes(&self, info_hash: &str, file_index: usize, keyframes: Vec<u64>) {
        let key = (info_hash.to_string(), file_index);
        if let Some(existing) = self.cache.get(&key) {
            let mut updated = (*existing).clone();
            updated.keyframe_offsets = keyframes;
            self.cache.insert(key, Arc::new(updated));
        }
    }

    /// Update Cues offset for a file
    pub fn update_cues_offset(&self, info_hash: &str, file_index: usize, offset: u64) {
        let key = (info_hash.to_string(), file_index);
        if let Some(existing) = self.cache.get(&key) {
            let mut updated = (*existing).clone();
            updated.cues_offset = Some(offset);
            self.cache.insert(key, Arc::new(updated));
        } else {
            // Create new entry with just cues offset
            let mut metadata = CachedFileMetadata::new(0);
            metadata.cues_offset = Some(offset);
            self.cache.insert(key, Arc::new(metadata));
        }
    }
}

impl Default for MetadataCache {
    fn default() -> Self {
        Self::new()
    }
}

// Global singleton for the metadata cache.
static METADATA_CACHE: std::sync::LazyLock<MetadataCache> =
    std::sync::LazyLock::new(MetadataCache::new);

/// Get the global metadata cache instance
pub fn get_metadata_cache() -> &'static MetadataCache {
    &METADATA_CACHE
}
