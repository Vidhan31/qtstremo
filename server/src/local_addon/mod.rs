pub(crate) mod index;
pub(crate) mod manifest;
pub(crate) mod models;
pub(crate) mod parser;
pub(crate) mod resolver;
pub(crate) mod scanner;
pub(crate) mod torrent;

use self::manifest::get_manifest;
use self::models::{
    CatalogResponse, MetaDetail, MetaPreview, MetaResponse, MetaVideo, StreamBehaviorHints,
    StreamItem, StreamResponse, TorrentStreamRef,
};
use crate::state::AppState;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};

use self::index::IndexPath;
pub(crate) use self::index::LocalIndex;
pub(crate) use self::scanner::scan_background;

pub(crate) fn get_router() -> Router<AppState> {
    Router::new()
        .route("/manifest.json", get(handle_manifest))
        .route("/catalog/{type}/{id}", get(handle_catalog))
        .route("/catalog/{type}/{id}/{extra}", get(handle_catalog_extra))
        .route("/meta/{type}/{id}", get(handle_meta))
        .route("/stream/{type}/{id}", get(handle_stream))
}

async fn handle_manifest() -> Json<manifest::Manifest> {
    Json(get_manifest())
}

async fn handle_catalog(
    state: State<AppState>,
    path: Path<(String, String)>,
) -> Json<CatalogResponse> {
    let (type_, id_ext) = path.0;
    let id = id_ext.strip_suffix(".json").unwrap_or(&id_ext);
    dispatch_catalog(state, &type_, id, None)
}

async fn handle_catalog_extra(
    state: State<AppState>,
    Path((type_, id, extra_ext)): Path<(String, String, String)>,
) -> Json<CatalogResponse> {
    let extra = extra_ext.strip_suffix(".json").unwrap_or(&extra_ext);
    dispatch_catalog(state, &type_, &id, Some(extra))
}

fn dispatch_catalog(
    State(state): State<AppState>,
    type_: &str,
    _id: &str,
    _extra: Option<&str>,
) -> Json<CatalogResponse> {
    // Simple catalog: Return everything matching the type
    let items = state
        .local_index
        .items
        .read()
        .expect("local index items lock poisoned");
    let metas: Vec<MetaPreview> = items
        .values()
        .flatten()
        .filter(|item| item.metadata.type_ == type_)
        // De-duplicate by IMDB ID, falling back to the lossless
        // native path bytes so distinct non-UTF-8 files never merge.
        .fold(std::collections::HashMap::new(), |mut acc, item| {
            let key = item
                .imdb_id
                .clone()
                .map_or_else(|| item.path.cache_key(), String::into_bytes);
            acc.entry(key).or_insert(item);
            acc
        })
        .values()
        .map(|item| MetaPreview {
            id: item.id.clone(),
            r#type: item.metadata.type_.clone(),
            name: item
                .metadata
                .name
                .clone()
                .unwrap_or_else(|| "Unknown".to_string()),
            poster: None,
            description: format!("Local file: {}", item.path.display_path()),
        })
        .collect();

    Json(CatalogResponse { metas })
}

async fn handle_meta(
    State(state): State<AppState>,
    Path((type_, id_ext)): Path<(String, String)>,
) -> Json<MetaResponse> {
    let id = id_ext.strip_suffix(".json").unwrap_or(&id_ext).to_string();

    // Handle bt: prefix - query engine directly
    if id.starts_with("bt:") {
        let info_hash = id.strip_prefix("bt:").unwrap_or(&id).to_lowercase();
        if let Some(engine) = state.stream_engine().get_engine(&info_hash).await {
            let engine_stats = engine.get_statistics().await;
            let videos: Vec<MetaVideo> = engine_stats
                .files
                .iter()
                .enumerate()
                .map(|(idx, file)| MetaVideo {
                    id: format!("{id}:{idx}"),
                    title: Some(file.name.clone()),
                    released: Some("2020-01-01T00:00:00.000Z".to_string()),
                    season: None,
                    episode: None,
                    stream: Some(TorrentStreamRef {
                        info_hash: info_hash.clone(),
                        file_idx: idx,
                    }),
                })
                .collect();

            let meta = MetaDetail {
                id,
                r#type: type_,
                name: Some(if engine_stats.name.is_empty() {
                    "Torrent".to_string()
                } else {
                    engine_stats.name
                }),
                poster: None,
                description: Some("Torrent stream".to_string()),
                show_as_videos: Some(true),
                videos,
            };
            return Json(MetaResponse { meta: Some(meta) });
        }
        return Json(MetaResponse { meta: None });
    }

    // Handle local: prefix - use local index
    let items_map = state
        .local_index
        .items
        .read()
        .expect("local index items lock poisoned");
    if let Some(items) = items_map.get(&id)
        && let Some(first) = items.first()
    {
        // For series, we might want to list videos
        let videos: Vec<MetaVideo> = items
            .iter()
            .map(|it| {
                let season = it.metadata.season.unwrap_or(1);
                let episode = it
                    .metadata
                    .episode
                    .as_ref()
                    .and_then(|v| v.first().copied())
                    .unwrap_or(1);
                MetaVideo {
                    id: format!("{id}:{season}:{episode}"),
                    title: it.metadata.name.clone(),
                    season: Some(season),
                    episode: Some(episode),
                    released: Some(it.metadata.year.unwrap_or(2020).to_string()),
                    stream: None,
                }
            })
            .collect();

        let meta = MetaDetail {
            id,
            r#type: type_,
            name: first.metadata.name.clone(),
            poster: None,
            description: None,
            show_as_videos: None,
            videos,
        };
        return Json(MetaResponse { meta: Some(meta) });
    }
    Json(MetaResponse { meta: None })
}

async fn handle_stream(
    State(state): State<AppState>,
    Path((_type, id_ext)): Path<(String, String)>,
) -> Json<StreamResponse> {
    let id = id_ext.strip_suffix(".json").unwrap_or(&id_ext);

    let parts: Vec<&str> = id.split(':').collect();
    if parts.len() < 2 {
        return Json(StreamResponse {
            streams: Vec::new(),
        });
    }

    // Handle bt: prefix - query engine directly
    if parts[0] == "bt" {
        return stream_bt(&state, &parts).await;
    }

    // Handle local: prefix - use local index
    let base_id = format!("{}:{}", parts[0], parts[1]); // local:ttXXXX

    let matched_item = {
        let items_map = state
            .local_index
            .items
            .read()
            .expect("local index items lock poisoned");
        items_map.get(&base_id).and_then(|items| {
            let target_season = parts.get(2).and_then(|s| s.parse::<i32>().ok());
            let target_episode = parts.get(3).and_then(|s| s.parse::<i32>().ok());

            items
                .iter()
                .find(|it| {
                    if target_season.is_some() {
                        it.metadata.season == target_season
                            && it
                                .metadata
                                .episode
                                .as_ref()
                                .is_some_and(|e| e.contains(&target_episode.unwrap_or(1)))
                    } else {
                        true // Movie match
                    }
                })
                .cloned()
        })
    };

    if let Some(item) = matched_item {
        return Json(stream_local_item(&state, &item));
    }

    Json(StreamResponse {
        streams: Vec::new(),
    })
}

async fn stream_bt(state: &AppState, parts: &[&str]) -> Json<StreamResponse> {
    let info_hash = parts[1].to_lowercase();
    let file_idx: usize = parts.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);

    if let Some(engine) = state.stream_engine().get_engine(&info_hash).await {
        let engine_stats = engine.get_statistics().await;
        let file_name = engine_stats
            .files
            .get(file_idx)
            .map_or_else(|| "Unknown".to_string(), |f| f.name.clone());
        return Json(StreamResponse {
            streams: vec![StreamItem {
                title: file_name,
                info_hash: Some(info_hash),
                file_idx: Some(file_idx),
                url: None,
                behavior_hints: StreamBehaviorHints {
                    not_web_ready: false,
                    binge_group: None,
                },
            }],
        });
    }

    Json(StreamResponse {
        streams: Vec::new(),
    })
}

fn stream_local_item(
    state: &AppState,
    item: &crate::local_addon::index::IndexItem,
) -> StreamResponse {
    if let (Some(info_hash), Some(file_idx)) = (&item.info_hash, item.file_idx) {
        return StreamResponse {
            streams: vec![StreamItem {
                title: item
                    .metadata
                    .name
                    .clone()
                    .unwrap_or_else(|| "Torrent File".to_string()),
                info_hash: Some(info_hash.clone()),
                file_idx: Some(file_idx),
                url: None,
                behavior_hints: StreamBehaviorHints {
                    not_web_ready: false, // Can stream via enginefs
                    binge_group: None,
                },
            }],
        };
    }

    match &item.path {
        IndexPath::Archive {
            archive_path,
            internal_path,
        } => {
            // Use /zip/stream generic endpoint (works for all supported types via factory).
            // The archive path is percent-encoded from its native
            // bytes, so a non-UTF-8 archive filename survives intact.
            let url = format!(
                "{}/zip/stream?archive={}&file={}",
                state.base_url,
                percent_encode_path_bytes(
                    archive_path.as_os_str().as_encoded_bytes(),
                    SlashHandling::Encode,
                ),
                urlencoding::encode(internal_path)
            );

            StreamResponse {
                streams: vec![StreamItem {
                    title: item
                        .metadata
                        .name
                        .clone()
                        .unwrap_or_else(|| "Archive File".to_string()),
                    info_hash: None,
                    file_idx: None,
                    url: Some(url),
                    behavior_hints: StreamBehaviorHints {
                        not_web_ready: false, // It IS web ready via our HTTP proxy
                        binge_group: Some(format!("archive:{}", archive_path.to_string_lossy())),
                    },
                }],
            }
        }
        IndexPath::Local(path) => StreamResponse {
            streams: vec![StreamItem {
                title: "Local File".to_string(),
                info_hash: None,
                file_idx: None,
                url: Some(file_url_for_path(path)),
                behavior_hints: StreamBehaviorHints {
                    not_web_ready: true,
                    binge_group: None,
                },
            }],
        },
        // Torrent items are handled by the info_hash branch above;
        // without an engine reference there is nothing playable here.
        IndexPath::Torrent(_) => StreamResponse {
            streams: Vec::new(),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlashHandling {
    /// Keep `/` separators literal (path encoding).
    Keep,
    /// Encode `/` as `%2F` (single query-value encoding).
    Encode,
}

/// Percent-encodes raw path bytes, keeping unreserved characters
/// (and `/` separators in `SlashHandling::Keep` mode) literal.
/// Works on the native encoded bytes, so non-UTF-8 filename bytes
/// are preserved as `%XX` instead of being lossy-replaced.
fn percent_encode_path_bytes(bytes: &[u8], slash_handling: SlashHandling) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::with_capacity(bytes.len());
    for &byte in bytes {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            b'/' if slash_handling == SlashHandling::Keep => encoded.push('/'),
            _ => {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

/// Builds a `file://` URL for a native path, percent-encoding its
/// original bytes so non-UTF-8 filenames (e.g. Latin-1 `Caf\xE9...`)
/// still resolve to the file on disk.
fn file_url_for_path(path: &std::path::Path) -> String {
    if let Ok(url) = url::Url::from_file_path(path) {
        return url.to_string();
    }
    // Relative paths (and anything `Url` rejects): encode the
    // native bytes ourselves instead of a lossy string.
    format!(
        "file://{}",
        percent_encode_path_bytes(path.as_os_str().as_encoded_bytes(), SlashHandling::Keep,)
    )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::{SlashHandling, file_url_for_path, percent_encode_path_bytes};
    #[cfg(unix)]
    use std::path::PathBuf;

    #[cfg(unix)]
    #[test]
    fn file_url_preserves_non_utf8_filename_bytes() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};

        let absolute = PathBuf::from(OsString::from_vec(b"/tmp/Caf\xE9.2010.mkv".to_vec()));
        assert_eq!(
            file_url_for_path(&absolute),
            "file:///tmp/Caf%E9.2010.mkv",
            "the original 0xE9 byte must survive as %E9, not a lossy replacement"
        );

        let relative = PathBuf::from(OsString::from_vec(b"Caf\xE9.mkv".to_vec()));
        assert_eq!(file_url_for_path(&relative), "file://Caf%E9.mkv");
    }

    #[cfg(unix)]
    #[test]
    fn file_url_encodes_spaces_in_absolute_paths() {
        assert_eq!(
            file_url_for_path(std::path::Path::new("/tmp/my movie.mkv")),
            "file:///tmp/my%20movie.mkv"
        );
    }

    #[cfg(unix)]
    #[test]
    fn archive_query_encoding_preserves_non_utf8_bytes() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};

        let archive = PathBuf::from(OsString::from_vec(b"/tmp/Caf\xE9.zip".to_vec()));
        assert_eq!(
            percent_encode_path_bytes(
                archive.as_os_str().as_encoded_bytes(),
                SlashHandling::Encode
            ),
            "%2Ftmp%2FCaf%E9.zip"
        );
    }
}
