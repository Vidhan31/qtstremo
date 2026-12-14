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

#[expect(
    clippy::too_many_lines,
    reason = "One scan pipeline: walk, then torrent/archive/local branches sharing resolve+insert"
)]
pub(crate) fn scan_background(root: String, index: LocalIndex, client: Client) -> JoinHandle<()> {
    let index_ref = index;

    task::spawn(async move {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<std::path::PathBuf>(128);

        task::spawn_blocking(move || {
            for entry in WalkDir::new(root) {
                match entry {
                    Ok(entry) => {
                        if entry.file_type().is_file()
                            && tx.blocking_send(entry.into_path()).is_err()
                        {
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
                                pending.push((
                                    items.len(),
                                    (name.clone(), meta.year, meta.type_.clone()),
                                ));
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
        let mut resolved: HashMap<ImdbKey, Option<String>> = HashMap::new();
        let mut lookups = futures_util::stream::iter(distinct_keys)
            .map(|key| {
                let client = client.clone();
                async move {
                    let imdb_id = match tokio::time::timeout(
                        IMDB_RESOLVE_TIMEOUT,
                        resolve_imdb(&client, &key.0, key.1, &key.2),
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
            resolved.insert(key, imdb_id);
        }

        // Phase 3: fill in the resolved ids and insert in walk order.
        for (item_index, key) in &pending {
            let imdb_id = resolved.get(key).cloned().unwrap_or_default();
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
    })
}
