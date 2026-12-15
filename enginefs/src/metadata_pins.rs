//! Per-torrent registry of "metadata-critical" pieces (MKV Cues / MP4 moov).
//!
//! Container seek indexes frequently live at the *end* of the file, far from
//! the playback head. A player cannot start until it has read them, so when a
//! tail-seek (`ContainerMetadata`) request — or the background metadata
//! inspector — locates those pieces, they are pinned here. Concurrent head
//! streams read this registry and rank the pinned pieces ABOVE their own
//! read-ahead (re-asserting priority 7 + an immediate deadline after the
//! `set_file_priority` that would otherwise reset them), so the rare tail wins
//! the few peers that hold it and playback can start quickly.
//!
//! Pins are dropped once their pieces verify; see `unpin_pieces`.

use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;

/// Registry of metadata-critical (Cues/moov) piece indices per torrent.
#[derive(Debug)]
pub struct MetadataPinRegistry {
    /// `info_hash` (lowercase) -> pinned piece indices still needing the swarm.
    pins: RwLock<HashMap<String, Arc<[i32]>>>,
}

impl MetadataPinRegistry {
    /// Creates an empty pin registry.
    pub fn new() -> Self {
        Self {
            pins: RwLock::new(HashMap::new()),
        }
    }

    /// Pin pieces as metadata-critical for a torrent, merging with any existing
    /// pins. Duplicates are ignored; an empty input never creates an entry.
    pub fn pin_pieces(&self, info_hash: &str, pieces: impl IntoIterator<Item = i32>) {
        let pieces: Vec<i32> = pieces.into_iter().collect();
        if pieces.is_empty() {
            return;
        }
        let key = crate::lowercased_info_hash(info_hash).into_owned();
        let mut map = self.pins.write();
        let mut merged: Vec<i32> = map
            .get(&key)
            .map_or_else(Vec::new, |existing| existing.to_vec());
        for p in pieces {
            if !merged.contains(&p) {
                merged.push(p);
            }
        }
        map.insert(key, Arc::from(merged));
    }

    /// Currently pinned pieces for a torrent (empty if none).
    ///
    /// Returns a shared snapshot: callers iterate it without cloning
    /// the piece list on every stream poll.
    pub fn pinned(&self, info_hash: &str) -> Arc<[i32]> {
        let key = crate::lowercased_info_hash(info_hash).into_owned();
        self.pins.read().get(&key).cloned().unwrap_or_default()
    }

    /// Remove pieces that have verified; drop the torrent entry when nothing
    /// remains pinned.
    pub fn unpin_pieces(&self, info_hash: &str, pieces: &[i32]) {
        if pieces.is_empty() {
            return;
        }
        let key = crate::lowercased_info_hash(info_hash).into_owned();
        let mut map = self.pins.write();
        if let Some(entry) = map.get(&key) {
            let retained: Vec<i32> = entry
                .iter()
                .copied()
                .filter(|p| !pieces.contains(p))
                .collect();
            if retained.is_empty() {
                map.remove(&key);
            } else {
                map.insert(key, Arc::from(retained));
            }
        }
    }

    /// Drop all pins for a torrent (e.g. on removal).
    pub fn clear_torrent(&self, info_hash: &str) {
        let key = crate::lowercased_info_hash(info_hash).into_owned();
        self.pins.write().remove(&key);
    }
}

impl Default for MetadataPinRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::MetadataPinRegistry;

    #[test]
    fn pin_and_unpin_round_trip() {
        let reg = MetadataPinRegistry::new();
        reg.pin_pieces("ABC", [5994, 5995, 5994]); // duplicate ignored
        let pinned = reg.pinned("abc"); // case-insensitive
        assert_eq!(pinned.as_ref(), [5994, 5995]);

        reg.unpin_pieces("abc", &[5994]);
        assert_eq!(reg.pinned("abc").as_ref(), [5995]);

        // Unpinning the last piece drops the entry entirely.
        reg.unpin_pieces("abc", &[5995]);
        assert!(reg.pinned("abc").is_empty());
    }
}
