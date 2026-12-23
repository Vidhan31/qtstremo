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

        // Channel for file system events
        let (tx, mut rx) = mpsc::channel::<()>(100);

        // Setup Watcher
        // We use a sync watcher bridge to async channel
        let tx_clone = tx.clone();
        let mut watcher = match RecommendedWatcher::new(
            move |res: Result<Event, notify::Error>| {
                match res {
                    Ok(event) => {
                        // Filter interesting events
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
                }
            },
            notify::Config::default(),
        ) {
            Ok(w) => w,
            Err(e) => {
                error!("Failed to create watcher: {}", e);
                return;
            }
        };

        // Initial watch
        // We might need to retry if directory doesn't exist yet
        let mut download_dirs = vec![
            state.engine.download_dir.clone(),
            state.download_engine.download_dir.clone(),
        ];
        download_dirs.sort();
        download_dirs.dedup();
        for download_dir in &download_dirs {
            if let Err(e) = watcher.watch(download_dir, RecursiveMode::Recursive) {
                warn!("Failed to watch download dir {:?}: {}", download_dir, e);
                // We will try to re-watch inside the loop if needed (omitted for brevity, relying on fallback poll)
            }
        }

        // Timer for fallback polling (1 hour)
        let mut poll_interval = tokio::time::interval(Duration::from_secs(3600));

        // State for debouncing
        let debounce_duration = Duration::from_secs(60); // Wait 60s after last activity to clean
        let mut active_cleaning_timer = Box::pin(tokio::time::sleep(Duration::MAX)); // Inactive initially

        loop {
            tokio::select! {
                // 1. Fallback / Periodic Poll
                _ = poll_interval.tick() => {
                    debug!("Periodic cache clean trigger");
                    if let Err(e) = clean_cache(&state).await {
                        error!("Cache cleaner error: {}", e);
                    }
                    // Re-ensure watch if needed
                    for download_dir in [&state.engine.download_dir, &state.download_engine.download_dir] {
                        if let Err(e) = watcher.watch(download_dir, RecursiveMode::Recursive) {
                            debug!("Retry watch {:?}: {}", download_dir, e);
                        }
                    }
                }

                // 2. File System Event
                Some(()) = rx.recv() => {
                    // Reset debounce timer
                    active_cleaning_timer = Box::pin(tokio::time::sleep(debounce_duration));
                }

                // 3. Debounce Timer Fired
                () = &mut active_cleaning_timer => {
                    debug!("Debounced cache clean trigger");
                    if let Err(e) = clean_cache(&state).await {
                        error!("Cache cleaner error: {}", e);
                    }
                    // Reset timer to infinite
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
        if stats.files.is_empty() {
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

    // 1. Identify protected files matching current active engines
    let mut protected_paths = HashSet::new();

    collect_protected_paths(
        &state.engine.download_dir,
        state.engine.get_all_statistics().await,
        &mut protected_paths,
    );
    collect_protected_paths(
        &state.download_engine.download_dir,
        state.download_engine.get_all_statistics().await,
        &mut protected_paths,
    );

    clean_download_dirs(&download_dirs, &protected_paths, limit).await;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "Cache cleanup coordinates active-torrent filtering, directory traversal, and LRU eviction"
)]
async fn clean_download_dirs(
    download_dirs: &[std::path::PathBuf],
    protected_paths: &HashSet<std::path::PathBuf>,
    limit: u64,
) {
    // 2. Scan and Evict immediately based on age (30 days)
    let thirty_days = Duration::from_hours(720);
    let now = std::time::SystemTime::now();

    let mut files = Vec::new();
    let mut total_size = 0u64;

    for download_dir in download_dirs {
        if !download_dir.exists() {
            continue;
        }

        let mut entries = walkdir::WalkDir::new(download_dir).into_iter();

        loop {
            match entries.next() {
                Some(Ok(entry)) => {
                    if entry.file_type().is_file() {
                        let path = entry.path().to_path_buf();
                        if path
                            .components()
                            .any(|component| component.as_os_str() == ".metadata")
                        {
                            continue;
                        }
                        // Is protected?
                        let is_protected = protected_paths.contains(&path)
                            || protected_paths.iter().any(|p| path.starts_with(p));

                        if let Ok(metadata) = entry.metadata() {
                            let size = metadata.len();

                            if is_protected {
                                total_size += size;
                                continue;
                            }

                            if let Ok(modified) = metadata.modified() {
                                // Check AGE
                                let age = now
                                    .duration_since(modified)
                                    .unwrap_or(Duration::from_secs(0));
                                if age > thirty_days {
                                    info!("File older than 30 days, deleting: {:?}", path);
                                    if let Err(e) = tokio::fs::remove_file(&path).await {
                                        error!(
                                            "Failed to delete file {}: {}",
                                            path.file_name().map_or_else(
                                                || "<root>".to_owned(),
                                                |name| name.to_string_lossy().into_owned()
                                            ),
                                            e
                                        );
                                        // Count it in total size since we failed to delete?
                                        // Or ignore? Let's count it to be safe for cache limit.
                                        total_size += size;
                                    } else {
                                        // Successfully deleted, do not add to total_size
                                        // Try to clean empty parent dir
                                        if let Some(parent) = path.parent() {
                                            remove_empty_parents(parent, download_dir).await;
                                        }
                                    }
                                } else {
                                    // Keep for potentially size-based eviction
                                    total_size += size;
                                    files.push((path, size, modified));
                                }
                            } else {
                                // Could not read time, keep it but count size
                                total_size += size;
                                files.push((path, size, std::time::SystemTime::UNIX_EPOCH));
                            }
                        }
                    }
                }
                Some(Err(e)) => {
                    debug!("Error walking directory: {}", e);
                }
                None => break,
            }
        }
    }

    // 3. Size-based Eviction
    if limit > 0 && total_size > limit {
        info!(
            "Cache size {} exceeds limit {}. Cleaning up...",
            total_size, limit
        );

        // Sort by modification time (oldest first)
        files.sort_by_key(|a| a.2);

        let mut deleted_count = 0;
        let mut freed_space = 0;

        for (path, size, _) in files {
            if total_size <= limit {
                break;
            }

            if size > limit {
                info!(
                    "cache soft limit exceeded by single retained file: {:?} size={} limit={}",
                    path, size, limit
                );
                continue;
            }

            debug!("Deleting old file (size limit): {:?}", path);
            if let Err(e) = tokio::fs::remove_file(&path).await {
                error!(
                    "Failed to delete file {}: {}",
                    path.file_name().map_or_else(
                        || "<root>".to_owned(),
                        |name| name.to_string_lossy().into_owned()
                    ),
                    e
                );
            } else {
                total_size = total_size.saturating_sub(size);
                freed_space += size;
                deleted_count += 1;

                if let Some(parent) = path.parent()
                    && let Some(root) = download_dirs.iter().find(|root| path.starts_with(root))
                {
                    remove_empty_parents(parent, root).await;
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
        let file = std::fs::File::create(path).expect("create file");
        file.set_len(u64::try_from(len).expect("len fits in u64"))
            .expect("set len");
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
        // Protected total = 70; young unprotected = 10 + 50 + 40 = 100.
        // Total after expired removal = 170. With limit 115, deleting oldest
        // unprotected (almost_expired: 10 is oldest young, then oldest_young: 50)
        // brings total to 110 <= 115, keeping newest_young (40).
        clean_download_dirs(std::slice::from_ref(&root), &protected, 115).await;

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
    async fn clean_download_dirs_skips_single_file_larger_than_limit_and_handles_zero_limit() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("dl");
        let huge = root.join("huge.mkv");
        let small = root.join("small.mkv");
        let expired = root.join("old.mkv");

        write_file_with_age(&huge, 500, Duration::from_hours(20));
        write_file_with_age(&small, 40, Duration::from_hours(1));
        write_file_with_age(&expired, 20, Duration::from_hours(721));

        // limit = 0 (e.g., negative/NaN cache_size) still evicts expired files, skips size eviction
        // even for a 0-byte file (which satisfies size <= limit).
        let zero_byte = root.join("zero.bin");
        write_file_with_age(&zero_byte, 0, Duration::from_hours(1));
        clean_download_dirs(std::slice::from_ref(&root), &HashSet::new(), 0).await;
        assert!(!expired.exists());
        assert!(huge.exists());
        assert!(small.exists());
        assert!(zero_byte.exists(), "limit = 0 must skip size eviction");
        std::fs::remove_file(&zero_byte).expect("remove zero_byte");

        // Exact boundary: total_size == limit (540 == 540) must NOT evict anything.
        clean_download_dirs(std::slice::from_ref(&root), &HashSet::new(), 540).await;
        assert!(huge.exists());
        assert!(small.exists());

        // With limit = 100, huge (500 > 100) is skipped rather than deleted, while small (40) is deleted.
        clean_download_dirs(std::slice::from_ref(&root), &HashSet::new(), 100).await;
        assert!(
            huge.exists(),
            "single retained file larger than limit must be skipped"
        );
        assert!(
            !small.exists(),
            "smaller file must still be evicted while total_size > limit"
        );

        // Exact boundary: single file with size == limit (500 == 500) IS eligible for eviction when total_size > limit.
        let extra = root.join("extra.mkv");
        write_file_with_age(&extra, 1, Duration::from_hours(1));
        clean_download_dirs(std::slice::from_ref(&root), &HashSet::new(), 500).await;
        assert!(
            !huge.exists(),
            "file with size == limit must be evicted when total_size > limit"
        );
        assert!(extra.exists());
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
