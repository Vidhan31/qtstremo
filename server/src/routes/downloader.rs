//! Authenticated local HTTP endpoints for the persistent download manager.
//!
//! All routes live under `/{ipc_key}/downloader/` and require:
//! 1. An enabled IPC key (disabled when unconfigured).
//! 2. Constant-time match of the path `ipc_key`.
//! 3. Either the explicit [`TrustedInProcess`] extension or a loopback socket peer.
//! 4. Loopback `Host` and (if present) loopback `Origin` header (rejecting `null` and cross-origin).

use crate::downloader::types::{AddDownloadPayload, DownloadEstimate, MAX_ADD_BODY_BYTES};
use crate::downloader::{
    DownloadAddError, DownloadControlError, MediaStreamError, TrustedInProcess,
};
use crate::routes::parse_range;
use crate::state::{AppState, PeerAddr};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

#[derive(Debug, Serialize)]
struct SuccessBody {
    success: bool,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: ErrorMessage,
}

#[derive(Debug, Serialize)]
struct ErrorMessage {
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<u32>,
}

fn error_response(status: StatusCode, message: impl Into<String>, code: Option<u32>) -> Response {
    (
        status,
        Json(ErrorBody {
            error: ErrorMessage {
                message: message.into(),
                code,
            },
        }),
    )
        .into_response()
}

fn url_host_is_loopback(host: Option<&url::Host<&str>>) -> bool {
    match host {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(domain)) => {
            domain.eq_ignore_ascii_case("localhost") || domain.eq_ignore_ascii_case("localhost.")
        }
        None => false,
    }
}

fn request_origin_is_local(state: &AppState, headers: &HeaderMap) -> bool {
    if let Some(host_header) = headers.get(header::HOST) {
        let Ok(host) = host_header.to_str() else {
            return false;
        };
        if host.contains(['/', '@', '?', '#']) {
            return false;
        }
        let Ok(parsed) = url::Url::parse(&format!("http://{host}/")) else {
            return false;
        };
        if !url_host_is_loopback(parsed.host().as_ref()) {
            return false;
        }
        // Only enforce port match when the server has a real bound port.
        if state.http_addr.port() != 0
            && let Some(port) = parsed.port()
            && port != state.http_addr.port()
        {
            return false;
        }
    }

    if let Some(origin_header) = headers.get(header::ORIGIN) {
        let Ok(origin) = origin_header.to_str() else {
            return false;
        };
        if origin.trim().eq_ignore_ascii_case("null") {
            return false;
        }
        let Ok(parsed) = url::Url::parse(origin) else {
            return false;
        };
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.path() != "/"
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || !url_host_is_loopback(parsed.host().as_ref())
        {
            return false;
        }
    }

    true
}

async fn authorize(
    state: &AppState,
    ipc_key: &str,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: &HeaderMap,
) -> Result<(), Response> {
    if !state.download_manager.is_enabled().await {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "downloader is disabled",
            None,
        ));
    }
    let caller_ok = trusted.is_some() || peer.0.is_some_and(|addr| addr.ip().is_loopback());
    if !caller_ok || !request_origin_is_local(state, headers) {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "downloader endpoint accepts local callers only",
            None,
        ));
    }
    if !state.download_manager.verify_ipc_key(ipc_key).await {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "invalid ipc key",
            None,
        ));
    }
    Ok(())
}

/// Builds the downloader router mounted at `/{ipc_key}/downloader`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/getAll", get(get_all))
        .route("/get", get(get_by_id))
        .route("/add", post(add_post).get(add_get))
        .route("/pause", get(pause))
        .route("/resume", get(resume))
        .route("/remove", get(remove))
        .route("/asset", get(get_asset).head(head_asset))
        .route("/stream", get(stream_media).head(head_media))
        // Native-only extended endpoints under the same IPC auth boundary.
        .route("/details", get(get_details))
        .route("/diskUsage", get(disk_usage))
        .route("/retryAssets", get(retry_assets))
        .route("/estimate", post(estimate))
        .layer(DefaultBodyLimit::max(MAX_ADD_BODY_BYTES))
}

async fn get_all(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let items = state.download_manager.get_all_wire().await;
    Json(items).into_response()
}

async fn get_by_id(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(id) = params.get("id").filter(|s| !s.trim().is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing id", None);
    };
    match state.download_manager.get_wire(id).await {
        Some(item) => Json(item).into_response(),
        None => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "there is no download with this id",
            None,
        ),
    }
}

const MAX_ADD_JSON_DEPTH: usize = 32;

fn json_exceeds_max_depth(bytes: &[u8], max_depth: usize) -> bool {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for &b in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth = depth.saturating_add(1);
                if depth > max_depth {
                    return true;
                }
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    false
}

async fn add_post(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    if body.len() > MAX_ADD_BODY_BYTES {
        return error_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "download payload exceeds maximum size",
            None,
        );
    }
    if json_exceeds_max_depth(&body, MAX_ADD_JSON_DEPTH) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "download payload nesting exceeds maximum depth",
            None,
        );
    }
    // Decode only after authorization and validation, including for IPC callers
    // that omit Content-Type. Keep request data out of error responses.
    let Ok(Json(payload)) = Json::<AddDownloadPayload>::from_bytes(&body) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid download payload", None);
    };
    match state.download_manager.add_download(payload).await {
        Ok(wire) => (StatusCode::OK, Json(wire)).into_response(),
        Err(DownloadAddError::BadRequest(msg) | DownloadAddError::UnsupportedSource(msg)) => {
            error_response(StatusCode::BAD_REQUEST, msg, None)
        }
        Err(DownloadAddError::InsufficientSpace(msg)) => {
            error_response(StatusCode::INSUFFICIENT_STORAGE, msg, None)
        }
        Err(DownloadAddError::Internal(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, msg, None)
        }
    }
}

async fn add_get(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(url) = params.get("url").filter(|s| !s.trim().is_empty()) else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "missing url", Some(1));
    };
    let payload = AddDownloadPayload {
        url: url.clone(),
        package: None,
        assets: None,
        player_url: params.get("playerUrl").cloned(),
    };
    match state.download_manager.add_download(payload).await {
        Ok(wire) => (StatusCode::OK, Json(wire)).into_response(),
        Err(DownloadAddError::BadRequest(msg) | DownloadAddError::UnsupportedSource(msg)) => {
            error_response(StatusCode::BAD_REQUEST, msg, None)
        }
        Err(DownloadAddError::InsufficientSpace(msg)) => {
            error_response(StatusCode::INSUFFICIENT_STORAGE, msg, None)
        }
        Err(DownloadAddError::Internal(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, msg, None)
        }
    }
}

async fn pause(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(id) = params.get("id").filter(|s| !s.trim().is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing id", None);
    };
    match state.download_manager.pause(id).await {
        Ok(()) => Json(SuccessBody { success: true }).into_response(),
        Err(DownloadControlError::NotFound) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "there is no download with this id",
            None,
        ),
        Err(DownloadControlError::InvalidState(msg) | DownloadControlError::Internal(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, msg, None)
        }
    }
}

async fn resume(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(id) = params.get("id").filter(|s| !s.trim().is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing id", None);
    };
    match state.download_manager.resume(id).await {
        Ok(()) => Json(SuccessBody { success: true }).into_response(),
        Err(DownloadControlError::NotFound) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "there is no download with this id",
            None,
        ),
        Err(DownloadControlError::InvalidState(msg) | DownloadControlError::Internal(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, msg, None)
        }
    }
}

async fn remove(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(id) = params.get("id").filter(|s| !s.trim().is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing id", None);
    };
    match state.download_manager.remove(id).await {
        Ok(()) => Json(SuccessBody { success: true }).into_response(),
        Err(DownloadControlError::NotFound) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "there is no download with this id",
            None,
        ),
        Err(DownloadControlError::InvalidState(msg) | DownloadControlError::Internal(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, msg, None)
        }
    }
}

#[derive(Clone, Copy)]
enum ServeMode {
    Get,
    Head,
}

async fn serve_asset(
    state: AppState,
    ipc_key: String,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    params: HashMap<String, String>,
    mode: ServeMode,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let (Some(id), Some(key)) = (
        params.get("id").filter(|s| !s.is_empty()),
        params.get("key").filter(|s| !s.is_empty()),
    ) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some((path, content_type, len)) = state.download_manager.resolve_asset(id, key).await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let safe_ct = crate::downloader::types::sanitize_asset_content_type(key, &content_type);
    let mut res_headers = HeaderMap::new();
    res_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(safe_ct));
    res_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    res_headers.insert(header::CONTENT_LENGTH, len.into());
    if matches!(mode, ServeMode::Head) {
        return (StatusCode::OK, res_headers, Body::empty()).into_response();
    }
    match tokio::fs::File::open(&path).await {
        Ok(file) => {
            let stream = ReaderStream::new(file);
            (StatusCode::OK, res_headers, Body::from_stream(stream)).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn get_asset(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    serve_asset(
        state,
        ipc_key,
        peer,
        trusted,
        headers,
        params,
        ServeMode::Get,
    )
    .await
}

async fn head_asset(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    serve_asset(
        state,
        ipc_key,
        peer,
        trusted,
        headers,
        params,
        ServeMode::Head,
    )
    .await
}

struct GuardedMediaStream<S> {
    inner: S,
    _guard: crate::downloader::OfflinePlaybackGuard,
}

impl<S: futures_util::Stream + Unpin> futures_util::Stream for GuardedMediaStream<S> {
    type Item = S::Item;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::pin::Pin::new(&mut self.inner).poll_next(cx)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

async fn serve_media(
    state: AppState,
    ipc_key: String,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    params: HashMap<String, String>,
    mode: ServeMode,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(id) = params.get("id").filter(|s| !s.is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing id", None);
    };
    let (path, total_size, content_type, playback_guard) =
        match state.download_manager.acquire_offline_playback(id).await {
            Ok(found) => found,
            Err(MediaStreamError::NotFound | MediaStreamError::Unavailable) => {
                return error_response(StatusCode::NOT_FOUND, "downloaded file not found", None);
            }
            Err(MediaStreamError::NotFinished) => {
                return error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "download is not finished",
                    None,
                );
            }
        };

    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let (status, start, end) = if let Some(range) = range_header {
        let Some((start, end)) = parse_range(range, total_size) else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total_size}"))],
                Body::empty(),
            )
                .into_response();
        };
        (StatusCode::PARTIAL_CONTENT, start, end)
    } else {
        (StatusCode::OK, 0, total_size.saturating_sub(1))
    };

    let content_length = if total_size == 0 {
        0
    } else {
        end.saturating_sub(start).saturating_add(1)
    };

    let mut res_headers = HeaderMap::new();
    let ct_val = HeaderValue::try_from(content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    res_headers.insert(header::CONTENT_TYPE, ct_val);
    res_headers.insert(header::CONTENT_LENGTH, content_length.into());
    res_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(range_val) = HeaderValue::try_from(format!("bytes {start}-{end}/{total_size}"))
    {
        res_headers.insert(header::CONTENT_RANGE, range_val);
    }

    if matches!(mode, ServeMode::Head) || total_size == 0 {
        return (status, res_headers, Body::empty()).into_response();
    }

    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        return error_response(StatusCode::NOT_FOUND, "downloaded file not found", None);
    };
    if start > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to seek downloaded file",
            None,
        );
    }
    let limited = file.take(content_length);
    let stream = GuardedMediaStream {
        inner: ReaderStream::new(limited),
        _guard: playback_guard,
    };
    (status, res_headers, Body::from_stream(stream)).into_response()
}

async fn stream_media(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    serve_media(
        state,
        ipc_key,
        peer,
        trusted,
        headers,
        params,
        ServeMode::Get,
    )
    .await
}

async fn head_media(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    serve_media(
        state,
        ipc_key,
        peer,
        trusted,
        headers,
        params,
        ServeMode::Head,
    )
    .await
}

async fn get_details(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    if let Some(id) = params.get("id").filter(|s| !s.is_empty()) {
        return match state.download_manager.get_details(id).await {
            Some(details) => Json(details).into_response(),
            None => error_response(StatusCode::NOT_FOUND, "download not found", None),
        };
    }
    Json(state.download_manager.list_details().await).into_response()
}

async fn disk_usage(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    Json(state.download_manager.disk_usage().await).into_response()
}

async fn retry_assets(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let Some(id) = params.get("id").filter(|s| !s.is_empty()) else {
        return error_response(StatusCode::BAD_REQUEST, "missing id", None);
    };
    match state.download_manager.retry_missing_assets(id).await {
        Ok(retried) => {
            Json(serde_json::json!({ "success": true, "retried": retried })).into_response()
        }
        Err(DownloadControlError::NotFound) => {
            error_response(StatusCode::NOT_FOUND, "download not found", None)
        }
        Err(DownloadControlError::InvalidState(msg) | DownloadControlError::Internal(msg)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, msg, None)
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EstimateRequest {
    info_hash: String,
    #[serde(default)]
    file_idx: Option<usize>,
    #[serde(default)]
    filters: Vec<String>,
    #[serde(default)]
    total_hint: u64,
}

async fn estimate(
    State(state): State<AppState>,
    Path(ipc_key): Path<String>,
    peer: PeerAddr,
    trusted: Option<axum::Extension<TrustedInProcess>>,
    headers: HeaderMap,
    Json(req): Json<EstimateRequest>,
) -> Response {
    if let Err(resp) = authorize(&state, &ipc_key, peer, trusted, &headers).await {
        return resp;
    }
    let requested = req
        .file_idx
        .map_or_else(|| "-1".to_owned(), |idx| idx.to_string());
    let est: DownloadEstimate = state
        .download_manager
        .estimate_torrent(&req.info_hash, &requested, &req.filters, req.total_hint)
        .await;
    Json(est).into_response()
}
