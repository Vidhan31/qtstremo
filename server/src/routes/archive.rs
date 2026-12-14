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

async fn resolve_path(client: &reqwest::Client, url: &str) -> Result<(PathBuf, bool), StatusCode> {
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
        let temp_file = tempfile::NamedTempFile::new().map_err(|e| {
            tracing::error!("Failed to create temp file: {}", e);
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

        let (file, path) = temp_file.keep().map_err(|e| {
            tracing::error!("Failed to persist temp file: {}", e);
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

        tracing::info!("Downloaded {log_url} to {}", path_name_for_log(&path));
        Ok((path, true))
    } else {
        let path = PathBuf::from(url);
        if !path.exists() {
            // It might be a valid local path for some setups, but we generally expect existence
            // For torrent relative paths, this function is used by 'create' which assumes local or http.
            return Err(StatusCode::NOT_FOUND);
        }
        Ok((path, false))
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

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::as_conversions,
    reason = "Cache size is a non-negative byte limit stored as f64 in settings"
)]
fn archive_cache_config(
    settings: &crate::routes::system::ServerSettings,
) -> crate::archives::CacheConfig {
    crate::archives::CacheConfig {
        cache_dir: Some(std::path::PathBuf::from(&settings.cache_root)),
        _cache_size: settings.cache_size.map_or(u64::MAX, |s| s.max(0.0) as u64),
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
            name: entry.path.clone(),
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
        .map(|file| file.name))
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

    let (path, is_temp) = match resolve_path(&state.http_client, url).await {
        Ok(res) => res,
        Err(status) => return (status, "Failed to resolve archive URL").into_response(),
    };

    let selected_file = match select_archive_file(&state, &path, &payload).await {
        Ok(file) => file,
        Err(status) => return (status, "Failed to select archive file").into_response(),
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
/// Policy (decided): direct-path serving is intentional and unrestricted
/// beyond requiring an existing file. It mirrors `/create`'s local-path
/// support, which has the same reach, and the local addon depends on this
/// exact shape (it never creates a session). The embedded desktop server
/// binds loopback only; the standalone binary binds all interfaces with
/// no authentication anywhere, i.e. it is LAN-trusted by design for
/// casting — restricting only this endpoint would not change that
/// posture. Pinned by `streams_archive_entry_by_direct_path` in
/// `server/tests/archive_stream.rs`; revisit only together with the
/// `/create` local-path policy, not ad hoc here.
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

// New implementation of stream_file
async fn stream_file(
    state: &AppState,
    key: &str,
    file_path_in_archive: &str,
    headers: &header::HeaderMap,
) -> Result<Response, StatusCode> {
    let archive_reader = open_archive_reader(state, key).await?;

    // 2. Open Entry
    let entry_name = path_name_for_log(std::path::Path::new(file_path_in_archive));
    let mut reader = archive_reader
        .open_file(file_path_in_archive)
        .await
        .map_err(|error| {
            tracing::warn!(entry = %entry_name, error = %error, "archive entry not found or failed to open");
            StatusCode::NOT_FOUND
        })?;

    // 3. Determine Content Length
    let file_size = reader
        .seek(tokio::io::SeekFrom::End(0))
        .await
        .map_err(|error| {
            tracing::error!(entry = %entry_name, error = %error, "failed to seek archive entry to end");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    reader
        .seek(tokio::io::SeekFrom::Start(0))
        .await
        .map_err(|error| {
            tracing::error!(entry = %entry_name, error = %error, "failed to seek archive entry to start");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    // 4. Handle Range Requests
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

    // Seek to start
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

    // Limit reader
    let limited_reader = reader.take(len);

    // Convert to Body stream
    let stream = ReaderStream::new(limited_reader);
    let body = Body::from_stream(stream);

    // 5. Build Response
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
