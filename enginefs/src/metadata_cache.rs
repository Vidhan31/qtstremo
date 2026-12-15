//! Metadata cache for video file Cues/index information
//!
//! Caches duration and keyframe positions extracted from MKV Cues
//! to enable instant playback on subsequent requests.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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

/// Thread-safe metadata cache using std `RwLock` + `HashMap`
/// Simple implementation without external dependencies
#[derive(Debug)]
pub struct MetadataCache {
    cache: RwLock<HashMap<MetadataCacheKey, Arc<CachedFileMetadata>>>,
}

impl MetadataCache {
    /// Create a new metadata cache
    pub fn new() -> Self {
        Self {
            cache: RwLock::new(HashMap::new()),
        }
    }

    /// Get cached metadata for a file
    pub fn get(&self, info_hash: &str, file_index: usize) -> Option<Arc<CachedFileMetadata>> {
        let key = (info_hash.to_string(), file_index);
        let cache = self.cache.read();
        cache.get(&key).cloned()
    }

    /// Store metadata for a file
    pub fn insert(&self, info_hash: &str, file_index: usize, metadata: CachedFileMetadata) {
        let key = (info_hash.to_string(), file_index);
        self.cache.write().insert(key, Arc::new(metadata));
    }

    /// Check if metadata exists for a file
    pub fn contains(&self, info_hash: &str, file_index: usize) -> bool {
        let key = (info_hash.to_string(), file_index);
        self.cache.read().contains_key(&key)
    }

    /// Update just the keyframe offsets for a file
    pub fn update_keyframes(&self, info_hash: &str, file_index: usize, keyframes: Vec<u64>) {
        let key = (info_hash.to_string(), file_index);
        let mut cache = self.cache.write();
        if let Some(existing) = cache.get_mut(&key) {
            Arc::make_mut(existing).keyframe_offsets = keyframes;
        }
    }

    /// Update Cues offset for a file
    pub fn update_cues_offset(&self, info_hash: &str, file_index: usize, offset: u64) {
        let key = (info_hash.to_string(), file_index);
        let mut cache = self.cache.write();
        if let Some(existing) = cache.get_mut(&key) {
            Arc::make_mut(existing).cues_offset = Some(offset);
        } else {
            // Create new entry with just cues offset
            let mut metadata = CachedFileMetadata::new(0);
            metadata.cues_offset = Some(offset);
            cache.insert(key, Arc::new(metadata));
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
