use crate::archives::ArchiveSession;
use crate::error::AppError;
use crate::routes::{compat, parse_range};
use crate::state::AppState;
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, RawQuery, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use enginefs::backend::TorrentHandle;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

#[derive(Serialize)]
struct CreateResponse {
    key: String,
}

/// Percent-decoded values from the raw `/stream` query string. The
/// `archive` value is kept as bytes: the local addon percent-encodes the
/// archive path's native bytes, so a non-UTF-8 filename (e.g. byte
/// `0xE9` encoded as `%E9`) cannot survive a `String` round-trip.
#[derive(Default)]
struct StreamParams {
    /// Session key from a prior `/create` (or a `torrent:<hash>/<path>` key).
    key: Option<String>,
    /// Direct local archive path (used by the local addon, which never goes
    /// through `/create`). Resolved to a session on demand below.
    archive: Option<Vec<u8>>,
    file: Option<String>,
}

/// Percent-decode a query value to raw bytes. `+` decodes to a space,
/// matching the form-encoding semantics the previous serde `Query`
/// extraction applied; malformed `%` sequences pass through literally.
fn percent_decode_bytes(value: &str) -> Vec<u8> {
    fn hex_value(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len()
                && let (Some(high), Some(low)) =
                    (hex_value(bytes[index + 1]), hex_value(bytes[index + 2])) =>
            {
                decoded.push((high << 4) | low);
                index += 3;
            }
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    decoded
}

/// Parse the raw (still percent-encoded) query string into the stream
/// parameters. The first occurrence of each key wins.
fn parse_stream_params(raw_query: Option<&str>) -> StreamParams {
    let mut params = StreamParams::default();
    let Some(raw_query) = raw_query else {
        return params;
    };
    for pair in raw_query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let decoded = percent_decode_bytes(value);
        match name {
            "key" if params.key.is_none() => {
                params.key = Some(String::from_utf8_lossy(&decoded).into_owned());
            }
            "archive" if params.archive.is_none() => {
                params.archive = Some(decoded);
            }
            "file" if params.file.is_none() => {
                params.file = Some(String::from_utf8_lossy(&decoded).into_owned());
            }
            _ => {}
        }
    }
    params
}

/// Build a path from percent-decoded archive bytes, preserving the
/// native encoding on Unix. Other platforms fall back to lossy UTF-8,
/// which is exact for the UTF-8 paths Windows can represent anyway.
fn path_from_archive_bytes(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(bytes.to_vec()))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

#[derive(Deserialize)]
struct CreateQuery {
    lz: Option<String>,
}

#[derive(Debug)]
struct ArchiveCreateRequest {
    urls: Vec<String>,
    file_idx: Option<usize>,
    file_must_include: Vec<String>,
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/create",
            get(create_session_auto).post(create_session_auto),
        )
        .route(
            "/create/{key}",
            get(create_session_with_key).post(create_session_with_key),
        )
        .route("/stream", get(stream_content_query))
        .route("/stream/{key}", get(stream_redirection))
        .route("/stream/{key}/{*file}", get(stream_content_path))
}

/// Origin only: archive/download URLs routinely carry tokens or signatures
/// in the path and query, and these lines land in shareable server logs.
fn archive_url_for_log(url: &str) -> String {
    url::Url::parse(url).map_or_else(
        |_| "<invalid-url>".to_owned(),
        |parsed| parsed.origin().ascii_serialization(),
    )
}

fn path_name_for_log(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

enum ResolvedArchivePath {
    Local(PathBuf),
    Temp(tempfile::NamedTempFile),
}

impl ResolvedArchivePath {
    fn path(&self) -> &std::path::Path {
        match self {
            Self::Local(path) => path.as_path(),
            Self::Temp(temp) => temp.path(),
        }
    }

    fn into_session_path(self) -> Result<(PathBuf, bool), StatusCode> {
        match self {
            Self::Local(path) => Ok((path, false)),
            Self::Temp(temp) => {
                let (_file, path) = temp.keep().map_err(|e| {
                    tracing::error!("Failed to persist temp file: {}", e);
                    StatusCode::INTERNAL_SERVER_ERROR
                })?;
                Ok((path, true))
            }
        }
    }
}

async fn resolve_path(
    client: &reqwest::Client,
    url: &str,
    cache_dir: &std::path::Path,
) -> Result<ResolvedArchivePath, StatusCode> {
    if url.starts_with("http://") || url.starts_with("https://") {
        let log_url = archive_url_for_log(url);
        tracing::info!("Downloading archive from URL: {log_url}");
        let response = client.get(url).send().await.map_err(|e| {
            tracing::error!("Failed to fetch URL {log_url}: {}", e.without_url());
            StatusCode::BAD_REQUEST
        })?;

        if !response.status().is_success() {
            tracing::error!("URL {log_url} returned status {}", response.status());
            return Err(StatusCode::NOT_FOUND);
        }

        let mut content = response.bytes_stream();
        tokio::fs::create_dir_all(cache_dir).await.map_err(|e| {
            tracing::error!("Failed to create archive cache dir: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        let temp_file = tempfile::NamedTempFile::new_in(cache_dir).map_err(|e| {
            tracing::error!("Failed to create temp file: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        let file = temp_file.as_file().try_clone().map_err(|e| {
            tracing::error!("Failed to clone temp file handle: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        let mut async_file = tokio::fs::File::from_std(file);

        while let Some(chunk) = content.next().await {
            let chunk = chunk.map_err(|e| {
                tracing::error!("Download stream error: {}", e);
                StatusCode::BAD_GATEWAY
            })?;
            async_file.write_all(&chunk).await.map_err(|e| {
                tracing::error!("Failed to write to temp file: {}", e);
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
        }
        async_file.flush().await.map_err(|e| {
            tracing::error!("Failed to flush temp file: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        drop(async_file);

        tracing::info!(
            "Downloaded {log_url} to {}",
            path_name_for_log(temp_file.path())
        );
        Ok(ResolvedArchivePath::Temp(temp_file))
    } else {
        let path = PathBuf::from(url);
        if !path.exists() {
            // It might be a valid local path for some setups, but we generally expect existence
            // For torrent relative paths, this function is used by 'create' which assumes local or http.
            return Err(StatusCode::NOT_FOUND);
        }
        Ok(ResolvedArchivePath::Local(path))
    }
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawArchivePayload {
    Array(Vec<RawArchiveItem>),
    Object {
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        urls: Vec<RawArchiveItem>,
        #[serde(rename = "fileIdx")]
        file_idx: Option<usize>,
        #[serde(rename = "fileMustInclude", default)]
        file_must_include: Vec<String>,
    },
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
enum RawArchiveItem {
    Direct(String),
    Obj { url: String },
    Array(Vec<String>),
}

impl RawArchiveItem {
    fn into_url(self) -> Option<String> {
        match self {
            Self::Direct(s) => Some(s),
            Self::Obj { url } => Some(url),
            Self::Array(arr) => arr.into_iter().next(),
        }
    }
}

fn parse_create_request(
    lz: Option<String>,
    body: &axum::body::Bytes,
) -> Result<ArchiveCreateRequest, AppError> {
    let payload: RawArchivePayload = if let Some(lz) = lz {
        let utf16 = lz_str::decompress_from_encoded_uri_component(&lz)
            .ok_or_else(|| AppError::bad_request("Failed to decompress lz payload"))?;
        let json = String::from_utf16(&utf16)
            .map_err(|_| AppError::bad_request("Invalid UTF-16 in lz payload"))?;
        serde_json::from_str(&json)
            .map_err(|err| AppError::bad_request(format!("Invalid lz JSON payload: {err}")))?
    } else if body.is_empty() {
        return Err(AppError::bad_request("Missing archive create payload"));
    } else {
        serde_json::from_slice(body)
            .map_err(|err| AppError::bad_request(format!("Invalid JSON payload: {err}")))?
    };

    let request = match payload {
        RawArchivePayload::Array(items) => ArchiveCreateRequest {
            urls: items
                .into_iter()
                .filter_map(RawArchiveItem::into_url)
                .collect(),
            file_idx: None,
            file_must_include: Vec::new(),
        },
        RawArchivePayload::Object {
            url,
            urls,
            file_idx,
            file_must_include,
        } => {
            let mut resolved_urls: Vec<String> = urls
                .into_iter()
                .filter_map(RawArchiveItem::into_url)
                .collect();
            if resolved_urls.is_empty()
                && let Some(u) = url
            {
                resolved_urls.push(u);
            }
            ArchiveCreateRequest {
                urls: resolved_urls,
                file_idx,
                file_must_include,
            }
        }
    };

    Ok(request)
}

fn archive_cache_config(
    settings: &crate::routes::system::ServerSettings,
) -> crate::archives::CacheConfig {
    crate::archives::CacheConfig {
        cache_dir: Some(std::path::PathBuf::from(&settings.cache_root)),
    }
}

async fn select_archive_file(
    state: &AppState,
    path: &std::path::Path,
    request: &ArchiveCreateRequest,
) -> Result<Option<String>, StatusCode> {
    let settings = state.settings.read().await;
    let cache_config = archive_cache_config(&settings);
    drop(settings);

    let reader = crate::archives::get_archive_reader_with_config(path, cache_config)
        .await
        .map_err(|err| {
            tracing::error!(path = %path_name_for_log(path), error = %err, "failed to create archive reader");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let entries = reader.list_files().await.map_err(|err| {
        tracing::error!(path = %path_name_for_log(path), error = %err, "failed to list archive files");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let files = entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .enumerate()
        .map(|(index, entry)| compat::FileCandidate {
            index,
            name: &entry.path,
            length: entry.size,
        })
        .collect::<Vec<_>>();

    if files.is_empty() {
        return Ok(None);
    }

    let requested_idx = request
        .file_idx
        .map_or_else(|| "-1".to_string(), |idx| idx.to_string());
    let selected_idx = compat::resolve_file_idx(&requested_idx, &files, &request.file_must_include)
        .map_err(|err| {
            tracing::warn!(error = %err, "failed to resolve archive file");
            StatusCode::NOT_FOUND
        })?;
    Ok(files
        .into_iter()
        .find(|file| file.index == selected_idx)
        .map(|file| file.name.to_owned()))
}

async fn create_session_auto(
    State(state): State<AppState>,
    method: Method,
    Query(query): Query<CreateQuery>,
    body: axum::body::Bytes,
) -> Response {
    let key = Uuid::new_v4().to_string();
    create_session_internal(state, key, method, query, body).await
}

async fn create_session_with_key(
    State(state): State<AppState>,
    Path(key): Path<String>,
    method: Method,
    Query(query): Query<CreateQuery>,
    body: axum::body::Bytes,
) -> Response {
    create_session_internal(state, key, method, query, body).await
}

async fn create_session_internal(
    state: AppState,
    key: String,
    method: Method,
    query: CreateQuery,
    body: axum::body::Bytes,
) -> Response {
    let payload = match parse_create_request(query.lz, &body) {
        Ok(payload) => payload,
        Err(err) => return err.into_response(),
    };

    if payload.urls.len() > 1 {
        tracing::warn!(
            key = %key,
            url_count = payload.urls.len(),
            "multi-volume archive compatibility requested but not implemented"
        );
        return (
            StatusCode::NOT_IMPLEMENTED,
            "Multi-volume archive streaming is not implemented",
        )
            .into_response();
    }

    let Some(url) = payload.urls.first() else {
        return (StatusCode::BAD_REQUEST, "No archive URL provided").into_response();
    };

    let cache_dir = {
        let settings = state.settings.read().await;
        std::path::PathBuf::from(&settings.cache_root)
    };
    let resolved = match resolve_path(&state.http_client, url, &cache_dir).await {
        Ok(res) => res,
        Err(status) => return (status, "Failed to resolve archive URL").into_response(),
    };

    let selected_file = match select_archive_file(&state, resolved.path(), &payload).await {
        Ok(file) => file,
        Err(status) => return (status, "Failed to select archive file").into_response(),
    };

    let (path, is_temp) = match resolved.into_session_path() {
        Ok(res) => res,
        Err(status) => return (status, "Failed to persist archive file").into_response(),
    };

    let now = std::time::Instant::now();
    state.archive_cache.insert(
        key.clone(),
        ArchiveSession {
            path,
            selected_file: selected_file.clone(),
            created: now,
            last_accessed: now,
            is_temp,
        },
    );

    if method == Method::GET
        && let Some(file) = selected_file
    {
        return Redirect::temporary(&format!(
            "./stream/{}/{}",
            urlencoding::encode(&key),
            encode_path_segments(&file)
        ))
        .into_response();
    }

    Json(CreateResponse { key }).into_response()
}

/// Resolve a direct local archive path to a session key, reusing the session
/// for that path when one exists (the local addon streams the same archive
/// repeatedly). Mirrors the local-path branch of `resolve_path` used by
/// `/create`; the path must exist as a file.
///
/// Direct-path serving intentionally mirrors `/create` and is required by
/// the local addon, which streams without creating a session. The standalone
/// server is unauthenticated and LAN-trusted for casting, so restricting this
/// route alone would not change that policy. The behavior is pinned by
/// `streams_archive_entry_by_direct_path`; revisit it with `/create`'s policy.
fn get_or_create_archive_session(state: &AppState, path: PathBuf) -> Result<String, StatusCode> {
    if !path.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    // Collect the key first: `get_mut` while iterating would try to lock a
    // shard the iterator already holds, deadlocking the handler.
    let existing_key = {
        state
            .archive_cache
            .iter()
            .find(|entry| entry.value().path == path)
            .map(|entry| entry.key().clone())
    };
    if let Some(key) = existing_key {
        if let Some(mut session) = state.archive_cache.get_mut(&key) {
            session.last_accessed = std::time::Instant::now();
        }
        return Ok(key);
    }
    let key = Uuid::new_v4().to_string();
    let now = std::time::Instant::now();
    state.archive_cache.insert(
        key.clone(),
        ArchiveSession {
            path,
            selected_file: None,
            created: now,
            last_accessed: now,
            is_temp: false,
        },
    );
    Ok(key)
}

async fn stream_content_query(
    State(state): State<AppState>,
    headers: header::HeaderMap,
    RawQuery(raw_query): RawQuery,
) -> Result<Response, StatusCode> {
    // Parse the raw query manually: serde's `Query<String>` cannot
    // reconstruct a non-UTF-8 archive path from its percent-encoded
    // bytes, so `archive=` is decoded to bytes first (see StreamParams).
    let params = parse_stream_params(raw_query.as_deref());
    let key = match (&params.key, &params.archive) {
        (Some(key), _) => key.clone(),
        (None, Some(archive)) => {
            get_or_create_archive_session(&state, path_from_archive_bytes(archive))?
        }
        (None, None) => return Err(StatusCode::BAD_REQUEST),
    };
    let file = if let Some(file) = params.file {
        file
    } else {
        let session = state.archive_cache.get(&key).ok_or(StatusCode::NOT_FOUND)?;
        session.selected_file.clone().ok_or(StatusCode::NOT_FOUND)?
    };
    stream_file(&state, &key, &file, &headers).await
}

async fn stream_content_path(
    State(state): State<AppState>,
    headers: header::HeaderMap,
    Path((key, file)): Path<(String, String)>,
) -> Result<Response, StatusCode> {
    stream_file(&state, &key, &file, &headers).await
}

async fn stream_redirection(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Response, StatusCode> {
    let session = state.archive_cache.get(&key).ok_or(StatusCode::NOT_FOUND)?;
    if let Some(file) = &session.selected_file {
        Ok(Redirect::temporary(&format!(
            "./{}/{}",
            urlencoding::encode(&key),
            encode_path_segments(file)
        ))
        .into_response())
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

fn encode_path_segments(path: &str) -> String {
    path.split('/')
        .map(|segment| urlencoding::encode(segment).into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

struct BackendStreamWrapper(Box<dyn enginefs::backend::FileStreamTrait>);

impl tokio::io::AsyncRead for BackendStreamWrapper {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncSeek for BackendStreamWrapper {
    fn start_seek(
        mut self: std::pin::Pin<&mut Self>,
        position: std::io::SeekFrom,
    ) -> std::io::Result<()> {
        std::pin::Pin::new(&mut self.0).start_seek(position)
    }

    fn poll_complete(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<u64>> {
        std::pin::Pin::new(&mut self.0).poll_complete(cx)
    }
}

async fn open_archive_reader(
    state: &AppState,
    key: &str,
) -> Result<Box<dyn crate::archives::ArchiveReader>, StatusCode> {
    if let Some(rest) = key.strip_prefix("torrent:") {
        let parts: Vec<&str> = rest.splitn(2, '/').collect();
        if parts.len() < 2 {
            return Err(StatusCode::BAD_REQUEST);
        }
        let hash_part = parts[0];
        let archive_internal_path = parts[1];

        let engine_instance = state
            .engine
            .get_engine(hash_part)
            .await
            .ok_or(StatusCode::NOT_FOUND)?;
        let handle = &engine_instance.handle;
        let torrent_stats = handle.stats().await;
        let idx = torrent_stats
            .files
            .iter()
            .position(|f| f.name == archive_internal_path)
            .ok_or(StatusCode::NOT_FOUND)?;

        let reader = handle
            .get_file_reader(
                idx,
                0,
                7,
                None,
                enginefs::backend::priorities::PlaybackIntent::DirectInitial,
            )
            .await
            .map_err(|e| {
                tracing::error!("Failed to get file stream: {}", e);
                StatusCode::INTERNAL_SERVER_ERROR
            })?;

        // The factory matches on the bare extension (`zip`/`7z`), so
        // pass only the extension of the entry inside the torrent —
        // the full internal path would never match.
        let extension = archive_internal_path
            .rsplit('.')
            .next()
            .filter(|ext| !ext.is_empty() && !ext.contains('/'))
            .unwrap_or_default();
        return crate::archives::get_archive_reader_from_stream(
            Box::new(BackendStreamWrapper(reader)),
            extension,
        )
        .map_err(|e| {
            tracing::error!("Failed to create stream reader: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        });
    }

    let settings = state.settings.read().await;
    let cache_config = archive_cache_config(&settings);
    drop(settings);

    let mut session = state
        .archive_cache
        .get_mut(key)
        .ok_or(StatusCode::NOT_FOUND)?;
    session.last_accessed = std::time::Instant::now();
    let path = session.path.clone();
    drop(session);

    crate::archives::get_archive_reader_with_config(&path, cache_config)
        .await
        .map_err(|e| {
            tracing::error!(
                "Failed to create reader for {}: {}",
                path_name_for_log(&path),
                e
            );
            StatusCode::INTERNAL_SERVER_ERROR
        })
}

async fn stream_file(
    state: &AppState,
    key: &str,
    file_path_in_archive: &str,
    headers: &header::HeaderMap,
) -> Result<Response, StatusCode> {
    let archive_reader = open_archive_reader(state, key).await?;

    let entry_name = path_name_for_log(std::path::Path::new(file_path_in_archive));
    let mut reader = archive_reader
        .open_file(file_path_in_archive)
        .await
        .map_err(|error| {
            tracing::warn!(entry = %entry_name, error = %error, "archive entry not found or failed to open");
            StatusCode::NOT_FOUND
        })?;

    let file_size = reader
        .seek(tokio::io::SeekFrom::End(0))
        .await
        .map_err(|error| {
            tracing::error!(entry = %entry_name, error = %error, "failed to seek archive entry to end");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let mut start = 0;
    let mut end = file_size.saturating_sub(1);
    let mut is_partial = false;

    if let Some(range_header) = headers.get(header::RANGE).and_then(|h| h.to_str().ok())
        && let Some(parsed) = parse_range(range_header, file_size)
    {
        start = parsed.0;
        end = parsed.1;
        is_partial = true;
    }
    if !is_partial
        && let Some(range_header) = headers.get(header::RANGE).and_then(|h| h.to_str().ok())
    {
        tracing::debug!(entry = %entry_name, range = %range_header, "ignoring invalid Range header; serving the full entry");
    }

    reader
        .seek(tokio::io::SeekFrom::Start(start))
        .await
        .map_err(|error| {
            tracing::error!(entry = %entry_name, error = %error, "failed to seek archive entry to range start");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    // Zero-size entry without a Range: end saturates to 0, so the
    // inclusive-range arithmetic would claim one byte that does not
    // exist. Nonempty entries and parsed ranges keep the usual math
    // (parse_range already returns None for size 0).
    let len = if file_size == 0 { 0 } else { end - start + 1 };
    if len == 0 {
        // An empty response must not mask a failed extraction: probe
        // one byte so a recorded reader error (e.g. corrupt local
        // headers failing in the extraction task) surfaces as 500,
        // and an in-flight extraction is waited out. A complete empty
        // entry answers Ok(0) here.
        let mut probe = [0_u8; 1];
        reader
            .read(&mut probe)
            .await
            .map_err(|error| {
                tracing::error!(entry = %entry_name, error = %error, "failed to probe empty archive entry");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
    }

    let limited_reader = reader.take(len);

    let stream = ReaderStream::new(limited_reader);
    let body = Body::from_stream(stream);

    let mime = mime_guess::from_path(file_path_in_archive).first_or_octet_stream();
    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::ACCEPT_RANGES, "bytes")
        .header("transferMode.dlna.org", compat::DLNA_TRANSFER_MODE)
        .header("contentFeatures.dlna.org", compat::DLNA_CONTENT_FEATURES)
        .header(header::CONTENT_LENGTH, len);

    if is_partial {
        builder = builder.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{file_size}"),
        );
    } else {
        builder = builder.status(StatusCode::OK);
    }

    builder.body(body).map_err(|error| {
        tracing::error!(entry = %entry_name, error = %error, "failed to build archive entry response");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::system::ServerSettings;

    fn crc32(data: &[u8]) -> u32 {
        let mut table = [0_u32; 256];
        for (index, entry) in table.iter_mut().enumerate() {
            let mut crc = u32::try_from(index).expect("crc table index fits in u32");
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    0xEDB8_8320 ^ (crc >> 1)
                } else {
                    crc >> 1
                };
            }
            *entry = crc;
        }
        let mut crc = 0xFFFF_FFFF_u32;
        for byte in data {
            let index = usize::try_from((crc ^ u32::from(*byte)) & 0xFF).unwrap_or_default();
            crc = table[index] ^ (crc >> 8);
        }
        crc ^ 0xFFFF_FFFF
    }

    fn stored_zip(entry_name: &str, content: &[u8]) -> Vec<u8> {
        let crc = crc32(content);
        let name = entry_name.as_bytes();
        let size = u32::try_from(content.len()).expect("entry fits in u32");
        let name_len = u16::try_from(name.len()).expect("name fits in u16");

        let mut local = Vec::new();
        local.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
        local.extend_from_slice(&20_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&crc.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&name_len.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(name);
        local.extend_from_slice(content);

        let central_offset = u32::try_from(local.len()).expect("archive fits in u32");
        let mut central = Vec::new();
        central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(name);

        let central_size = u32::try_from(central.len()).expect("central dir fits in u32");
        local.extend_from_slice(&central);
        local.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&1_u16.to_le_bytes());
        local.extend_from_slice(&1_u16.to_le_bytes());
        local.extend_from_slice(&central_size.to_le_bytes());
        local.extend_from_slice(&central_offset.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local
    }

    async fn spawn_archive_router(state: AppState) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let app = router().with_state(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    async fn test_state(temp: &tempfile::TempDir) -> AppState {
        let settings = ServerSettings {
            cache_root: temp.path().join("cache").to_string_lossy().into_owned(),
            ..ServerSettings::default()
        };
        AppState::test_app_state(
            temp.path().join("engine"),
            settings,
            temp.path().join("config"),
        )
        .await
    }

    #[test]
    fn percent_decode_bytes_handles_plus_hex_case_raw_bytes_and_malformed_escapes() {
        assert_eq!(percent_decode_bytes("a+b%20c"), b"a b c");
        assert_eq!(percent_decode_bytes("%e9%E9%00"), [0xE9, 0xE9, 0x00]);
        assert_eq!(percent_decode_bytes("%ZZ%A%"), b"%ZZ%A%");
        assert_eq!(percent_decode_bytes("100%"), b"100%");
        assert_eq!(percent_decode_bytes("%2"), b"%2");
    }

    #[test]
    fn parse_stream_params_first_key_wins_and_preserves_archive_bytes() {
        assert!(parse_stream_params(None).key.is_none());

        let params = parse_stream_params(Some(
            "bare&unknown=1&key=first&key=second&archive=%E9.zip&archive=second.zip&file=a+b.txt&file=ignored.txt",
        ));
        assert_eq!(params.key.as_deref(), Some("first"));
        assert_eq!(params.archive.as_deref(), Some(&b"\xE9.zip"[..]));
        assert_eq!(params.file.as_deref(), Some("a b.txt"));
    }

    #[test]
    fn parse_create_request_covers_shapes_precedence_and_errors() {
        assert!(parse_create_request(None, &axum::body::Bytes::new()).is_err());
        assert!(parse_create_request(None, &axum::body::Bytes::from_static(b"{bad")).is_err());
        assert!(
            parse_create_request(Some("!!!not-lz!!!".to_owned()), &axum::body::Bytes::new())
                .is_err()
        );

        // Array shape: string, {url}, nested array (first item wins), empty nested array dropped.
        let arr_body = axum::body::Bytes::from_static(
            br#"["/a.zip", {"url": "/b.zip"}, ["/c.zip", "/mirror.zip"], []]"#,
        );
        let parsed = parse_create_request(None, &arr_body).expect("array payload");
        assert_eq!(parsed.urls, vec!["/a.zip", "/b.zip", "/c.zip"]);
        assert_eq!(parsed.file_idx, None);
        assert_eq!(parsed.file_must_include, Vec::<String>::new());

        // Object with both urls and url: non-empty urls wins.
        let obj_both = axum::body::Bytes::from_static(
            br#"{"url":"/fallback.zip","urls":["/primary.zip"],"fileIdx":2,"fileMustInclude":[".mkv"]}"#,
        );
        let parsed = parse_create_request(None, &obj_both).expect("object payload");
        assert_eq!(parsed.urls, vec!["/primary.zip"]);
        assert_eq!(parsed.file_idx, Some(2));
        assert_eq!(parsed.file_must_include, vec![".mkv"]);

        // Object with empty urls falls back to url.
        let obj_fallback = axum::body::Bytes::from_static(br#"{"url":"/fallback.zip","urls":[]}"#);
        let parsed = parse_create_request(None, &obj_fallback).expect("fallback payload");
        assert_eq!(parsed.urls, vec!["/fallback.zip"]);

        // lz query overrides non-empty invalid body.
        let compressed = lz_str::compress_to_encoded_uri_component(r#"["/from-lz.zip"]"#);
        let parsed = parse_create_request(Some(compressed), &axum::body::Bytes::from_static(b"{"))
            .expect("lz payload");
        assert_eq!(parsed.urls, vec!["/from-lz.zip"]);
    }

    #[test]
    fn archive_url_for_log_strips_secrets_and_encode_path_segments_keeps_slashes() {
        assert_eq!(
            archive_url_for_log("https://user:pass@example.com:8443/path/a.zip?token=secret#frag"),
            "https://example.com:8443"
        );
        assert_eq!(archive_url_for_log("not a url"), "<invalid-url>");
        assert_eq!(
            encode_path_segments("dir name/file #1?.txt"),
            "dir%20name/file%20%231%3F.txt"
        );
    }

    #[tokio::test]
    async fn get_or_create_archive_session_reuses_key_and_refreshes_last_accessed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let file_path = temp.path().join("reuse.zip");
        std::fs::write(&file_path, stored_zip("a.txt", b"abc")).expect("write zip");
        let state = test_state(&temp).await;

        let first_key =
            get_or_create_archive_session(&state, file_path.clone()).expect("first key");
        let old_ts = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(60))
            .expect("old instant");
        state
            .archive_cache
            .get_mut(&first_key)
            .expect("session exists")
            .last_accessed = old_ts;

        let second_key = get_or_create_archive_session(&state, file_path).expect("second key");
        assert_eq!(first_key, second_key);
        let updated_ts = state
            .archive_cache
            .get(&first_key)
            .expect("session exists")
            .last_accessed;
        assert!(updated_ts > old_ts);
    }

    #[tokio::test]
    async fn archive_router_rejects_bad_create_and_torrent_keys() {
        let temp = tempfile::tempdir().expect("tempdir");
        let state = test_state(&temp).await;
        let base = spawn_archive_router(state).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");

        // Multi-volume /create -> 501.
        let mv = client
            .post(format!("{base}/create"))
            .body(r#"["/a.zip","/b.zip"]"#)
            .send()
            .await
            .expect("multi-volume");
        assert_eq!(mv.status(), reqwest::StatusCode::NOT_IMPLEMENTED);

        // Empty urls /create -> 400.
        let empty_urls = client
            .post(format!("{base}/create"))
            .body(r#"{"urls":[]}"#)
            .send()
            .await
            .expect("empty urls");
        assert_eq!(empty_urls.status(), reqwest::StatusCode::BAD_REQUEST);

        // torrent: key missing '/' -> 400.
        let bad_torrent = client
            .get(format!("{base}/stream?key=torrent:deadbeef&file=a.txt"))
            .send()
            .await
            .expect("bad torrent key");
        assert_eq!(bad_torrent.status(), reqwest::StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn archive_router_handles_ranges_empty_entries_and_redirects() {
        let temp = tempfile::tempdir().expect("tempdir");
        let state = test_state(&temp).await;
        let zip_path = temp.path().join("sample.zip");
        let empty_zip_path = temp.path().join("empty_entry.zip");
        let entry_name = "dir/my file#1.txt";
        std::fs::write(&zip_path, stored_zip(entry_name, b"hello archive")).expect("write zip");
        std::fs::write(&empty_zip_path, stored_zip("zero.txt", b"")).expect("write empty zip");

        let base = spawn_archive_router(state).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client");

        // POST /create/{key} then GET /stream/{key} redirects with encoded segments.
        let body = serde_json::json!([zip_path.to_string_lossy()]).to_string();
        let created = client
            .post(format!("{base}/create/my%20key"))
            .body(body)
            .send()
            .await
            .expect("create with key");
        assert_eq!(created.status(), reqwest::StatusCode::OK);
        let redir = client
            .get(format!("{base}/stream/my%20key"))
            .send()
            .await
            .expect("stream redirect");
        assert_eq!(redir.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(
            redir
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("./my%20key/dir/my%20file%231.txt")
        );

        // Valid Range returns 206 + exact Content-Range + exact slice.
        let partial = client
            .get(format!("{base}/stream/my%20key/dir/my%20file%231.txt"))
            .header(reqwest::header::RANGE, "bytes=2-5")
            .send()
            .await
            .expect("range request");
        assert_eq!(partial.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            partial
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok()),
            Some("bytes 2-5/13")
        );
        assert_eq!(
            partial
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok()),
            Some("4")
        );
        assert_eq!(partial.text().await.expect("partial body"), "llo ");

        // Invalid/unsatisfiable Range serves full entry with 200.
        let bad_range = client
            .get(format!("{base}/stream/my%20key/dir/my%20file%231.txt"))
            .header(reqwest::header::RANGE, "bytes=999-1000")
            .send()
            .await
            .expect("invalid range");
        assert_eq!(bad_range.status(), reqwest::StatusCode::OK);
        assert_eq!(bad_range.text().await.expect("full body"), "hello archive");

        // Zero-size entry returns 200 with Content-Length: 0 and empty body.
        let zero = client
            .get(format!(
                "{base}/stream?archive={}&file=zero.txt",
                urlencoding::encode(&empty_zip_path.to_string_lossy())
            ))
            .send()
            .await
            .expect("zero entry");
        assert_eq!(zero.status(), reqwest::StatusCode::OK);
        assert_eq!(
            zero.headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok()),
            Some("0")
        );
        assert!(zero.bytes().await.expect("zero body").is_empty());

        // GET /create?lz=... redirects to ./stream/{key}/{encoded_file}.
        let lz_payload = serde_json::json!([zip_path.to_string_lossy()]).to_string();
        let lz = lz_str::compress_to_encoded_uri_component(&lz_payload);
        let get_created = client
            .get(format!("{base}/create?lz={lz}"))
            .send()
            .await
            .expect("get create lz");
        assert_eq!(
            get_created.status(),
            reqwest::StatusCode::TEMPORARY_REDIRECT
        );
        let loc = get_created
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .expect("location header");
        assert!(loc.starts_with("./stream/"), "unexpected location: {loc}");
        assert!(
            loc.ends_with("/dir/my%20file%231.txt"),
            "unexpected location: {loc}"
        );
    }
}
