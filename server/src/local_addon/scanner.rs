use crate::local_addon::index::{IndexItem, IndexPath, LocalIndex};
use crate::local_addon::parser::parse_filename;
use crate::local_addon::resolver::resolve_imdb;
use reqwest::Client;
use tokio::task::{self, JoinHandle};
use walkdir::WalkDir;

fn path_name_for_log(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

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

        let mut scanned_files: u64 = 0;
        let mut indexed_items: u64 = 0;
        let mut torrent_failures: u64 = 0;
        let mut archive_failures: u64 = 0;
        let mut unmatched_files: u64 = 0;

        while let Some(path) = rx.recv().await {
            scanned_files += 1;
            // Keep `path` as the native `PathBuf` all the way into the
            // index: a lossy String would lose non-UTF-8 filename
            // bytes and make the file unplayable.

            // Handle .torrent files
            if path.extension().is_some_and(|ext| ext == "torrent") {
                let bytes = match tokio::fs::read(&path).await {
                    Ok(bytes) => Some(bytes),
                    Err(error) => {
                        torrent_failures += 1;
                        tracing::warn!(file = %path_name_for_log(&path), error = %error, "failed to read local .torrent file");
                        None
                    }
                };
                if let Some(bytes) = bytes {
                    // Use local torrent parser
                    let torrent = match crate::local_addon::torrent::parse_torrent(&bytes) {
                        Ok(torrent) => Some(torrent),
                        Err(error) => {
                            torrent_failures += 1;
                            tracing::warn!(file = %path_name_for_log(&path), error = %error, "failed to parse local .torrent file");
                            None
                        }
                    };
                    if let Some(torrent) = torrent {
                        let info_hash = torrent.info_hash;
                        // Iterate files
                        for (idx, file) in torrent.files.iter().enumerate() {
                            let f_path = std::path::Path::new(&file.path);
                            if let Some(mut meta) = parse_filename(f_path) {
                                // Resolve IMDB
                                if let Some(name) = &meta.name {
                                    let type_ = meta.type_.clone();
                                    let year = meta.year;
                                    let imdb = resolve_imdb(&client, name, year, &type_).await;
                                    meta.imdb_id = imdb;
                                }

                                let item = IndexItem {
                                    id: format!("bt:{info_hash}"),
                                    imdb_id: meta.imdb_id.clone(),
                                    metadata: meta,
                                    path: IndexPath::Torrent(file.path.clone()),
                                    info_hash: Some(info_hash.clone()),
                                    file_idx: Some(idx),
                                };
                                index_ref.insert(item);
                                indexed_items += 1;
                            }
                        }
                    }
                }
            } else if crate::archives::is_archive(&path) {
                // Archive handling
                let reader = match crate::archives::get_archive_reader(&path).await {
                    Ok(reader) => Some(reader),
                    Err(error) => {
                        archive_failures += 1;
                        tracing::warn!(file = %path_name_for_log(&path), error = %error, "failed to open local archive");
                        None
                    }
                };
                let entries = match reader {
                    Some(reader) => match reader.list_files().await {
                        Ok(entries) => Some(entries),
                        Err(error) => {
                            archive_failures += 1;
                            tracing::warn!(file = %path_name_for_log(&path), error = %error, "failed to list local archive contents");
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
                        if let Some(mut meta) = parse_filename(f_path) {
                            // Resolve IMDB
                            if let Some(name) = &meta.name {
                                let imdb =
                                    resolve_imdb(&client, name, meta.year, &meta.type_).await;
                                meta.imdb_id = imdb;
                            }

                            let id = if let Some(ref imdb) = meta.imdb_id {
                                format!("local:{imdb}")
                            } else {
                                String::new()
                            };

                            let item = IndexItem {
                                id,
                                imdb_id: meta.imdb_id.clone(),
                                metadata: meta,
                                path: IndexPath::Archive {
                                    archive_path: path.clone(),
                                    internal_path: entry.path.clone(),
                                },
                                info_hash: None,
                                file_idx: None,
                            };
                            index_ref.insert(item);
                            indexed_items += 1;
                        }
                    }
                }
            } else if let Some(mut meta) = parse_filename(&path) {
                // Resolve IMDB (simple throttling might be needed in real env)
                if let Some(name) = &meta.name {
                    let imdb = resolve_imdb(&client, name, meta.year, &meta.type_).await;
                    meta.imdb_id = imdb;
                }

                // Allow insert() to handle local file ID generation (or set explicit local:imdb)
                let id = if let Some(ref imdb) = meta.imdb_id {
                    format!("local:{imdb}")
                } else {
                    String::new() // fallback in insert
                };

                let item = IndexItem {
                    id,
                    imdb_id: meta.imdb_id.clone(),
                    metadata: meta,
                    path: IndexPath::Local(path),
                    info_hash: None,
                    file_idx: None,
                };

                index_ref.insert(item);
                indexed_items += 1;
            } else {
                unmatched_files += 1;
            }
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
