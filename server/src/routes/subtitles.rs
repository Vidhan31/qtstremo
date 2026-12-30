use crate::net::{checked_resolved_addrs, is_non_public_host};
use crate::state::AppState;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use enginefs::backend::{SubtitleTrack, TorrentHandle};
use futures_util::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::LazyLock;
use tokio::io::AsyncReadExt;

type DnsError = Box<dyn std::error::Error + Send + Sync>;
type LookupFuture = Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>;

fn system_dns_lookup(host: &str) -> LookupFuture {
    let host = host.to_owned();
    Box::pin(async move { Ok(tokio::net::lookup_host((host.as_str(), 0)).await?.collect()) })
}

/// Resolver that validates every resolved address before reqwest connects.
/// Because reqwest uses the returned socket addresses directly, the address
/// checked here is the address connected to (no second DNS lookup window).
struct PublicOnlyResolver {
    lookup: fn(&str) -> LookupFuture,
}

impl PublicOnlyResolver {
    fn system() -> Self {
        Self {
            lookup: system_dns_lookup,
        }
    }

    #[cfg(test)]
    fn with_lookup(lookup: fn(&str) -> LookupFuture) -> Self {
        Self { lookup }
    }
}

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let lookup = self.lookup;
        Box::pin(async move {
            let addrs = lookup(&host)
                .await
                .map_err(|error| -> DnsError { Box::new(error) })?;
            let addrs = checked_resolved_addrs(&host, addrs)
                .map_err(|error| -> DnsError { Box::new(std::io::Error::other(error)) })?;
            let addrs: Addrs = Box::new(addrs.into_iter());
            Ok(addrs)
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RpcResponse<T> {
    pub error: Option<String>,
    pub result: Option<T>,
}

impl<T> RpcResponse<T> {
    pub(crate) fn success(result: T) -> Self {
        Self {
            error: None,
            result: Some(result),
        }
    }

    pub(crate) fn error(msg: impl Into<String>) -> Self {
        Self {
            error: Some(msg.into()),
            result: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct OpensubHashResult {
    pub hash: String,
    pub size: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SubtitleSignatureQuery {
    #[serde(rename = "videoUrl")]
    pub video_url: Option<String>,
    pub container: Option<String>,
}

/// Mirrors the upstream envelope: `result` is omitted (not null) on error.
#[derive(Debug, Serialize)]
pub(crate) struct SubtitleSignatureHttpResponse {
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<enginefs::subtitle_signature::SubtitleSignatureResult>,
}

/// `GET /subtitleSignature?videoUrl=…&container=…` — signature of a media
/// file's embedded subtitle timing (upstream `stremio-server` ≥ 4.23.0).
pub(crate) async fn subtitle_signature(Query(query): Query<SubtitleSignatureQuery>) -> Response {
    let result = enginefs::subtitle_signature::subtitle_signature(
        query.video_url.as_deref().unwrap_or_default(),
        query.container.as_deref().unwrap_or_default(),
    )
    .await;
    match result {
        Ok(result) => (
            StatusCode::OK,
            Json(SubtitleSignatureHttpResponse {
                error: None,
                result: Some(result),
            }),
        )
            .into_response(),
        Err(error) => {
            tracing::warn!(error = %error, "subtitle signature computation failed");
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(SubtitleSignatureHttpResponse {
                    error: Some(error.to_string()),
                    result: None,
                }),
            )
                .into_response()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SubtitleTrackEntry {
    pub id: usize,
    pub lang: &'static str,
    pub label: String,
    pub url: String,
}

#[derive(Deserialize)]
pub(crate) struct OpensubHashQuery {
    #[serde(rename = "videoUrl")]
    pub video_url: Option<String>,
}

fn parse_video_url(url: &str) -> Option<(String, usize)> {
    let mut parts = url.split('/');
    while let Some(part) = parts.next() {
        if part.len() == 40 && hex::decode(part).is_ok() {
            let info_hash = part.to_lowercase();
            if let Some(next_part) = parts.next() {
                let file_part = next_part.split('?').next().unwrap_or("");
                if let Ok(idx) = file_part.parse::<usize>() {
                    return Some((info_hash, idx));
                }
            }
            break;
        }
    }
    None
}

pub(crate) async fn opensub_hash(
    State(state): State<AppState>,
    Query(query): Query<OpensubHashQuery>,
) -> Json<RpcResponse<OpensubHashResult>> {
    let url = query.video_url.unwrap_or_default();

    if let Some((info_hash, file_idx)) = parse_video_url(&url)
        && let Some(engine) = state.stream_engine().get_engine(&info_hash).await
    {
        return match engine.get_opensub_hash(file_idx).await {
            Ok(hash) => {
                let size = engine
                    .handle
                    .get_files()
                    .await
                    .get(file_idx)
                    .map_or(0, |file| file.length);
                Json(RpcResponse::success(OpensubHashResult { hash, size }))
            }
            Err(e) => Json(RpcResponse::error(e.to_string())),
        };
    }

    Json(RpcResponse::error("Could not identify file from URL"))
}

pub(crate) async fn opensub_hash_path(
    State(state): State<AppState>,
    Path((info_hash, file_idx)): Path<(String, usize)>,
) -> Json<RpcResponse<OpensubHashResult>> {
    let info_hash = info_hash.to_lowercase();
    if let Some(engine) = state.stream_engine().get_engine(&info_hash).await {
        return match engine.get_opensub_hash(file_idx).await {
            Ok(hash) => {
                let size = engine
                    .handle
                    .get_files()
                    .await
                    .get(file_idx)
                    .map_or(0, |file| file.length);
                Json(RpcResponse::success(OpensubHashResult { hash, size }))
            }
            Err(e) => Json(RpcResponse::error(e.to_string())),
        };
    }
    Json(RpcResponse::error("Engine not found"))
}

#[derive(Deserialize)]
pub(crate) struct SubtitlesTracksQuery {
    #[serde(rename = "subsUrl")]
    pub subs_url: Option<String>,
}

pub(crate) async fn subtitles_tracks(
    State(state): State<AppState>,
    Query(query): Query<SubtitlesTracksQuery>,
) -> Json<RpcResponse<Vec<SubtitleTrackEntry>>> {
    let url = query.subs_url.unwrap_or_default();
    let info_hash = url
        .split('/')
        .find(|part| part.len() == 40 && hex::decode(part).is_ok())
        .map(str::to_lowercase);

    if let Some(info_hash) = info_hash
        && let Some(engine) = state.stream_engine().get_engine(&info_hash).await
    {
        let tracks: Vec<SubtitleTrack> = engine.find_subtitle_tracks().await;

        let result = tracks
            .into_iter()
            .map(|t| SubtitleTrackEntry {
                url: format!("/{info_hash}/{}/subtitles.vtt", t.id),
                id: t.id,
                lang: "Unknown",
                label: t.name,
            })
            .collect();

        return Json(RpcResponse::success(result));
    }

    Json(RpcResponse::success(Vec::new()))
}

pub(crate) async fn get_subtitles_vtt(
    State(state): State<AppState>,
    Path((info_hash, file_idx)): Path<(String, usize)>,
) -> Response {
    if let Some(engine) = state.stream_engine().get_engine(&info_hash).await {
        if file_idx >= 1000 {
            let files = engine.handle.get_files().await;
            let mut largest_idx = None;
            let mut max_len = 0;
            for (idx, f) in files.iter().enumerate() {
                if f.length > max_len {
                    max_len = f.length;
                    largest_idx = Some(idx);
                }
            }

            if let Some(main_video_idx) = largest_idx {
                match engine
                    .extract_embedded_subtitle(main_video_idx, file_idx)
                    .await
                {
                    Ok(content) => {
                        return (
                            [
                                (header::CONTENT_TYPE, "text/vtt"),
                                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
                            ],
                            content,
                        )
                            .into_response();
                    }
                    Err(e) => {
                        tracing::error!(file_idx, error = %e, "embedded subtitle extraction failed");
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("Extraction failed: {e}"),
                        )
                            .into_response();
                    }
                }
            }
        }

        if let Some(file) = engine.get_file(file_idx, 0, 0).await {
            const MAX_SUB_SIZE: usize = 5 * 1024 * 1024;
            const MAX_SUB_SIZE_U64: u64 = 5 * 1024 * 1024;
            let mut bytes = Vec::new();
            if file
                .take(MAX_SUB_SIZE_U64 + 1)
                .read_to_end(&mut bytes)
                .await
                .is_ok()
            {
                if bytes.len() > MAX_SUB_SIZE {
                    return (
                        StatusCode::BAD_REQUEST,
                        "Subtitle file exceeds maximum allowed size (5MB)",
                    )
                        .into_response();
                }
                let vtt_content = enginefs::subtitles::convert_bytes_to_vtt(&bytes);

                return (
                    [
                        (header::CONTENT_TYPE, "text/vtt"),
                        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
                    ],
                    vtt_content,
                )
                    .into_response();
            }
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

static RE_SUBTITLE_TIMECODE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(\d{2}):(\d{2}):(\d{2})([,.])(\d{3})").expect("valid regex")
});

#[derive(Deserialize)]
pub(crate) struct ProxySubtitlesQuery {
    pub from: Option<String>,
    pub offset: Option<i64>,
}

/// Client for subtitle fetches that never follows redirects on its own:
/// `proxy_subtitles_response` follows them manually so every hop's host
/// is validated with [`is_non_public_host`] (a shared redirect-following
/// client would silently fetch private targets after a public first hop).
/// System proxy support is kept: each hop's DNS resolution is validated by
/// [`preflight_public_host`] before the request, including when a proxy
/// would resolve the target itself.
/// Mirrors the shared client's timeouts in `state.rs`.
static NO_REDIRECT_SUBTITLE_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(PublicOnlyResolver::system())
        .pool_idle_timeout(Some(std::time::Duration::from_secs(90)))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .expect("failed to build no-redirect subtitle client")
});

type DnsLookup = fn(&str) -> LookupFuture;

/// Validate that `url`'s hostname resolves only to public addresses before
/// issuing a request. The production client relies on this preflight because
/// a system HTTP proxy resolves the target hostname itself, bypassing
/// reqwest's [`PublicOnlyResolver`].
async fn preflight_public_host(lookup: DnsLookup, url: &url::Url) -> Result<(), Response> {
    // IP literals were already checked by `is_non_public_host`/redirect checks.
    if matches!(url.host(), Some(url::Host::Ipv4(_) | url::Host::Ipv6(_))) {
        return Ok(());
    }
    let Some(host) = url.host_str() else {
        return Err((
            StatusCode::FORBIDDEN,
            "Subtitle URL must point to a public host",
        )
            .into_response());
    };
    let addrs = lookup(host).await.map_err(|error| {
        tracing::warn!(
            host = %url.origin().ascii_serialization(),
            error = %error,
            "failed to resolve subtitle host"
        );
        (StatusCode::BAD_GATEWAY, "Failed to resolve subtitle host").into_response()
    })?;
    if let Err(error) = checked_resolved_addrs(host, addrs) {
        tracing::warn!(
            host = %url.origin().ascii_serialization(),
            error = %error,
            "blocked subtitle fetch to non-public resolved address"
        );
        return Err((
            StatusCode::FORBIDDEN,
            "Subtitle URL must point to a public host",
        )
            .into_response());
    }
    Ok(())
}

pub(crate) async fn proxy_subtitles_vtt(
    State(_state): State<AppState>,
    Query(query): Query<ProxySubtitlesQuery>,
) -> Response {
    proxy_subtitles_response_with_lookup(
        &NO_REDIRECT_SUBTITLE_CLIENT,
        "vtt",
        query,
        Some(system_dns_lookup),
    )
    .await
}

pub(crate) async fn proxy_subtitles_ext(
    State(_state): State<AppState>,
    Path(ext): Path<String>,
    Query(query): Query<ProxySubtitlesQuery>,
) -> Response {
    proxy_subtitles_response_with_lookup(
        &NO_REDIRECT_SUBTITLE_CLIENT,
        &ext,
        query,
        Some(system_dns_lookup),
    )
    .await
}

/// Resolve one redirect `Location` (absolute or relative) against the
/// current URL and validate the target host exactly like an initial
/// `from` URL: http(s) scheme and a public host only. This is what stops
/// a public subtitle URL from bouncing the fetch into loopback/private
/// space, which a blindly redirect-following client would allow.
fn redirect_target_checked(current: &url::Url, location: &str) -> Result<url::Url, Response> {
    let next = current.join(location).map_err(|e| {
        tracing::warn!(
            host = %current.origin().ascii_serialization(),
            error = %e,
            "invalid redirect location in subtitle response"
        );
        (
            StatusCode::BAD_GATEWAY,
            "Invalid redirect location in subtitle response",
        )
            .into_response()
    })?;
    if !matches!(next.scheme(), "http" | "https") {
        return Err((
            StatusCode::BAD_GATEWAY,
            "Subtitle redirect must point to a public host",
        )
            .into_response());
    }
    if is_non_public_host(&next) {
        return Err((
            StatusCode::FORBIDDEN,
            "Subtitle URL must point to a public host",
        )
            .into_response());
    }
    Ok(next)
}

/// Validate extension and `from` URL before any network activity.
/// Returns the normalized extension and parsed URL, or the error response.
fn validate_subtitle_proxy_request(
    ext: &str,
    from: Option<String>,
) -> Result<(String, url::Url), Response> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    if !matches!(ext.as_str(), "vtt" | "srt") {
        return Err((
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("Unsupported subtitle extension: {ext}"),
        )
            .into_response());
    }
    let Some(from_url) = from else {
        return Err((StatusCode::BAD_REQUEST, "Missing 'from' parameter").into_response());
    };
    let Ok(url) = url::Url::parse(&from_url) else {
        return Err((StatusCode::BAD_REQUEST, "Invalid 'from' URL").into_response());
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Err((StatusCode::BAD_REQUEST, "Invalid 'from' URL").into_response());
    }
    if is_non_public_host(&url) {
        return Err((
            StatusCode::FORBIDDEN,
            "Subtitle URL must point to a public host",
        )
            .into_response());
    }
    Ok((ext, url))
}

const MAX_SUBTITLE_REDIRECTS: usize = 5;

/// Fetch a subtitle URL, following redirects manually (bounded) so each
/// hop is host-validated; the production client never follows redirects
/// by itself.
async fn fetch_subtitle_url_validating_redirects(
    client: &reqwest::Client,
    url: url::Url,
    preflight_lookup: Option<DnsLookup>,
) -> Result<reqwest::Response, Response> {
    let mut current_url = url;
    let mut redirects_followed = 0_usize;
    loop {
        if let Some(lookup) = preflight_lookup {
            preflight_public_host(lookup, &current_url).await?;
        }
        let resp = match client
            .get(current_url.clone())
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let error = e.without_url();
                tracing::warn!(
                    host = %current_url.origin().ascii_serialization(),
                    error = %error,
                    "failed to fetch subtitles from upstream"
                );
                return Err((
                    StatusCode::BAD_GATEWAY,
                    format!("Failed to fetch subtitles: {error}"),
                )
                    .into_response());
            }
        };
        if !resp.status().is_redirection() {
            return Ok(resp);
        }
        let Some(location) = resp
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
        else {
            return Ok(resp);
        };
        if redirects_followed >= MAX_SUBTITLE_REDIRECTS {
            tracing::warn!(
                host = %current_url.origin().ascii_serialization(),
                "too many redirects fetching subtitles"
            );
            return Err((
                StatusCode::BAD_GATEWAY,
                "Too many redirects fetching subtitles",
            )
                .into_response());
        }
        match redirect_target_checked(&current_url, &location) {
            Ok(next) => {
                current_url = next;
                redirects_followed += 1;
            }
            Err(response) => return Err(response),
        }
    }
}

#[cfg(test)]
async fn proxy_subtitles_response(
    client: &reqwest::Client,
    ext: &str,
    query: ProxySubtitlesQuery,
) -> Response {
    proxy_subtitles_response_with_lookup(client, ext, query, None).await
}

async fn proxy_subtitles_response_with_lookup(
    client: &reqwest::Client,
    ext: &str,
    query: ProxySubtitlesQuery,
    preflight_lookup: Option<DnsLookup>,
) -> Response {
    const MAX_SUB_SIZE: usize = 5 * 1024 * 1024;

    let (ext, url) = match validate_subtitle_proxy_request(ext, query.from) {
        Ok(validated) => validated,
        Err(response) => return response,
    };

    let log_host = url.origin().ascii_serialization();
    let resp = match fetch_subtitle_url_validating_redirects(client, url, preflight_lookup).await {
        Ok(resp) => resp,
        Err(response) => return response,
    };
    if !resp.status().is_success() {
        tracing::warn!(host = %log_host, status = %resp.status(), "upstream subtitles returned an error status");
        return (
            StatusCode::BAD_GATEWAY,
            format!("Upstream subtitles returned {}", resp.status()),
        )
            .into_response();
    }

    let declared_charset = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(declared_charset_from_content_type);

    let mut stream = resp.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                let error = e.without_url();
                tracing::warn!(host = %log_host, error = %error, "failed to read subtitles stream");
                return (
                    StatusCode::BAD_GATEWAY,
                    format!("Failed to read subtitles stream: {error}"),
                )
                    .into_response();
            }
        };
        if bytes.len() + chunk.len() > MAX_SUB_SIZE {
            return (
                StatusCode::BAD_REQUEST,
                "Subtitle file exceeds maximum allowed size (5MB)",
            )
                .into_response();
        }
        bytes.extend_from_slice(&chunk);
    }
    let content = enginefs::subtitles::decode_subtitle_bytes_with_declared_charset(
        &bytes,
        declared_charset.as_deref(),
    );

    let offset = query.offset.unwrap_or(0);
    match ext.as_str() {
        "vtt" => {
            let vtt_content = enginefs::subtitles::convert_to_vtt(&content);
            let shifted = apply_subtitle_offset(&vtt_content, offset);
            Response::builder()
                .header(header::CONTENT_TYPE, "text/vtt")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(axum::body::Body::from(shifted))
                .unwrap_or_else(|e| {
                    tracing::error!(error = %e, "failed to build subtitle response");
                    (StatusCode::INTERNAL_SERVER_ERROR, "Response build error").into_response()
                })
        }
        "srt" => {
            let shifted = apply_subtitle_offset(&content, offset);
            Response::builder()
                .header(header::CONTENT_TYPE, "application/x-subrip")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(axum::body::Body::from(shifted))
                .unwrap_or_else(|e| {
                    tracing::error!(error = %e, "failed to build subtitle response");
                    (StatusCode::INTERNAL_SERVER_ERROR, "Response build error").into_response()
                })
        }
        _ => (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("Unsupported subtitle extension: {ext}"),
        )
            .into_response(),
    }
}

/// Extract a `charset` parameter from a `Content-Type` header value,
/// mirroring upstream's `(?:^|;)\s*charset\s*=\s*["']?([^;"'\s]+)` match.
fn declared_charset_from_content_type(content_type: &str) -> Option<String> {
    // Split on `;` outside quoted strings so a quoted parameter value
    // containing `charset=` cannot masquerade as the real parameter.
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in content_type.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => {
                current.push(ch);
                escaped = true;
            }
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            ';' if !in_quotes => parts.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    parts.push(current);
    for part in &parts {
        let Some((name, value)) = part.split_once('=') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("charset") {
            continue;
        }
        let token: String = value
            .trim()
            .trim_start_matches(['"', '\''])
            .chars()
            .take_while(|ch| !ch.is_whitespace() && !matches!(ch, ';' | '"' | '\''))
            .collect();
        if !token.is_empty() {
            return Some(token);
        }
    }
    None
}

fn apply_subtitle_offset(content: &str, offset_ms: i64) -> String {
    if offset_ms == 0 {
        return content.to_string();
    }

    RE_SUBTITLE_TIMECODE
        .replace_all(content, |caps: &regex::Captures<'_>| {
            let hours = caps[1].parse::<i64>().unwrap_or(0);
            let minutes = caps[2].parse::<i64>().unwrap_or(0);
            let seconds = caps[3].parse::<i64>().unwrap_or(0);
            let millis = caps[5].parse::<i64>().unwrap_or(0);
            let total =
                (hours * 3_600_000 + minutes * 60_000 + seconds * 1_000 + millis + offset_ms)
                    .max(0);
            let h = total / 3_600_000;
            let m = (total % 3_600_000) / 60_000;
            let s = (total % 60_000) / 1_000;
            let ms = total % 1_000;
            format!("{h:02}:{m:02}:{s:02}{}{ms:03}", &caps[4])
        })
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn test_parse_video_url_valid() {
        let url = "http://localhost:11470/0123456789abcdef0123456789abcdef01234567/3?tr=udp";
        let parsed = parse_video_url(url);
        assert_eq!(
            parsed,
            Some(("0123456789abcdef0123456789abcdef01234567".to_string(), 3))
        );
    }

    #[test]
    fn test_parse_video_url_invalid() {
        assert_eq!(parse_video_url("http://localhost:11470/not_a_hash/0"), None);
    }

    #[test]
    fn declared_charset_parsed_from_content_type() {
        assert_eq!(
            declared_charset_from_content_type("text/plain; charset=windows-1251").as_deref(),
            Some("windows-1251")
        );
        assert_eq!(
            declared_charset_from_content_type("text/html; CHARSET = \"ISO-8859-8\"").as_deref(),
            Some("ISO-8859-8")
        );
        assert_eq!(
            declared_charset_from_content_type("text/plain; charset='utf-8'; boundary=x")
                .as_deref(),
            Some("utf-8")
        );
        assert_eq!(declared_charset_from_content_type("text/plain"), None);
        assert_eq!(
            declared_charset_from_content_type("text/plain; boundary=charset=windows-1251"),
            None
        );
        // A `charset=` inside a quoted value is not a parameter boundary.
        assert_eq!(
            declared_charset_from_content_type(
                "text/plain; foo=\"x; charset=windows-1251\"; charset=utf-8"
            )
            .as_deref(),
            Some("utf-8")
        );
    }

    #[test]
    fn subtitle_offset_shifts_clamps_and_preserves_separator() {
        assert_eq!(
            apply_subtitle_offset("00:00:01,000 --> 00:00:04,000\nText", -2000),
            "00:00:00,000 --> 00:00:02,000\nText",
            "negative shift clamps at zero and keeps the SRT comma"
        );
        assert_eq!(
            apply_subtitle_offset("23:59:59.999 --> 23:59:59.999\nText", 2000),
            "24:00:01.999 --> 24:00:01.999\nText",
            "shift rolls over the hour and keeps the VTT dot separator"
        );
        assert_eq!(
            apply_subtitle_offset("00:00:01,000 --> 00:00:04,000", 0),
            "00:00:01,000 --> 00:00:04,000"
        );
    }

    /// One-shot upstream serving `response` to the first request; returns
    /// its port and a hit counter.
    async fn serve_once(
        response: String,
    ) -> (
        u16,
        Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind upstream");
        let port = listener.local_addr().expect("upstream addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let server_hits = Arc::clone(&hits);
        let handle = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                server_hits.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        (port, hits, handle)
    }

    fn http_ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// Client that resolves the public-looking test host to the loopback
    /// upstream, so the non-public-host guard exercises the URL as written.
    fn client_resolving_to(port: u16) -> reqwest::Client {
        reqwest::Client::builder()
            .resolve(
                "example.com",
                std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            )
            .build()
            .expect("client")
    }

    fn proxy_query(from: &str) -> ProxySubtitlesQuery {
        ProxySubtitlesQuery {
            from: Some(from.to_owned()),
            offset: None,
        }
    }

    async fn response_status_and_body(response: Response) -> (StatusCode, String) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body");
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    #[tokio::test]
    async fn unsupported_ext_is_rejected_before_any_fetch() {
        let (port, hits, server) = serve_once(http_ok("should not be fetched")).await;
        let client = client_resolving_to(port);
        let url = format!("http://example.com:{port}/subs.srt");
        let (status, _) = response_status_and_body(
            proxy_subtitles_response(&client, "exe", proxy_query(&url)).await,
        )
        .await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "ext validation must happen before fetching"
        );
        server.abort();
    }

    #[tokio::test]
    async fn non_public_from_host_is_blocked_without_fetch() {
        let (port, hits, server) = serve_once(http_ok("secret local body")).await;
        let client = client_resolving_to(port);
        for blocked in [
            format!("http://127.0.0.1:{port}/local.vtt"),
            format!("http://localhost:{port}/local.vtt"),
            "http://169.254.169.254/latest/meta-data".to_owned(),
            "http://[::1]/local.vtt".to_owned(),
        ] {
            let (status, _) = response_status_and_body(
                proxy_subtitles_response(&client, "vtt", proxy_query(&blocked)).await,
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{blocked} must be blocked");
        }
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "blocked hosts must never be fetched"
        );
        server.abort();
    }

    fn lookup_loopback(_host: &str) -> LookupFuture {
        Box::pin(async { Ok(vec![SocketAddr::from(([127, 0, 0, 1], 0))]) })
    }

    #[tokio::test]
    async fn hostname_resolving_to_private_address_is_blocked_before_connect() {
        let (port, hits, server) = serve_once(http_ok("secret local body")).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .dns_resolver(PublicOnlyResolver::with_lookup(lookup_loopback))
            .no_proxy()
            .build()
            .expect("client");
        let url = format!("http://blocked.example:{port}/subs.srt");
        let (status, body) = response_status_and_body(
            proxy_subtitles_response(&client, "vtt", proxy_query(&url)).await,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_GATEWAY,
            "private DNS result must fail the fetch: {body}"
        );
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "private resolved address must never be contacted"
        );
        assert!(!body.contains("secret local body"));
        server.abort();
    }

    #[tokio::test]
    async fn upstream_error_status_is_not_served_as_subtitles() {
        let (port, hits, server) = serve_once(
            "HTTP/1.1 404 Not Found\r\nContent-Length: 22\r\nConnection: close\r\n\r\n<html>not found</html>"
                .to_owned(),
        )
        .await;
        let client = client_resolving_to(port);
        let (status, body) = response_status_and_body(
            proxy_subtitles_response(
                &client,
                "vtt",
                proxy_query(&format!("http://example.com:{port}/missing.srt")),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(
            !body.contains("<html>"),
            "upstream error body must not pass through as subtitles: {body}"
        );
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        server.await.expect("upstream task");
    }

    #[tokio::test]
    async fn public_subtitle_url_is_fetched_and_converted() {
        let (port, _hits, server) =
            serve_once(http_ok("1\n00:00:01,000 --> 00:00:04,000\nHello cue")).await;
        let client = client_resolving_to(port);
        let (status, body) = response_status_and_body(
            proxy_subtitles_response(
                &client,
                "vtt",
                proxy_query(&format!("http://example.com:{port}/subs.srt")),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body.contains("00:00:01.000 --> 00:00:04.000"),
            "vtt timestamps: {body}"
        );
        assert!(body.contains("Hello cue"), "cue text preserved: {body}");
        server.await.expect("upstream task");
    }

    #[test]
    fn ipv4_mapped_hosts_get_the_ipv4_checks() {
        for blocked in [
            "http://[::ffff:127.0.0.1]/subs.vtt",
            "http://[::ffff:10.0.0.5]/subs.vtt",
            "http://[::ffff:172.16.0.9]/subs.vtt",
            "http://[::ffff:192.168.1.1]/subs.vtt",
            "http://[::ffff:169.254.169.254]/latest/meta-data",
            "http://[::ffff:0.0.0.0]/subs.vtt",
        ] {
            let url = url::Url::parse(blocked).expect("test URL");
            assert!(
                is_non_public_host(&url),
                "{blocked} must be blocked as a non-public host"
            );
        }
        for allowed in [
            "http://[::ffff:8.8.8.8]/subs.vtt",
            "http://[::ffff:1.1.1.1]/subs.vtt",
            "http://[2606:4700:4700::1111]/subs.vtt",
        ] {
            let url = url::Url::parse(allowed).expect("test URL");
            assert!(
                !is_non_public_host(&url),
                "{allowed} must be allowed as a public host"
            );
        }
    }

    #[test]
    fn redirect_targets_are_validated_like_initial_urls() {
        let current = url::Url::parse("http://example.com/subs/movie.srt").expect("current URL");

        // Relative redirects resolve against the current (public) URL.
        let next = redirect_target_checked(&current, "/real/movie.srt")
            .expect("relative redirect to a public path");
        assert_eq!(next.as_str(), "http://example.com/real/movie.srt");

        // Redirects into non-public space are rejected.
        for blocked in [
            "http://127.0.0.1:11470/secret.vtt",
            "http://[::ffff:10.0.0.5]/secret.vtt",
            "http://169.254.169.254/latest/meta-data",
            "file:///etc/passwd",
        ] {
            let result = redirect_target_checked(&current, blocked);
            assert!(result.is_err(), "redirect to {blocked} must be rejected");
        }
    }

    /// Upstream serving each response in order, one per connection.
    async fn serve_sequence(
        responses: Vec<String>,
    ) -> (
        u16,
        Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind upstream");
        let port = listener.local_addr().expect("upstream addr").port();
        let hits = Arc::new(AtomicUsize::new(0));
        let server_hits = Arc::clone(&hits);
        let handle = tokio::spawn(async move {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).await;
                server_hits.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        (port, hits, handle)
    }

    fn no_redirect_client_resolving_to(port: u16) -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .resolve(
                "example.com",
                std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            )
            .build()
            .expect("client")
    }

    #[tokio::test]
    async fn redirect_to_private_host_is_blocked_without_fetching_it() {
        // The public-looking first hop redirects into loopback space; the
        // private target must never be fetched.
        let (private_port, private_hits, private_server) =
            serve_once(http_ok("secret local subtitles")).await;
        let redirect = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{private_port}/secret.srt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (port, _hits, server) = serve_once(redirect).await;
        let client = no_redirect_client_resolving_to(port);
        let (status, _) = response_status_and_body(
            proxy_subtitles_response(
                &client,
                "vtt",
                proxy_query(&format!("http://example.com:{port}/subs.srt")),
            )
            .await,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "redirect into loopback space must be blocked"
        );
        assert_eq!(
            private_hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "private redirect target must never be fetched"
        );
        server.await.expect("upstream task");
        private_server.abort();
    }

    #[tokio::test]
    async fn relative_redirect_is_followed_and_validated() {
        let (port, hits, server) = serve_sequence(vec![
            "HTTP/1.1 302 Found\r\nLocation: /real/subs.srt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_owned(),
            http_ok("1\n00:00:01,000 --> 00:00:04,000\nRedirected cue"),
        ])
        .await;
        let client = no_redirect_client_resolving_to(port);
        let (status, body) = response_status_and_body(
            proxy_subtitles_response(
                &client,
                "vtt",
                proxy_query(&format!("http://example.com:{port}/subs.srt")),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body.contains("Redirected cue"),
            "relative redirect target body served: {body}"
        );
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "initial request plus one redirect hop"
        );
        server.await.expect("upstream task");
    }

    #[tokio::test]
    async fn oversized_subtitle_body_is_rejected() {
        let big = "a".repeat(5 * 1024 * 1024 + 1);
        let (port, _hits, server) = serve_once(http_ok(&big)).await;
        let client = client_resolving_to(port);
        let (status, _) = response_status_and_body(
            proxy_subtitles_response(
                &client,
                "vtt",
                proxy_query(&format!("http://example.com:{port}/huge.srt")),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        server.await.expect("upstream task");
    }

    fn lookup_public_or_blocked(host: &str) -> LookupFuture {
        let blocked = host.starts_with("blocked.");
        Box::pin(async move {
            let ip = if blocked {
                [127, 0, 0, 1]
            } else {
                [93, 184, 216, 34]
            };
            Ok(vec![SocketAddr::from((ip, 0))])
        })
    }

    #[tokio::test]
    async fn dns_preflight_blocks_private_resolution_before_fetch() {
        let (port, hits, server) = serve_once(http_ok("secret local body")).await;
        let client = client_resolving_to(port);
        let url = format!("http://blocked.example:{port}/subs.srt");
        let (status, body) = response_status_and_body(
            proxy_subtitles_response_with_lookup(
                &client,
                "vtt",
                proxy_query(&url),
                Some(lookup_loopback),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "private DNS result must never be fetched"
        );
        assert!(!body.contains("secret local body"));
        server.abort();
    }

    #[tokio::test]
    async fn dns_preflight_checks_each_redirect_hop() {
        let (port, hits, server) = serve_sequence(vec![
            "HTTP/1.1 302 Found\r\nLocation: http://blocked.example/secret.srt\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_owned(),
        ])
        .await;
        let client = no_redirect_client_resolving_to(port);
        let (status, _) = response_status_and_body(
            proxy_subtitles_response_with_lookup(
                &client,
                "vtt",
                proxy_query(&format!("http://example.com:{port}/subs.srt")),
                Some(lookup_public_or_blocked),
            )
            .await,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "redirect target resolving to a private address must not be fetched"
        );
        server.await.expect("upstream task");
    }
}
