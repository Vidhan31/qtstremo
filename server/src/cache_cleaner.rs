use crate::state::AppState;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use tracing::{debug, error, info, warn};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

pub(crate) fn start(state: Arc<AppState>) -> JoinHandle<()> {
    tokio::spawn(async move {
        debug!("Cache cleaner started");

        let (tx, mut rx) = mpsc::channel::<()>(100);

        // We use a sync watcher bridge to async channel
        let tx_clone = tx.clone();
        let mut watcher = match RecommendedWatcher::new(
            move |res: Result<Event, notify::Error>| match res {
                Ok(event) => {
                    if matches!(
                        event.kind,
                        notify::EventKind::Create(_)
                            | notify::EventKind::Modify(_)
                            | notify::EventKind::Remove(_)
                    ) {
                        let _ = tx_clone.try_send(());
                    }
                }
                Err(e) => warn!("Watch error: {:?}", e),
            },
            notify::Config::default(),
        ) {
            Ok(w) => w,
            Err(e) => {
                error!("Failed to create watcher: {}", e);
                return;
            }
        };

        let mut download_dirs = vec![
            state.engine.download_dir.clone(),
            state.download_engine.download_dir.clone(),
        ];
        download_dirs.sort();
        download_dirs.dedup();
        for download_dir in &download_dirs {
            if let Err(e) = watcher.watch(download_dir, RecursiveMode::Recursive) {
                warn!("Failed to watch download dir {:?}: {}", download_dir, e);
            }
        }

        let mut poll_interval = tokio::time::interval(Duration::from_secs(3600));

        let debounce_duration = Duration::from_secs(60); // Wait 60s after last activity to clean
        let mut active_cleaning_timer = Box::pin(tokio::time::sleep(Duration::MAX)); // Inactive initially

        loop {
            tokio::select! {
                _ = poll_interval.tick() => {
                    debug!("Periodic cache clean trigger");
                    if let Err(e) = clean_cache(&state).await {
                        error!("Cache cleaner error: {}", e);
                    }
                    for download_dir in [&state.engine.download_dir, &state.download_engine.download_dir] {
                        if let Err(e) = watcher.watch(download_dir, RecursiveMode::Recursive) {
                            debug!("Retry watch {:?}: {}", download_dir, e);
                        }
                    }
                }

                Some(()) = rx.recv() => {
                    active_cleaning_timer = Box::pin(tokio::time::sleep(debounce_duration));
                }

                () = &mut active_cleaning_timer => {
                    debug!("Debounced cache clean trigger");
                    if let Err(e) = clean_cache(&state).await {
                        error!("Cache cleaner error: {}", e);
                    }
                    active_cleaning_timer = Box::pin(tokio::time::sleep(Duration::MAX));
                }
            }
        }
    })
}

fn cache_limit_bytes(cache_size: f64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::as_conversions,
        reason = "Validated finite non-negative cache size in bytes"
    )]
    if cache_size.is_finite() && cache_size >= 0.0 {
        cache_size as u64
    } else {
        0
    }
}

fn collect_protected_paths(
    root: &std::path::Path,
    engines: std::collections::HashMap<String, enginefs::backend::EngineStats>,
    protected_paths: &mut HashSet<std::path::PathBuf>,
) {
    for (_, stats) in engines {
        if !stats.has_metadata {
            // The torrent can acquire metadata while eviction is running.
            // Its paths are unknown until then, so protect the root.
            protected_paths.insert(root.to_path_buf());
        } else if stats.files.is_empty() {
            protected_paths.insert(root.join(&stats.name));
        } else {
            for file in stats.files {
                protected_paths.insert(root.join(&file.path));
            }
        }
    }
}

async fn clean_cache(state: &Arc<AppState>) -> anyhow::Result<()> {
    state.prune_expired_archive_sessions();
    let settings = state.settings.read().await;
    let Some(cache_size) = settings.cache_size else {
        drop(settings);
        return Ok(());
    };
    let limit = cache_limit_bytes(cache_size);
    drop(settings); // Release lock

    let mut download_dirs = vec![
        state.engine.download_dir.clone(),
        state.download_engine.download_dir.clone(),
    ];
    download_dirs.sort();
    download_dirs.dedup();
    if download_dirs
        .iter()
        .all(|download_dir| !download_dir.exists())
    {
        return Ok(());
    }

    let scanned = scan_download_dirs(download_dirs).await;

    // Freeze admission after the filesystem scan so a torrent cannot start
    // using a candidate between the ownership snapshot and its removal.
    let _engine_eviction = state.engine.lock_cache_eviction().await;
    let distinct_download_engine = !Arc::ptr_eq(&state.engine, &state.download_engine);
    let _download_eviction = if distinct_download_engine {
        Some(state.download_engine.lock_cache_eviction().await)
    } else {
        None
    };
    let mut protected_paths = HashSet::new();

    collect_protected_paths(
        &state.engine.download_dir,
        state.engine.get_all_statistics().await,
        &mut protected_paths,
    );
    for copy_path in state.engine.protected_copy_paths() {
        protected_paths.insert(copy_path);
    }
    if distinct_download_engine {
        collect_protected_paths(
            &state.download_engine.download_dir,
            state.download_engine.get_all_statistics().await,
            &mut protected_paths,
        );
        for copy_path in state.download_engine.protected_copy_paths() {
            protected_paths.insert(copy_path);
        }
    }
    // Always protect the persistent offline downloads root even if a user
    // somehow pointed a cache root at an ancestor directory.
    protected_paths.insert(state.download_manager.root_dir().to_path_buf());

    evict_scanned_files(scanned, &protected_paths, limit).await;
    Ok(())
}

fn path_name_for_log(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn is_protected_path(
    path: &std::path::Path,
    protected_paths: &HashSet<std::path::PathBuf>,
) -> bool {
    path.ancestors()
        .any(|ancestor| protected_paths.contains(ancestor))
}

struct ScannedFile {
    path: std::path::PathBuf,
    root: std::path::PathBuf,
    size: u64,
    modified: std::time::SystemTime,
    expired: bool,
}

fn allocated_file_bytes(metadata: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.blocks().saturating_mul(512)
    }
    #[cfg(not(unix))]
    {
        metadata.len()
    }
}

async fn scan_download_dirs(download_dirs: Vec<std::path::PathBuf>) -> Vec<ScannedFile> {
    let thirty_days = Duration::from_hours(720);
    let now = std::time::SystemTime::now();

    tokio::task::spawn_blocking(move || {
        let mut files = Vec::new();

        for download_dir in download_dirs {
            if !download_dir.exists() {
                continue;
            }

            for entry in walkdir::WalkDir::new(&download_dir) {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(e) => {
                        debug!("Error walking directory: {}", e);
                        continue;
                    }
                };
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path().to_path_buf();
                if path
                    .components()
                    .any(|component| component.as_os_str() == ".metadata")
                {
                    continue;
                }
                let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if !metadata.is_file() {
                    continue;
                }
                let size = allocated_file_bytes(&metadata);

                let (modified, expired) = match metadata.modified() {
                    Ok(modified) => {
                        let age = now.duration_since(modified).unwrap_or(Duration::ZERO);
                        (modified, age > thirty_days)
                    }
                    Err(_) => (std::time::SystemTime::UNIX_EPOCH, false),
                };

                files.push(ScannedFile {
                    path,
                    root: download_dir.clone(),
                    size,
                    modified,
                    expired,
                });
            }
        }

        files
    })
    .await
    .unwrap_or_else(|e| {
        error!("Cache scan task failed: {}", e);
        Vec::new()
    })
}

#[cfg(test)]
async fn clean_download_dirs(
    download_dirs: &[std::path::PathBuf],
    protected_paths: &HashSet<std::path::PathBuf>,
    limit: u64,
) {
    let scanned = scan_download_dirs(download_dirs.to_vec()).await;
    evict_scanned_files(scanned, protected_paths, limit).await;
}

async fn evict_scanned_files(
    scanned: Vec<ScannedFile>,
    protected_paths: &HashSet<std::path::PathBuf>,
    limit: u64,
) {
    let mut total_size = 0;
    let mut files = Vec::new();
    for entry in scanned {
        if is_protected_path(&entry.path, protected_paths) {
            total_size += entry.size;
            continue;
        }

        if entry.expired {
            info!(
                "File older than 30 days, deleting: {}",
                path_name_for_log(&entry.path)
            );
            if let Err(e) = tokio::fs::remove_file(&entry.path).await {
                error!(
                    "Failed to delete file {}: {}",
                    path_name_for_log(&entry.path),
                    e
                );
                // Count it in total size since we failed to delete
                total_size += entry.size;
            } else if let Some(parent) = entry.path.parent() {
                remove_empty_parents(parent, &entry.root).await;
            }
        } else {
            total_size += entry.size;
            files.push(entry);
        }
    }

    if limit > 0 && total_size > limit {
        info!(
            "Cache size {} exceeds limit {}. Cleaning up...",
            total_size, limit
        );

        files.sort_by_key(|a| a.modified);

        let mut deleted_count = 0;
        let mut freed_space = 0;

        for entry in files {
            if total_size <= limit {
                break;
            }

            debug!(
                "Deleting old file (size limit): {}",
                path_name_for_log(&entry.path)
            );
            if let Err(e) = tokio::fs::remove_file(&entry.path).await {
                error!(
                    "Failed to delete file {}: {}",
                    path_name_for_log(&entry.path),
                    e
                );
            } else {
                total_size = total_size.saturating_sub(entry.size);
                freed_space += entry.size;
                deleted_count += 1;

                if let Some(parent) = entry.path.parent() {
                    remove_empty_parents(parent, &entry.root).await;
                }
            }
        }

        info!(
            "Cleaned up {} files, freed {} bytes. New size: {}",
            deleted_count, freed_space, total_size
        );
    }
}

async fn remove_empty_parents(mut dir: &std::path::Path, root: &std::path::Path) {
    while dir != root {
        if tokio::fs::remove_dir(dir).await.is_err() {
            break;
        }
        let Some(parent) = dir.parent() else {
            break;
        };
        dir = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::SystemTime;

    fn write_file_with_age(path: &Path, len: usize, age: Duration) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, vec![0x5a; len]).expect("write file");
        let file = std::fs::File::options()
            .write(true)
            .open(path)
            .expect("open file");
        let modified = SystemTime::now().checked_sub(age).expect("valid mtime");
        file.set_modified(modified).expect("set modified");
    }

    #[test]
    fn cache_limit_bytes_rejects_negative_and_non_finite_values() {
        assert_eq!(cache_limit_bytes(-1.0), 0);
        assert_eq!(cache_limit_bytes(f64::NAN), 0);
        assert_eq!(cache_limit_bytes(f64::INFINITY), 0);
        assert_eq!(cache_limit_bytes(f64::NEG_INFINITY), 0);
        assert_eq!(cache_limit_bytes(0.0), 0);
        assert_eq!(cache_limit_bytes(4096.9), 4096);
    }

    #[tokio::test]
    async fn clean_cache_none_setting_leaves_even_expired_files_untouched() {
        let temp = tempfile::tempdir().expect("tempdir");
        let engine_root = temp.path().join("engine");

        let settings = crate::routes::system::ServerSettings {
            cache_size: None,
            ..crate::routes::system::ServerSettings::default()
        };
        let state = Arc::new(
            AppState::test_app_state(engine_root, settings, temp.path().join("config")).await,
        );
        let expired = state.engine.download_dir.join("old.bin");
        write_file_with_age(&expired, 100, Duration::from_hours(721));

        clean_cache(&state).await.expect("clean_cache");
        assert!(
            expired.exists(),
            "cache_size: None must disable cache cleaning"
        );
    }

    #[tokio::test]
    async fn clean_cache_some_setting_deletes_expired_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let engine_root = temp.path().join("engine");

        let settings = crate::routes::system::ServerSettings {
            cache_size: Some(1_000_000.0),
            ..crate::routes::system::ServerSettings::default()
        };
        let state = Arc::new(
            AppState::test_app_state(engine_root, settings, temp.path().join("config")).await,
        );
        let expired = state.engine.download_dir.join("old.bin");
        write_file_with_age(&expired, 100, Duration::from_hours(721));

        clean_cache(&state).await.expect("clean_cache");
        assert!(
            !expired.exists(),
            "cache_size: Some(...) must run eviction and delete expired files"
        );
    }

    #[test]
    fn collect_protected_paths_uses_files_or_falls_back_to_torrent_name() {
        use enginefs::backend::{
            EngineStats, Growler, PeerSearch, StatsFile, StatsOptions, SwarmCap,
        };

        let make_stats = |name: &str, files: Vec<StatsFile>| EngineStats {
            name: name.to_owned(),
            info_hash: "h".to_owned(),
            files,
            sources: Vec::new(),
            opts: StatsOptions {
                connections: None,
                dht: false,
                growler: Growler::default(),
                handshake_timeout: None,
                path: String::new(),
                peer_search: PeerSearch::default(),
                swarm_cap: SwarmCap::default(),
                timeout: None,
                tracker: false,
                r#virtual: true,
            },
            download_speed: 0.0,
            upload_speed: 0.0,
            downloaded: 0,
            uploaded: 0,
            unchoked: 0,
            peers: 0,
            queued: 0,
            unique: 0,
            connection_tries: 0,
            peer_search_running: false,
            stream_len: 0,
            stream_name: String::new(),
            stream_progress: 0.0,
            swarm_connections: 0,
            swarm_paused: false,
            swarm_size: 0,
            is_finished: false,
            has_metadata: true,
        };

        let root = Path::new("/dl");
        let mut engines = std::collections::HashMap::new();
        engines.insert("no_files".to_owned(), make_stats("magnet_dir", Vec::new()));
        engines.insert(
            "with_files".to_owned(),
            make_stats(
                "ignored_name",
                vec![StatsFile {
                    name: "ep1.mkv".to_owned(),
                    path: "show/ep1.mkv".to_owned(),
                    length: 10,
                    offset: 0,
                    downloaded: 0,
                    progress: 0.0,
                }],
            ),
        );

        let mut protected = HashSet::new();
        collect_protected_paths(root, engines, &mut protected);
        assert!(protected.contains(&root.join("magnet_dir")));
        assert!(protected.contains(&root.join("show/ep1.mkv")));
        assert!(!protected.contains(&root.join("ignored_name")));
    }

    #[tokio::test]
    async fn clean_download_dirs_protects_metadata_and_active_files_and_evicts_by_age_first() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("dl");

        let meta_old = root.join(".metadata/info.torrent");
        let protected_exact = root.join("active/ep1.mkv");
        let protected_dir_child = root.join("active_dir/sub/ep2.mkv");
        let expired = root.join("expired/nested/old.bin");
        let almost_expired = root.join("almost.bin");
        let oldest_young = root.join("oldest.bin");
        let newest_young = root.join("newest.bin");

        write_file_with_age(&meta_old, 500, Duration::from_hours(900));
        write_file_with_age(&protected_exact, 40, Duration::from_hours(900));
        write_file_with_age(&protected_dir_child, 30, Duration::from_hours(900));
        write_file_with_age(&expired, 200, Duration::from_hours(721));
        write_file_with_age(&almost_expired, 10, Duration::from_hours(719));
        write_file_with_age(&oldest_young, 50, Duration::from_hours(10));
        write_file_with_age(&newest_young, 40, Duration::from_hours(1));

        let protected = HashSet::from([protected_exact.clone(), root.join("active_dir")]);
        // Keep the protected files and exactly one unprotected file.
        let limit = [&protected_exact, &protected_dir_child, &newest_young]
            .iter()
            .map(|path| allocated_file_bytes(&std::fs::metadata(path).unwrap()))
            .sum();
        clean_download_dirs(std::slice::from_ref(&root), &protected, limit).await;

        assert!(meta_old.exists(), ".metadata must never be evicted");
        assert!(
            protected_exact.exists(),
            "exact protected file must survive age and size eviction"
        );
        assert!(
            protected_dir_child.exists(),
            "file under protected dir must survive age and size eviction"
        );
        assert!(!expired.exists(), "file older than 30 days must be deleted");
        assert!(
            !expired.parent().expect("nested").exists(),
            "empty parent dir must be removed"
        );
        assert!(
            !root.join("expired").exists(),
            "empty ancestor dir must be removed"
        );
        assert!(root.exists(), "download root itself must never be removed");
        assert!(
            !almost_expired.exists(),
            "oldest non-expired file (719h) must be evicted first by size"
        );
        assert!(
            !oldest_young.exists(),
            "next oldest file must be evicted to satisfy limit"
        );
        assert!(
            newest_young.exists(),
            "newest file must survive once total_size <= limit"
        );
    }

    #[tokio::test]
    async fn eviction_respects_ownership_acquired_after_the_scan() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path();
        let video = root.join("active.mkv");
        write_file_with_age(&video, 64 * 1024, Duration::from_secs(60));
        let scanned = scan_download_dirs(vec![root.to_path_buf()]).await;
        assert_eq!(scanned.len(), 1);
        assert!(scanned[0].size > 1);

        evict_scanned_files(scanned, &HashSet::from([video.clone()]), 1).await;

        assert!(video.is_file());
    }

    #[tokio::test]
    async fn clean_download_dirs_evicts_inactive_oversized_files_and_handles_zero_limit() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("dl");
        let huge = root.join("huge.mkv");
        let small = root.join("small.mkv");
        let expired = root.join("old.mkv");

        write_file_with_age(&huge, 64 * 1024, Duration::from_hours(20));
        write_file_with_age(&small, 4 * 1024, Duration::from_hours(1));
        write_file_with_age(&expired, 4 * 1024, Duration::from_hours(721));

        clean_download_dirs(std::slice::from_ref(&root), &HashSet::new(), 0).await;
        assert!(!expired.exists());
        assert!(huge.exists());
        assert!(small.exists());

        let limit = allocated_file_bytes(&std::fs::metadata(&small).unwrap());
        assert!(allocated_file_bytes(&std::fs::metadata(&huge).unwrap()) > limit);
        clean_download_dirs(std::slice::from_ref(&root), &HashSet::new(), limit).await;
        assert!(!huge.exists());
        assert!(small.exists());
    }

    #[tokio::test]
    async fn remove_empty_parents_stops_at_non_empty_dir_and_root() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("root");
        let keep_dir = root.join("keep");
        let nested_empty = keep_dir.join("a/b");
        std::fs::create_dir_all(&nested_empty).expect("mkdirs");
        std::fs::write(keep_dir.join("file.txt"), b"x").expect("write keeper");

        remove_empty_parents(&nested_empty, &root).await;
        assert!(!nested_empty.exists());
        assert!(!keep_dir.join("a").exists());
        assert!(keep_dir.exists(), "non-empty parent must remain");
        assert!(root.exists(), "root must remain");
    }
}
