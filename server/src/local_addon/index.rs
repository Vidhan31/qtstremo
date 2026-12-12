use crate::local_addon::parser::VideoMetadata;
use std::collections::HashMap;
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Where an indexed item's bytes live.
///
/// Filesystem paths stay as native `PathBuf`s: converting them to a
/// `String` with `to_string_lossy` destroys non-UTF-8 filename bytes
/// (e.g. Latin-1 downloads), and the resulting `file://` URL then
/// names a file that does not exist. Lossy conversion is only for
/// display, via [`IndexPath::display_path`].
#[derive(Debug, Clone, Hash)]
pub enum IndexPath {
    /// A plain file on disk.
    Local(PathBuf),
    /// A file inside an archive on disk.
    Archive {
        archive_path: PathBuf,
        internal_path: String,
    },
    /// A file inside a torrent; the string is its path within the torrent.
    Torrent(String),
}

impl IndexPath {
    /// Lossy, human-readable form for catalogs and descriptions.
    /// Never use this to open a file or build a URL for playback.
    pub fn display_path(&self) -> String {
        match self {
            Self::Local(path) => path.to_string_lossy().into_owned(),
            Self::Archive {
                archive_path,
                internal_path,
            } => format!("archive:{}|{internal_path}", archive_path.to_string_lossy()),
            Self::Torrent(path) => format!("torrent:{path}"),
        }
    }

    /// Lossless key derived from the native path bytes, for
    /// de-duplication and path lookup. Two distinct non-UTF-8 paths
    /// that share a lossy display form still get distinct keys.
    pub fn cache_key(&self) -> Vec<u8> {
        let mut key = Vec::new();
        match self {
            Self::Local(path) => key.extend_from_slice(path.as_os_str().as_encoded_bytes()),
            Self::Archive {
                archive_path,
                internal_path,
            } => {
                // NUL cannot appear in a native path, so it safely
                // separates the archive path from the internal path.
                key.extend_from_slice(archive_path.as_os_str().as_encoded_bytes());
                key.push(0);
                key.extend_from_slice(internal_path.as_bytes());
            }
            Self::Torrent(path) => {
                key.extend_from_slice(b"torrent:");
                key.extend_from_slice(path.as_bytes());
            }
        }
        key
    }
}

#[derive(Debug, Clone)]
pub struct IndexItem {
    pub id: String, // local:ttXXXXXX or file path hash if unknown
    pub imdb_id: Option<String>,
    pub metadata: VideoMetadata,
    pub path: IndexPath,
    pub info_hash: Option<String>,
    pub file_idx: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct LocalIndex {
    // Map IMDB ID -> List of Files (VideoMetadata + Path)
    // Helps aggregating episodes for a series
    pub items: Arc<RwLock<HashMap<String, Vec<IndexItem>>>>,
    // Quick lookup for Path -> ID (to avoid re-indexing), keyed by
    // the lossless native path bytes (see `IndexPath::cache_key`).
    pub path_map: Arc<RwLock<HashMap<Vec<u8>, String>>>,
}

impl LocalIndex {
    pub fn new() -> Self {
        Self {
            items: Arc::new(RwLock::new(HashMap::new())),
            path_map: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn insert(&self, mut item: IndexItem) {
        let mut items = self.items.write().expect("local index items lock poisoned");
        let key = if !item.id.is_empty() {
            item.id.clone()
        } else if let Some(ref imdb) = item.imdb_id {
            format!("local:{imdb}")
        } else {
            // Fallback for non-identified items: Hash the path to be deterministic!
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            item.path.hash(&mut hasher);
            format!("local:{}", hasher.finish())
        };

        item.id.clone_from(&key);

        items.entry(key.clone()).or_default().push(item.clone());

        let mut paths = self
            .path_map
            .write()
            .expect("local index path_map lock poisoned");
        paths.insert(item.path.cache_key(), key);
    }
}

use std::hash::Hasher;

#[cfg(test)]
mod tests {
    use super::IndexPath;

    #[cfg(unix)]
    #[test]
    fn cache_keys_distinguish_paths_that_share_a_lossy_display_form() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

        // Both names lossy-convert to the same display string, but they
        // are different files on disk and must not be conflated.
        let first = IndexPath::Local(PathBuf::from(OsString::from_vec(b"Caf\xE9.mkv".to_vec())));
        let second = IndexPath::Local(PathBuf::from(OsString::from_vec(b"Caf\xEF.mkv".to_vec())));

        assert_eq!(first.display_path(), second.display_path());
        assert_ne!(first.cache_key(), second.cache_key());
        assert_eq!(first.cache_key(), b"Caf\xE9.mkv");
    }
}
