use crate::local_addon::index::{IndexItem, IndexPath, LocalIndex};
use crate::local_addon::parser::parse_filename;
use crate::local_addon::resolver::resolve_imdb;
use futures_util::StreamExt;
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use tokio::task::{self, JoinHandle};
use walkdir::WalkDir;

fn path_name_for_log(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `IMDb` suggestion lookup identity: one request per distinct
/// (title, year, type) for the whole scan, however many files share it.
type ImdbKey = (String, Option<i32>, String);

/// Distinct-title `IMDb` lookups in flight at once. The suggestion
/// endpoint is a plain GET per title; the previous sequential loop
/// paid one HTTPS round-trip per *file*, so a season pack re-asked
/// the same title once per episode (hundreds of seconds over a
/// 1,000-file library at typical RTTs).
const IMDB_RESOLVE_CONCURRENCY: usize = 8;

/// Per-title deadline for one lookup, covering connect, send, and
/// response-body reading. The shared HTTP client only bounds connect
/// time, so without this a slow-drip body would stall the whole
/// scan's insert phase indefinitely; expiry degrades to the same
/// unresolved (`None`) outcome as any other request failure.
const IMDB_RESOLVE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

pub(crate) fn scan_background(root: String, index: LocalIndex, client: Client) -> JoinHandle<()> {
    task::spawn(async move {
        scan_with_resolver(root, index, move |title, year, kind| {
            let client = client.clone();
            async move { resolve_imdb(&client, &title, year, &kind).await }
        })
        .await;
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "One scan pipeline: walk, then torrent/archive/local branches sharing resolve+insert"
)]
async fn scan_with_resolver<F, Fut>(root: String, index_ref: LocalIndex, resolver: F)
where
    F: Fn(String, Option<i32>, String) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = Option<String>> + Send,
{
    let (tx, mut rx) = tokio::sync::mpsc::channel::<std::path::PathBuf>(128);

    task::spawn_blocking(move || {
        for entry in WalkDir::new(root) {
            match entry {
                Ok(entry) => {
                    if entry.file_type().is_file() && tx.blocking_send(entry.into_path()).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let name = error
                        .path()
                        .map_or_else(|| "<unknown>".to_owned(), path_name_for_log);
                    // `error` itself embeds the full path; log only the
                    // I/O kind and the sanitized basename above.
                    let error_kind = error
                        .io_error()
                        .map_or_else(|| "non-io".to_owned(), |io| format!("{:?}", io.kind()));
                    tracing::warn!(path = %name, error_kind = %error_kind, "local library walk failed for an entry");
                }
            }
        }
    });

    // Collect the walk first: IMDb resolution (the only network
    // step) then runs deduped and concurrently over distinct titles
    // in phase 2, while file processing and index insertion stay in
    // walk order exactly as the old sequential loop had them.
    let mut paths = Vec::new();
    while let Some(path) = rx.recv().await {
        paths.push(path);
    }
    let scanned_files = u64::try_from(paths.len()).unwrap_or(u64::MAX);

    let mut torrent_failures: u64 = 0;
    let mut archive_failures: u64 = 0;
    let mut unmatched_files: u64 = 0;

    // Phase 1: local processing only (read/parse/list + filename
    // parse). Items are built with `imdb_id` unset; every item that
    // needs an IMDb lookup is recorded in `pending`.
    // Keep `path` as the native `PathBuf` all the way into the
    // index: a lossy String would lose non-UTF-8 filename bytes and
    // make the file unplayable.
    let mut items: Vec<IndexItem> = Vec::new();
    let mut pending: Vec<(usize, ImdbKey)> = Vec::new();

    for path in &paths {
        // Handle .torrent files
        if path.extension().is_some_and(|ext| ext == "torrent") {
            let bytes = match tokio::fs::read(path).await {
                Ok(bytes) => Some(bytes),
                Err(error) => {
                    torrent_failures += 1;
                    tracing::warn!(file = %path_name_for_log(path), error = %error, "failed to read local .torrent file");
                    None
                }
            };
            if let Some(bytes) = bytes {
                // Use local torrent parser
                let torrent = match crate::local_addon::torrent::parse_torrent(&bytes) {
                    Ok(torrent) => Some(torrent),
                    Err(error) => {
                        torrent_failures += 1;
                        tracing::warn!(file = %path_name_for_log(path), error = %error, "failed to parse local .torrent file");
                        None
                    }
                };
                if let Some(torrent) = torrent {
                    let info_hash = torrent.info_hash;
                    // Iterate files
                    for (idx, file) in torrent.files.iter().enumerate() {
                        let f_path = std::path::Path::new(&file.path);
                        if let Some(meta) = parse_filename(f_path) {
                            if let Some(name) = &meta.name {
                                pending.push((
                                    items.len(),
                                    (name.clone(), meta.year, meta.type_.clone()),
                                ));
                            }
                            items.push(IndexItem {
                                id: format!("bt:{info_hash}"),
                                imdb_id: None,
                                metadata: meta,
                                path: IndexPath::Torrent(file.path.clone()),
                                info_hash: Some(info_hash.clone()),
                                file_idx: Some(idx),
                            });
                        }
                    }
                }
            }
        } else if crate::archives::is_archive(path) {
            // Archive handling
            let reader = match crate::archives::get_archive_reader(path).await {
                Ok(reader) => Some(reader),
                Err(error) => {
                    archive_failures += 1;
                    tracing::warn!(file = %path_name_for_log(path), error = %error, "failed to open local archive");
                    None
                }
            };
            let entries = match reader {
                Some(reader) => match reader.list_files().await {
                    Ok(entries) => Some(entries),
                    Err(error) => {
                        archive_failures += 1;
                        tracing::warn!(file = %path_name_for_log(path), error = %error, "failed to list local archive contents");
                        None
                    }
                },
                None => None,
            };
            if let Some(entries) = entries {
                for entry in entries {
                    // Skip directories
                    if entry.is_dir {
                        continue;
                    }

                    let f_path = std::path::Path::new(&entry.path);
                    if let Some(meta) = parse_filename(f_path) {
                        if let Some(name) = &meta.name {
                            pending
                                .push((items.len(), (name.clone(), meta.year, meta.type_.clone())));
                        }

                        items.push(IndexItem {
                            // Filled from the resolved IMDb id in
                            // phase 3 (empty stays the fallback the
                            // index insert handles, as before).
                            id: String::new(),
                            imdb_id: None,
                            metadata: meta,
                            path: IndexPath::Archive {
                                archive_path: path.clone(),
                                internal_path: entry.path.clone(),
                            },
                            info_hash: None,
                            file_idx: None,
                        });
                    }
                }
            }
        } else if let Some(meta) = parse_filename(path) {
            if let Some(name) = &meta.name {
                pending.push((items.len(), (name.clone(), meta.year, meta.type_.clone())));
            }

            items.push(IndexItem {
                // Filled from the resolved IMDb id in phase 3.
                id: String::new(),
                imdb_id: None,
                metadata: meta,
                path: IndexPath::Local(path.clone()),
                info_hash: None,
                file_idx: None,
            });
        } else {
            unmatched_files += 1;
        }
    }

    // Phase 2: resolve each distinct title once, with bounded
    // concurrency. Identical (title, year, type) across any number
    // of episodes/files costs exactly one request.
    let mut distinct_keys: Vec<ImdbKey> = Vec::new();
    let mut seen: HashSet<ImdbKey> = HashSet::new();
    for (_, key) in &pending {
        if seen.insert(key.clone()) {
            distinct_keys.push(key.clone());
        }
    }
    let mut resolved_ids: HashMap<ImdbKey, Option<String>> = HashMap::new();
    let mut lookups = futures_util::stream::iter(distinct_keys)
        .map(|key| {
            let resolver = resolver.clone();
            async move {
                let imdb_id = match tokio::time::timeout(
                    IMDB_RESOLVE_TIMEOUT,
                    resolver(key.0.clone(), key.1, key.2.clone()),
                )
                .await
                {
                    Ok(imdb_id) => imdb_id,
                    Err(_elapsed) => {
                        tracing::debug!(
                            title = %key.0,
                            "IMDb suggestion request timed out"
                        );
                        None
                    }
                };
                (key, imdb_id)
            }
        })
        .buffer_unordered(IMDB_RESOLVE_CONCURRENCY);
    while let Some((key, imdb_id)) = lookups.next().await {
        resolved_ids.insert(key, imdb_id);
    }

    // Phase 3: fill in the resolved ids and insert in walk order.
    for (item_index, key) in &pending {
        let imdb_id = resolved_ids.get(key).cloned().unwrap_or_default();
        let item = &mut items[*item_index];
        item.metadata.imdb_id.clone_from(&imdb_id);
        item.imdb_id.clone_from(&imdb_id);
        if item.id.is_empty()
            && let Some(imdb) = &imdb_id
        {
            item.id = format!("local:{imdb}");
        }
    }

    let indexed_items = u64::try_from(items.len()).unwrap_or(u64::MAX);
    for item in items {
        index_ref.insert(item);
    }

    tracing::info!(
        scanned_files,
        indexed_items,
        torrent_failures,
        archive_failures,
        unmatched_files,
        "Local Addon: Scan complete."
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use zip::write::SimpleFileOptions;

    fn write_zip(path: &std::path::Path, entries: &[&str]) {
        let file = std::fs::File::create(path).expect("create zip");
        let mut writer = zip::ZipWriter::new(file);
        for name in entries {
            if name.ends_with('/') {
                writer
                    .add_directory(*name, SimpleFileOptions::default())
                    .expect("add dir");
            } else {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .expect("start file");
                writer.write_all(b"data").expect("write entry");
            }
        }
        writer.finish().expect("finish zip");
    }

    #[tokio::test]
    async fn scan_deduplicates_imdb_lookups_keeps_bt_id_and_survives_corrupt_inputs() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path();

        // Three episodes of the same show must trigger exactly one IMDb lookup.
        std::fs::write(root.join("Example.Show.S01E01.1080p.mkv"), b"1").expect("ep1");
        std::fs::write(root.join("Example.Show.S01E02.1080p.mkv"), b"2").expect("ep2");
        std::fs::write(root.join("Example.Show.S01E03.1080p.mkv"), b"3").expect("ep3");
        // Unmatched non-media file.
        std::fs::write(root.join("notes.txt"), b"ignore").expect("notes");
        // Corrupt torrent and corrupt archive must not abort scanning.
        std::fs::write(root.join("broken.torrent"), b"not bencode").expect("bad torrent");
        std::fs::write(root.join("broken.zip"), b"not a zip").expect("bad zip");

        // Valid multi-file torrent containing one non-media file and one video.
        let info = b"d5:filesld6:lengthi10e4:pathl6:a.nfo!eed6:lengthi20e4:pathl20:Example.2020.720.mp4eee4:name4:pack12:piece lengthi16384e6:pieces20:01234567890123456789e";
        let mut torrent_bytes = b"d4:info".to_vec();
        torrent_bytes.extend_from_slice(info);
        torrent_bytes.push(b'e');
        std::fs::write(root.join("valid.torrent"), &torrent_bytes).expect("valid torrent");
        let expected_bt_id = format!(
            "bt:{}",
            hex::encode(crate::local_addon::torrent::sha1_digest(info))
        );

        // Valid zip with a directory entry and a movie entry.
        write_zip(
            &root.join("valid.zip"),
            &["Movies/", "Movies/Inception.2010.1080p.mkv"],
        );

        let calls: Arc<Mutex<Vec<ImdbKey>>> = Arc::new(Mutex::new(Vec::new()));
        let index = LocalIndex::new();
        let calls_ref = Arc::clone(&calls);

        scan_with_resolver(
            root.to_string_lossy().into_owned(),
            index.clone(),
            move |title, year, kind| {
                let calls_ref = Arc::clone(&calls_ref);
                async move {
                    calls_ref
                        .lock()
                        .expect("calls lock")
                        .push((title.clone(), year, kind));
                    if title.to_lowercase().contains("inception") {
                        Some("tt1375666".to_owned())
                    } else if title.to_lowercase().contains("example show") {
                        Some("tt0000001".to_owned())
                    } else {
                        Some("tt9999999".to_owned())
                    }
                }
            },
        )
        .await;

        let recorded = calls.lock().expect("calls lock");
        let show_lookups = recorded
            .iter()
            .filter(|(t, _, _)| t.to_lowercase().contains("example show"))
            .count();
        assert_eq!(
            show_lookups, 1,
            "duplicate episodes must resolve IMDb once, got calls: {recorded:?}"
        );
        drop(recorded);

        let items = index.items.read().expect("items lock");
        // All 3 episodes grouped under local:tt0000001.
        assert_eq!(
            items.get("local:tt0000001").map(Vec::len),
            Some(3),
            "keys: {:?}",
            items.keys().collect::<Vec<_>>()
        );
        // Archive entry indexed under local:tt1375666; directory skipped.
        let archive_items = items
            .get("local:tt1375666")
            .expect("archive movie must be indexed");
        assert_eq!(archive_items.len(), 1);
        assert!(matches!(
            &archive_items[0].path,
            IndexPath::Archive { internal_path, .. } if internal_path == "Movies/Inception.2010.1080p.mkv"
        ));
        // Torrent item keeps bt:{info_hash} id (not overwritten by local:{imdb}) and preserves original file_idx=1.
        let bt_items = items
            .get(&expected_bt_id)
            .expect("torrent item must keep bt: id");
        assert_eq!(bt_items.len(), 1);
        assert_eq!(bt_items[0].file_idx, Some(1));
        assert_eq!(bt_items[0].imdb_id.as_deref(), Some("tt9999999"));
        assert!(matches!(&bt_items[0].path, IndexPath::Torrent(p) if p == "Example.2020.720.mp4"));
    }

    #[tokio::test(start_paused = true)]
    async fn scan_degrades_gracefully_on_imdb_none_and_timeout() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path();

        std::fs::write(root.join("Unknown.Movie.2021.1080p.mkv"), b"1").expect("none movie");
        std::fs::write(root.join("Slow.Movie.2022.1080p.mkv"), b"2").expect("timeout movie");
        std::fs::write(root.join("Fast.Movie.2023.1080p.mkv"), b"3").expect("fast movie");

        let index = LocalIndex::new();
        scan_with_resolver(
            root.to_string_lossy().into_owned(),
            index.clone(),
            |title, _year, _kind| async move {
                let lower = title.to_lowercase();
                if lower.contains("slow") {
                    std::future::pending::<Option<String>>().await
                } else if lower.contains("fast") {
                    Some("tt1111111".to_owned())
                } else {
                    None
                }
            },
        )
        .await;

        let items = index.items.read().expect("items lock");
        let fast = items
            .get("local:tt1111111")
            .expect("fast movie resolves despite sibling timeout");
        assert_eq!(fast.len(), 1);
        assert_eq!(fast[0].imdb_id.as_deref(), Some("tt1111111"));

        let all_items: Vec<&IndexItem> = items.values().flat_map(|v| v.iter()).collect();
        assert_eq!(all_items.len(), 3, "all three files must still be indexed");
        let unresolved: Vec<&IndexItem> = all_items
            .into_iter()
            .filter(|item| item.imdb_id.is_none())
            .collect();
        assert_eq!(
            unresolved.len(),
            2,
            "both None and timed-out lookups must degrade to imdb_id=None"
        );
        for item in unresolved {
            assert!(
                !item.id.starts_with("local:tt"),
                "unresolved item must not receive a fabricated local:tt id: {}",
                item.id
            );
            assert!(item.metadata.imdb_id.is_none());
        }
    }
}
