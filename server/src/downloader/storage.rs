//! Durable filesystem storage, atomic index persistence, and refcounted shared assets.

use super::types::{
    DownloadsIndexFile, SharedAssetEntry, StoredAsset, VolumeIdentity, is_valid_asset_key,
    is_valid_download_id,
};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::AsyncWriteExt;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persistent directory layout for offline downloads (always outside cache roots).
#[derive(Clone, Debug)]
pub struct DownloadPaths {
    /// Root downloads directory (`<config_dir>/downloads`).
    pub root: PathBuf,
    /// Published media files (`<root>/media/<id>.bin`) and partials (`<id>.part`).
    pub media_dir: PathBuf,
    /// Per-download asset directories (`<root>/assets/<id>/<key>`).
    pub assets_dir: PathBuf,
    /// Profile-scoped deduplicated immutable assets (`<root>/shared-assets/<hash>`).
    pub shared_assets_dir: PathBuf,
    /// Versioned atomic JSON index (`<root>/index.json`).
    pub index_path: PathBuf,
    /// Durable recovery marker written when `index.json` is quarantined.
    /// Prevents destructive orphan sweeps across restarts until recovery is resolved.
    pub quarantine_marker_path: PathBuf,
}

impl DownloadPaths {
    /// Builds paths rooted at `config_dir/downloads`.
    #[must_use]
    pub fn from_config_dir(config_dir: &Path) -> Self {
        let root = config_dir.join("downloads");
        Self {
            media_dir: root.join("media"),
            assets_dir: root.join("assets"),
            shared_assets_dir: root.join("shared-assets"),
            index_path: root.join("index.json"),
            quarantine_marker_path: root.join("index.quarantined"),
            root,
        }
    }

    /// Creates all required subdirectories.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if any directory cannot be created.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for dir in [
            &self.root,
            &self.media_dir,
            &self.assets_dir,
            &self.shared_assets_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Final published media path for a validated download ID.
    #[must_use]
    pub fn media_path(&self, id: &str) -> Option<PathBuf> {
        is_valid_download_id(id).then(|| self.media_dir.join(format!("{id}.bin")))
    }

    /// Partial temp media path on the destination volume for a validated ID.
    #[must_use]
    pub fn partial_path(&self, id: &str) -> Option<PathBuf> {
        is_valid_download_id(id).then(|| self.media_dir.join(format!("{id}.part")))
    }

    /// Per-download asset directory.
    #[must_use]
    pub fn item_assets_dir(&self, id: &str) -> Option<PathBuf> {
        is_valid_download_id(id).then(|| self.assets_dir.join(id))
    }

    /// Per-download asset file path.
    #[must_use]
    pub fn item_asset_path(&self, id: &str, key: &str) -> Option<PathBuf> {
        (is_valid_download_id(id) && is_valid_asset_key(key))
            .then(|| self.assets_dir.join(id).join(key))
    }

    /// Deduplicated shared asset file path from a validated filename.
    #[must_use]
    pub fn shared_asset_path(&self, file_name: &str) -> Option<PathBuf> {
        let valid = !file_name.is_empty()
            && file_name.len() <= 128
            && file_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
        valid.then(|| self.shared_assets_dir.join(file_name))
    }

    /// Resolves the physical path of `asset` (shared when `shared_hash` is set).
    #[must_use]
    pub fn resolve_asset_path(
        &self,
        index: &DownloadsIndexFile,
        download_id: &str,
        asset: &StoredAsset,
    ) -> Option<PathBuf> {
        if let Some(shared_key) = &asset.shared_hash {
            let entry = index.shared_assets.get(shared_key)?;
            return self.shared_asset_path(&entry.file_name);
        }
        self.item_asset_path(download_id, &asset.key)
    }
}

/// Returns `true` if `a` and `b` refer to the same directory or one contains the other.
#[must_use]
pub fn paths_overlap(a: &Path, b: &Path) -> bool {
    let norm_a = normalize_for_overlap(a);
    let norm_b = normalize_for_overlap(b);
    if norm_a == norm_b {
        return true;
    }
    norm_a.starts_with(&norm_b) || norm_b.starts_with(&norm_a)
}

fn normalize_for_overlap(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut resolved = PathBuf::new();
    let mut missing_tail = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => {
                if missing_tail.is_empty() {
                    resolved.push(prefix.as_os_str());
                } else {
                    missing_tail.push(prefix.as_os_str().to_os_string());
                }
            }
            Component::RootDir => {
                if missing_tail.is_empty() {
                    resolved.push(comp.as_os_str());
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if !missing_tail.is_empty() {
                    missing_tail.pop();
                } else if resolved.as_os_str().is_empty() {
                    resolved.push(comp.as_os_str());
                } else {
                    let candidate = resolved.join(comp.as_os_str());
                    if let Ok(canon) = std::fs::canonicalize(&candidate) {
                        resolved = canon;
                    } else if matches!(
                        resolved.components().next_back(),
                        Some(Component::Normal(_))
                    ) {
                        resolved.pop();
                    }
                }
            }
            Component::Normal(name) => {
                if missing_tail.is_empty() {
                    resolved.push(name);
                    if let Ok(canon) = std::fs::canonicalize(&resolved) {
                        resolved = canon;
                    } else {
                        resolved.pop();
                        missing_tail.push(name.to_os_string());
                    }
                } else {
                    missing_tail.push(name.to_os_string());
                }
            }
        }
    }
    for component in missing_tail {
        resolved.push(component);
    }
    resolved
}

/// Returns the current volume identity for `path`, if accessible.
#[must_use]
pub fn volume_identity(path: &Path) -> Option<VolumeIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(VolumeIdentity {
            device_id: format!("unix:{}", meta.dev()),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        let canon = std::fs::canonicalize(path).ok()?;
        let root = canon.components().next()?.as_os_str().to_string_lossy();
        Some(VolumeIdentity {
            device_id: format!("fs:{root}"),
        })
    }
}

/// Returns whether `path` is mounted and writable.
#[must_use]
pub fn is_dir_writable(path: &Path) -> bool {
    if std::fs::create_dir_all(path).is_err() {
        return false;
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe = path.join(format!(".dl-probe-{}-{seq}", std::process::id()));
    let ok = std::fs::write(&probe, b"1").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Returns free space in bytes on the volume containing `path`.
#[must_use]
pub fn available_space_bytes(path: &Path) -> Option<u64> {
    let canon = std::fs::canonicalize(path).ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    let mut best_len = 0usize;
    let mut best_avail = None;
    for disk in &disks {
        let mount = disk.mount_point();
        #[cfg(windows)]
        let canon_mount = std::fs::canonicalize(mount).ok();
        #[cfg(windows)]
        let mount = canon_mount.as_deref().unwrap_or(mount);
        if canon.starts_with(mount) {
            let len = mount.as_os_str().len();
            if len >= best_len {
                best_len = len;
                best_avail = Some(disk.available_space());
            }
        }
    }
    best_avail
}

/// Computes a profile-scoped SHA-256 key for shared immutable assets.
/// Never shares data across different profile scopes.
#[must_use]
pub fn shared_asset_key(owner_profile_id: Option<&str>, bytes: &[u8]) -> (String, String) {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hex::encode(hasher.finalize());
    let scope = owner_profile_id.filter(|s| !s.is_empty()).map_or_else(
        || "ownerless".to_owned(),
        |id| {
            let mut scope_hasher = Sha256::new();
            scope_hasher.update(id.as_bytes());
            hex::encode(scope_hasher.finalize())[..16].to_owned()
        },
    );
    let key = format!("{scope}:{digest}");
    let file_name = format!("{scope}_{digest}.bin");
    (key, file_name)
}

/// Writes `bytes` to `target` atomically via unique sibling temp file, `sync_all`, and rename.
///
/// # Errors
///
/// Returns an I/O error if creating, writing, syncing, or renaming fails.
pub async fn write_bytes_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
    let temp = target.with_file_name(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));

    let write_res = async {
        let mut opts = tokio::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            opts.mode(0o600);
        }
        let mut file = opts.open(&temp).await?;
        file.write_all(bytes).await?;
        file.flush().await?;
        file.sync_all().await?;
        Ok::<(), std::io::Error>(())
    }
    .await;
    if let Err(err) = write_res {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(err);
    }

    if let Err(err) = tokio::fs::rename(&temp, target).await {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(err);
    }
    #[cfg(unix)]
    if let Some(parent) = target.parent()
        && let Ok(dir) = tokio::fs::File::open(parent).await
    {
        let _ = dir.sync_all().await;
    }
    Ok(())
}

/// Loads `index.json`, quarantining corrupt JSON rather than silently discarding it.
/// Returns `(index, loaded_cleanly)`. While a durable quarantine marker exists on disk,
/// `loaded_cleanly` remains `false` across restarts so destructive orphan sweeping stays
/// disabled until recovery is explicitly resolved.
pub fn load_index(paths: &DownloadPaths) -> (DownloadsIndexFile, bool) {
    let quarantined = paths.quarantine_marker_path.exists()
        || std::fs::read_dir(&paths.root).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                let name = entry.file_name();
                let s = name.to_string_lossy();
                s.starts_with("index.corrupt.") && s.ends_with(".json")
            })
        });
    if !paths.index_path.exists() {
        return (DownloadsIndexFile::default(), !quarantined);
    }
    let raw = match std::fs::read_to_string(&paths.index_path) {
        Ok(raw) => raw,
        Err(error) => {
            tracing::error!(%error, "failed to read downloads index; starting empty");
            return (DownloadsIndexFile::default(), false);
        }
    };
    match serde_json::from_str::<DownloadsIndexFile>(&raw) {
        Ok(index) => (index, !quarantined),
        Err(error) => {
            let ts = chrono::Utc::now().timestamp_millis();
            let quarantine = paths.root.join(format!("index.corrupt.{ts}.json"));
            let quarantine_name = quarantine.file_name().map_or_else(
                || "<corrupt>".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            let _ = std::fs::rename(&paths.index_path, &quarantine);
            let _ = std::fs::write(&paths.quarantine_marker_path, quarantine_name.as_bytes());
            tracing::error!(
                %error,
                quarantined = %quarantine_name,
                "downloads index was corrupt; quarantined and starting fresh"
            );
            (DownloadsIndexFile::default(), false)
        }
    }
}

/// Saves `index` atomically to `paths.index_path`.
///
/// # Errors
///
/// Returns an error if serialization or disk write fails.
pub async fn save_index(paths: &DownloadPaths, index: &DownloadsIndexFile) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(index)?;
    write_bytes_atomic(&paths.index_path, json.as_bytes()).await?;
    Ok(())
}

/// Increments or registers a profile-scoped shared asset and writes it if absent.
///
/// # Errors
///
/// Returns an I/O error if writing the shared asset fails.
pub async fn store_shared_asset(
    paths: &DownloadPaths,
    index: &mut DownloadsIndexFile,
    owner_profile_id: Option<&str>,
    content_type: &str,
    bytes: &[u8],
) -> std::io::Result<(String, u64)> {
    let (key, file_name) = shared_asset_key(owner_profile_id, bytes);
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let Some(target) = paths.shared_asset_path(&file_name) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid shared asset filename",
        ));
    };
    if !target.exists() {
        write_bytes_atomic(&target, bytes).await?;
    }
    if let Some(entry) = index.shared_assets.get_mut(&key) {
        entry.ref_count = entry.ref_count.saturating_add(1);
    } else {
        index.shared_assets.insert(
            key.clone(),
            SharedAssetEntry {
                file_name,
                size,
                content_type: content_type.to_owned(),
                ref_count: 1,
            },
        );
    }
    Ok((key, size))
}

/// Decrements a shared asset's refcount, returning the disk path to delete when it reaches zero.
pub fn release_shared_asset(
    paths: &DownloadPaths,
    index: &mut DownloadsIndexFile,
    shared_key: &str,
) -> Option<PathBuf> {
    let remove = match index.shared_assets.get_mut(shared_key) {
        Some(entry) => {
            entry.ref_count = entry.ref_count.saturating_sub(1);
            entry.ref_count == 0
        }
        None => false,
    };
    if remove {
        let entry = index.shared_assets.remove(shared_key)?;
        return paths.shared_asset_path(&entry.file_name);
    }
    None
}

/// Reconciles `shared_assets` reference counts strictly from live items in `index`,
/// returning orphaned file paths eligible for deletion.
pub fn reconcile_shared_asset_refs(
    paths: &DownloadPaths,
    index: &mut DownloadsIndexFile,
) -> Vec<PathBuf> {
    let mut counts = std::collections::HashMap::<String, usize>::new();
    for item in index.items.values() {
        for asset in &item.assets {
            if let Some(key) = &asset.shared_hash {
                *counts.entry(key.clone()).or_insert(0) += 1;
            }
        }
    }
    let mut dead_keys = Vec::new();
    for (key, entry) in &mut index.shared_assets {
        let count = counts.get(key).copied().unwrap_or(0);
        entry.ref_count = count;
        if count == 0 {
            dead_keys.push(key.clone());
        }
    }
    let mut remove_paths = Vec::new();
    for key in dead_keys {
        if let Some(entry) = index.shared_assets.remove(&key)
            && let Some(path) = paths.shared_asset_path(&entry.file_name)
        {
            remove_paths.push(path);
        }
    }
    remove_paths
}

/// Sweeps unreferenced files in `media/` and `shared-assets/` after a clean index load.
pub fn sweep_orphans(paths: &DownloadPaths, index: &DownloadsIndexFile) {
    let mut live_media = HashSet::new();
    for id in index.items.keys() {
        live_media.insert(format!("{id}.bin"));
        live_media.insert(format!("{id}.part"));
    }
    if let Ok(entries) = std::fs::read_dir(&paths.media_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !live_media.contains(&name) && entry.file_type().is_ok_and(|t| t.is_file()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let live_shared: HashSet<&str> = index
        .shared_assets
        .values()
        .map(|entry| entry.file_name.as_str())
        .collect();
    if let Ok(entries) = std::fs::read_dir(&paths.shared_assets_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !live_shared.contains(name.as_str()) && entry.file_type().is_ok_and(|t| t.is_file())
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(&paths.assets_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !index.items.contains_key(&name) && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Sums actual file sizes for published/partial media and deduplicated assets.
#[must_use]
pub fn compute_disk_bytes(paths: &DownloadPaths, index: &DownloadsIndexFile) -> (u64, u64) {
    let mut media_bytes = 0u64;
    if let Ok(entries) = std::fs::read_dir(&paths.media_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                media_bytes = media_bytes.saturating_add(meta.len());
            }
        }
    }
    let mut asset_bytes = 0u64;
    for shared in index.shared_assets.values() {
        asset_bytes = asset_bytes.saturating_add(shared.size);
    }
    if let Ok(entries) = std::fs::read_dir(&paths.assets_dir) {
        for item_dir in entries.flatten() {
            if let Ok(files) = std::fs::read_dir(item_dir.path()) {
                for file in files.flatten() {
                    if let Ok(meta) = file.metadata()
                        && meta.is_file()
                    {
                        asset_bytes = asset_bytes.saturating_add(meta.len());
                    }
                }
            }
        }
    }
    (media_bytes, asset_bytes)
}
