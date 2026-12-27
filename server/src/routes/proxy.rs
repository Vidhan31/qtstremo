use crate::state::AppState;
use axum::{
    Router,
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::any,
};
use m3u8_rs::{Playlist, SessionDataField};
use reqwest::Method;
use std::collections::HashMap;
use url::Url;

static ALLOWED_REQUEST_HEADERS: &[HeaderName] = &[
    header::ACCEPT,
    header::ACCEPT_ENCODING,
    header::ACCEPT_LANGUAGE,
    header::RANGE,
    header::IF_RANGE,
    header::USER_AGENT,
];

static ALLOWED_RESPONSE_HEADERS: &[HeaderName] = &[
    header::ACCEPT_RANGES,
    header::CONTENT_TYPE,
    header::CONTENT_LENGTH,
    header::CONTENT_RANGE,
    header::LAST_MODIFIED,
    header::ETAG,
    header::SERVER,
    header::DATE,
];

#[derive(Debug, Clone)]
pub(crate) struct ProxyTarget {
    pub url: Url,
    pub custom_headers: HashMap<String, String>,
    pub custom_response_headers: HashMap<String, String>,
}

impl ProxyTarget {
    pub(crate) fn parse(
        rest: &str,
        raw_query: Option<&str>,
        params: &HashMap<String, String>,
    ) -> Result<Self, &'static str> {
        let mut target_url_str = String::new();
        let mut custom_headers = HashMap::new();
        let mut custom_response_headers = HashMap::new();
        let mut is_path_format = false;

        if let Some(d) = params.get("d") {
            target_url_str.clone_from(d);
        } else {
            is_path_format = true;
            let (query_seg, path_seg) = match rest.split_once('/') {
                Some((q, p)) => (q, p),
                None => (rest, ""),
            };

            for (key, val) in url::form_urlencoded::parse(query_seg.as_bytes()) {
                match key.as_ref() {
                    "d" => target_url_str = val.into_owned(),
                    "h" => {
                        if let Some((name, value)) = val.split_once(':') {
                            custom_headers
                                .insert(name.trim().to_string(), value.trim().to_string());
                        }
                    }
                    "r" => {
                        if let Some((name, value)) = val.split_once(':') {
                            custom_response_headers
                                .insert(name.trim().to_string(), value.trim().to_string());
                        }
                    }
                    _ => {}
                }
            }

            if target_url_str.is_empty() {
                // Bare-URL fallback (`/proxy/https%3A%2F%2F…`): `rest` is
                // still percent-encoded because the handler reads the raw
                // path (encoded slashes must survive the query-segment
                // split above). Decode before parsing, as axum's
                // `Path<String>` capture used to.
                target_url_str = urlencoding::decode(rest)
                    .map_err(|_| "Invalid target URL")?
                    .into_owned();
            } else if !path_seg.is_empty() {
                if !target_url_str.ends_with('/') {
                    target_url_str.push('/');
                }
                target_url_str.push_str(path_seg);
            }
        }

        let mut url = Url::parse(&target_url_str).map_err(|_| "Invalid target URL")?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("Invalid target URL");
        }

        if is_path_format && let Some(q) = raw_query {
            url.set_query(Some(q));
        }

        Ok(Self {
            url,
            custom_headers,
            custom_response_headers,
        })
    }
}

pub(crate) fn router() -> Router<AppState> {
    // Two shapes exist: path format `/proxy/d=…&h=…/segment/path` (what
    // upstream's playlist rewriter emits) and query format
    // `/proxy/?d=…` (what our own rewriter at `rewrite_url` emits). The
    // wildcard alone does not match the bare `/proxy/` path, which used
    // to 404 every rewritten playlist URL.
    // Mounted via `merge` (not `nest`): under `nest` the inner "/" route
    // matched `/proxy` but not `/proxy/`, and the empty route is rejected.
    // Explicit absolute patterns cover both root spellings.
    Router::new()
        .route("/proxy", any(proxy_handler))
        .route("/proxy/", any(proxy_handler))
        .route("/proxy/{*rest}", any(proxy_handler))
}

/// Validate a user-supplied custom header before handing it to reqwest /
/// axum builders, whose `header()` calls panic on invalid names/values
/// (spaces, controls, CRLF) instead of returning an error.
fn validated_header(name: &str, value: &str) -> Option<(HeaderName, HeaderValue)> {
    Some((
        HeaderName::from_bytes(name.as_bytes()).ok()?,
        HeaderValue::from_bytes(value.as_bytes()).ok()?,
    ))
}

/// Raw (still percent-encoded) remainder after the `/proxy` prefix. The
/// path-format parser splits the query segment from the appended pathname
/// at the first literal `/`, which only works while encoded slashes
/// (`%2F` inside the target URL) stay encoded — axum's `Path<String>`
/// capture decodes them and destroys that boundary.
fn rest_from_path(path: &str) -> String {
    path.strip_prefix("/proxy/")
        .or_else(|| path.strip_prefix("/proxy"))
        .unwrap_or(path)
        .to_owned()
}

pub(crate) async fn proxy_handler(
    State(state): State<AppState>,
    uri: axum::http::Uri,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    method: Method,
) -> Response {
    let rest = rest_from_path(uri.path());
    proxy_inner(state, rest, raw_query, params, headers, method).await
}

fn blocked_local_proxy_reason(
    method: &Method,
    url: &Url,
    server_port: u16,
) -> Option<&'static str> {
    if url.port_or_known_default() != Some(server_port) {
        return None;
    }
    let path = url.path();
    if path == "/update" || path.starts_with("/update/") {
        return Some("update endpoints cannot be proxied");
    }
    if *method == Method::POST && path.trim_end_matches('/') == "/trackers/refresh" {
        return Some("tracker refresh cannot be proxied");
    }
    None
}

fn has_playlist_extension(url: &Url) -> bool {
    std::path::Path::new(url.path())
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("m3u8") || e.eq_ignore_ascii_case("m3u"))
}

async fn proxy_inner(
    state: AppState,
    rest: String,
    raw_query: Option<String>,
    params: HashMap<String, String>,
    headers: HeaderMap,
    method: Method,
) -> Response {
    // The proxy is an opt-in fetch-anything surface (the web client needs
    // it for addon streams, including loopback ones, when explicitly
    // enabled). When disabled it must not fetch at all.
    if !state.settings.read().await.proxy_streams_enabled {
        return (
            StatusCode::FORBIDDEN,
            "stream proxying is disabled (proxyStreamsEnabled)",
        )
            .into_response();
    }

    let target = match ProxyTarget::parse(&rest, raw_query.as_deref(), &params) {
        Ok(t) => t,
        Err(err) => return (StatusCode::BAD_REQUEST, err).into_response(),
    };

    // Do not let the opt-in fetch-anything proxy turn a remote request into
    // an internal call to local-only tracker refresh or updater routes
    // (including via redirects).
    let mut current_method = method.clone();
    let mut current_url = target.url.clone();
    let upstream_response = {
        const MAX_REDIRECTS: usize = 10;
        let mut hops = 0usize;
        loop {
            if let Some(reason) =
                blocked_local_proxy_reason(&current_method, &current_url, state.http_addr.port())
            {
                return (StatusCode::FORBIDDEN, reason).into_response();
            }

            let mut req_builder = state
                .proxy_http_client
                .request(current_method.clone(), current_url.clone());

            for header_name in ALLOWED_REQUEST_HEADERS {
                if let Some(value) = headers.get(header_name) {
                    req_builder = req_builder.header(header_name.clone(), value);
                }
            }

            for (name, value) in &target.custom_headers {
                match validated_header(name, value) {
                    Some((header_name, header_value)) => {
                        req_builder = req_builder.header(header_name, header_value);
                    }
                    None => {
                        return (StatusCode::BAD_REQUEST, "Invalid custom header").into_response();
                    }
                }
            }

            let reply = match req_builder.send().await {
                Ok(reply) => reply,
                Err(e) => {
                    // Origin only + url-stripped error: target URLs carry tokens.
                    let error = e.without_url();
                    tracing::warn!(
                        method = %current_method,
                        target_host = %current_url.origin().ascii_serialization(),
                        error = %error,
                        "proxy upstream request failed"
                    );
                    return (StatusCode::BAD_GATEWAY, format!("Proxy error: {error}"))
                        .into_response();
                }
            };

            let status = reply.status();
            let is_redirect = matches!(
                status,
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::FOUND
                    | StatusCode::SEE_OTHER
                    | StatusCode::TEMPORARY_REDIRECT
                    | StatusCode::PERMANENT_REDIRECT
            );
            if is_redirect
                && hops < MAX_REDIRECTS
                && let Some(location) = reply
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                && let Ok(next_url) = current_url.join(location)
            {
                if matches!(
                    status,
                    StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND | StatusCode::SEE_OTHER
                ) && current_method == Method::POST
                {
                    current_method = Method::GET;
                }
                current_url = next_url;
                hops += 1;
                continue;
            }
            break reply;
        }
    };

    proxy_response(upstream_response, method, &target, &current_url).await
}

async fn proxy_response(
    upstream_response: reqwest::Response,
    method: Method,
    target: &ProxyTarget,
    final_url: &Url,
) -> Response {
    let status = upstream_response.status();
    let mut reply_builder = Response::builder().status(status);

    let res_headers = upstream_response.headers().clone();
    let content_type = res_headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let is_playlist = has_playlist_extension(&target.url)
        || has_playlist_extension(final_url)
        || content_type.contains("mpegurl");
    let should_rewrite_playlist = is_playlist && status != StatusCode::PARTIAL_CONTENT;

    for header_name in ALLOWED_RESPONSE_HEADERS {
        // Do not forward upstream Content-Length for playlists, as the rewritten playlist body size differs
        if should_rewrite_playlist && header_name == header::CONTENT_LENGTH {
            continue;
        }
        if let Some(value) = res_headers.get(header_name) {
            reply_builder = reply_builder.header(header_name.clone(), value);
        }
    }

    for (name, value) in &target.custom_response_headers {
        match validated_header(name, value) {
            Some((header_name, header_value)) => {
                reply_builder = reply_builder.header(header_name, header_value);
            }
            None => {
                return (StatusCode::BAD_REQUEST, "Invalid custom response header").into_response();
            }
        }
    }

    reply_builder = reply_builder
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, OPTIONS")
        .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "*");

    if should_rewrite_playlist && method == Method::HEAD {
        if let Some(headers) = reply_builder.headers_mut() {
            headers.remove(header::CONTENT_LENGTH);
        }
        return reply_builder.body(Body::empty()).map_or_else(
            |e| {
                tracing::error!(error = %e, "failed to build proxy response");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to build proxy response: {e}"),
                )
                    .into_response()
            },
            IntoResponse::into_response,
        );
    }

    if should_rewrite_playlist {
        let body = match upstream_response.text().await {
            Ok(body) => body,
            Err(e) => {
                let error = e.without_url();
                tracing::warn!(
                    target_host = %final_url.origin().ascii_serialization(),
                    error = %error,
                    "failed to read upstream playlist through proxy"
                );
                return (
                    StatusCode::BAD_GATEWAY,
                    format!("Failed to read upstream playlist: {error}"),
                )
                    .into_response();
            }
        };
        let rewritten = rewrite_playlist(&body, final_url);
        reply_builder = reply_builder.header(header::CONTENT_LENGTH, rewritten.len());
        return reply_builder.body(Body::from(rewritten)).map_or_else(
            |e| {
                tracing::error!(error = %e, "failed to build proxy response");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to build proxy response: {e}"),
                )
                    .into_response()
            },
            IntoResponse::into_response,
        );
    }

    let stream = upstream_response.bytes_stream();
    reply_builder.body(Body::from_stream(stream)).map_or_else(
        |e| {
            tracing::error!(error = %e, "failed to build proxy response");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to build proxy response: {e}"),
            )
                .into_response()
        },
        IntoResponse::into_response,
    )
}

fn rewrite_uri(uri: &str, base_url: &Url) -> String {
    let absolute_uri = if uri.contains("://") {
        uri.to_string()
    } else {
        base_url
            .join(uri)
            .map_or_else(|_| uri.to_string(), |u| u.to_string())
    };
    format!("/proxy/?d={}", urlencoding::encode(&absolute_uri))
}

fn rewrite_playlist(body: &str, base_url: &Url) -> String {
    let Ok(mut playlist) = m3u8_rs::parse_playlist_res(body.as_bytes()) else {
        tracing::warn!("Failed to parse playlist for URL rewriting, returning original body");
        return body.to_string();
    };

    match &mut playlist {
        Playlist::MasterPlaylist(pl) => {
            for alt in &mut pl.alternatives {
                if let Some(uri) = alt.uri.as_mut() {
                    *uri = rewrite_uri(uri, base_url);
                }
            }
            for var in &mut pl.variants {
                var.uri = rewrite_uri(&var.uri, base_url);
            }
            for sk in &mut pl.session_key {
                if let Some(uri) = sk.0.uri.as_mut() {
                    *uri = rewrite_uri(uri, base_url);
                }
            }
            for sd in &mut pl.session_data {
                if let SessionDataField::Uri(uri) = &mut sd.field {
                    *uri = rewrite_uri(uri, base_url);
                }
            }
        }
        Playlist::MediaPlaylist(pl) => {
            for seg in &mut pl.segments {
                seg.uri = rewrite_uri(&seg.uri, base_url);
                if let Some(key) = &mut seg.key
                    && let Some(uri) = key.uri.as_mut()
                {
                    *uri = rewrite_uri(uri, base_url);
                }
                if let Some(map) = &mut seg.map {
                    map.uri = rewrite_uri(&map.uri, base_url);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(body.len() + 128);
    if playlist.write_to(&mut out).is_err() {
        return body.to_string();
    }
    String::from_utf8(out).unwrap_or_else(|_| body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    fn test_target(path: &str) -> ProxyTarget {
        ProxyTarget {
            url: Url::parse(&format!("http://example.test/{path}")).expect("valid test URL"),
            custom_headers: HashMap::new(),
            custom_response_headers: HashMap::new(),
        }
    }

    async fn upstream_response(method: Method, raw_response: &'static str) -> reqwest::Response {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local upstream");
        let address = listener.local_addr().expect("local upstream address");

        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept local request");
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await;
            stream
                .write_all(raw_response.as_bytes())
                .await
                .expect("write local response");
            stream.shutdown().await.expect("close local response");
        });

        reqwest::Client::new()
            .request(method, format!("http://{address}/playlist.m3u8"))
            .send()
            .await
            .expect("receive local upstream response")
    }

    #[test]
    fn test_proxy_target_parse_standard_query() {
        let mut params = HashMap::new();
        params.insert("d".to_string(), "https://example.com/video.mp4".to_string());
        let target = ProxyTarget::parse("", None, &params).expect("valid target");
        assert_eq!(target.url.as_str(), "https://example.com/video.mp4");
        assert!(target.custom_headers.is_empty());
    }

    #[test]
    fn test_proxy_target_parse_path_format() {
        let params = HashMap::new();
        let target = ProxyTarget::parse(
            "d=https%3A%2F%2Fexample.com&h=Authorization:Bearer%20token/stream.m3u8",
            Some("token=123"),
            &params,
        )
        .expect("valid path target");

        assert_eq!(target.url.path(), "/stream.m3u8");
        assert_eq!(target.url.query(), Some("token=123"));
        assert_eq!(
            target.custom_headers.get("Authorization"),
            Some(&"Bearer token".to_string())
        );
    }

    #[test]
    fn test_rewrite_playlist() {
        let base = Url::parse("https://cdn.example.com/media/playlist.m3u8").unwrap();
        let m3u8 = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n#EXTINF:10.0,\nsegment1.ts\n#EXTINF:10.0,\nsegment2.ts\n";
        let rewritten = rewrite_playlist(m3u8, &base);
        assert!(
            rewritten.contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fsegment1.ts")
        );
        assert!(
            rewritten.contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fsegment2.ts")
        );
    }

    #[test]
    fn test_rewrite_master_and_encrypted_playlist() {
        let base = Url::parse("https://cdn.example.com/media/master.m3u8").unwrap();
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"English\",URI=\"audio/en.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO=\"audio\"\nvideo/720p.m3u8\n";
        let rewritten_master = rewrite_playlist(master, &base);
        assert!(
            rewritten_master
                .contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Faudio%2Fen.m3u8")
        );
        assert!(
            rewritten_master
                .contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fvideo%2F720p.m3u8")
        );

        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=AES-128,URI=\"keys/key.bin\"\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:6.0,\nseg0.m4s\n#EXT-X-ENDLIST\n";
        let rewritten_media = rewrite_playlist(media, &base);
        assert!(
            rewritten_media
                .contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fkeys%2Fkey.bin")
        );
        assert!(
            rewritten_media.contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Finit.mp4")
        );
        assert!(
            rewritten_media.contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fseg0.m4s")
        );
    }

    #[tokio::test]
    async fn head_playlist_omits_unknown_rewritten_content_length() {
        let upstream = upstream_response(
            Method::HEAD,
            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: 93\r\nConnection: close\r\n\r\n",
        )
        .await;

        let target = test_target("playlist.m3u8");
        let response = proxy_response(upstream, Method::HEAD, &target, &target.url).await;

        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key(header::CONTENT_LENGTH));
        assert!(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("read response body")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn head_non_playlist_preserves_upstream_content_length() {
        let upstream = upstream_response(
            Method::HEAD,
            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 1024\r\nConnection: close\r\n\r\n",
        )
        .await;

        let target = test_target("video.mp4");
        let response = proxy_response(upstream, Method::HEAD, &target, &target.url).await;

        assert_eq!(
            response.headers().get(header::CONTENT_LENGTH),
            Some(&"1024".parse().expect("valid header value"))
        );
    }

    #[tokio::test]
    async fn partial_playlist_response_preserves_range_headers_and_body() {
        let upstream = upstream_response(
            Method::GET,
            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: 30\r\nContent-Range: bytes 0-29/100\r\nConnection: close\r\n\r\n#EXTM3U\n#EXTINF:4,\nsegment.ts\n",
        )
        .await;

        let target = test_target("playlist.m3u8");
        let response = proxy_response(upstream, Method::GET, &target, &target.url).await;

        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response.headers().get(header::CONTENT_RANGE),
            Some(&"bytes 0-29/100".parse().expect("valid range header"))
        );
        assert_eq!(
            response.headers().get(header::CONTENT_LENGTH),
            Some(&"30".parse().expect("valid content length"))
        );
        assert_eq!(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("read response body"),
            "#EXTM3U\n#EXTINF:4,\nsegment.ts\n"
        );
    }

    #[tokio::test]
    async fn incomplete_upstream_playlist_returns_gateway_error() {
        let upstream = upstream_response(
            Method::GET,
            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: 20\r\nConnection: close\r\n\r\n#EXTM3U",
        )
        .await;

        let target = test_target("playlist.m3u8");
        let response = proxy_response(upstream, Method::GET, &target, &target.url).await;

        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn m3u_extension_and_mpegurl_content_type_both_trigger_rewrite() {
        // Legacy .m3u playlists carry no mpegurl content type, and
        // some CDNs serve .txt/.bin URLs with the playlist content
        // type. Either signal alone must trigger rewriting.
        for (path, _content_type) in [
            ("playlist.m3u", "text/plain"),
            ("playlist.txt", "application/vnd.apple.mpegurl"),
        ] {
            let upstream = upstream_response(
                Method::GET,
                match path {
                    "playlist.m3u" => "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 30\r\nConnection: close\r\n\r\n#EXTM3U\n#EXTINF:4,\nsegment.ts\n",
                    _ => "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: 30\r\nConnection: close\r\n\r\n#EXTM3U\n#EXTINF:4,\nsegment.ts\n",
                },
            )
            .await;

            let target = test_target(path);
            let response = proxy_response(upstream, Method::GET, &target, &target.url).await;
            assert_eq!(response.status(), StatusCode::OK);
            let rewritten = to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("read response body");

            assert!(
                rewritten
                    .windows(b"/proxy/?d=http%3A%2F%2Fexample.test%2Fsegment.ts".len())
                    .any(|window| window == b"/proxy/?d=http%3A%2F%2Fexample.test%2Fsegment.ts"),
                "expected rewritten segment URIs for {path}, got: {}",
                String::from_utf8_lossy(&rewritten)
            );
        }
    }

    #[test]
    fn rewrite_playlist_rewrites_session_key_and_session_data_uris() {
        let base = Url::parse("https://cdn.example.com/media/master.m3u8").unwrap();
        let master = "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=AES-128,URI=\"keys/session.bin\"\n#EXT-X-SESSION-DATA:DATA-ID=\"title\",URI=\"data/title.json\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nvideo.m3u8\n";
        let rewritten = rewrite_playlist(master, &base);

        assert!(
            rewritten
                .contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fkeys%2Fsession.bin"),
            "session key URI must be rewritten: {rewritten}"
        );
        assert!(
            rewritten
                .contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fdata%2Ftitle.json"),
            "session data URI must be rewritten: {rewritten}"
        );
    }

    #[test]
    fn rewrite_playlist_returns_invalid_body_unchanged() {
        let base = Url::parse("https://cdn.example.com/media/playlist.m3u8").unwrap();
        let body = "this is not a playlist\nsecond line\n";
        assert_eq!(rewrite_playlist(body, &base), body);
    }

    #[test]
    fn rewrite_playlist_handles_protocol_relative_absolute_and_query_uris() {
        let base = Url::parse("https://cdn.example.com/media/playlist.m3u8").unwrap();
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\n//cdn2.example.com/seg1.ts\n#EXTINF:6.0,\nhttps://other.example.com/seg2.ts\n#EXTINF:6.0,\nseg3.ts?token=abc\n#EXT-X-ENDLIST\n";
        let rewritten = rewrite_playlist(media, &base);

        assert!(
            rewritten.contains("/proxy/?d=https%3A%2F%2Fcdn2.example.com%2Fseg1.ts"),
            "protocol-relative URI inherits the base scheme: {rewritten}"
        );
        assert!(
            rewritten.contains("/proxy/?d=https%3A%2F%2Fother.example.com%2Fseg2.ts"),
            "absolute URI is proxied as-is: {rewritten}"
        );
        assert!(
            rewritten.contains(
                "/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fmedia%2Fseg3.ts%3Ftoken%3Dabc"
            ),
            "relative URI keeps its query inside the encoded target: {rewritten}"
        );
    }

    #[test]
    fn proxy_target_path_format_falls_back_to_the_rest_of_the_path() {
        // No d= anywhere: the whole rest is the target URL.
        let params = HashMap::new();
        let target = ProxyTarget::parse("https://example.com/video.mp4", None, &params)
            .expect("bare URL path target");
        assert_eq!(target.url.as_str(), "https://example.com/video.mp4");
    }

    #[test]
    fn proxy_target_bare_encoded_url_fallback_is_decoded() {
        // `/proxy/https%3A%2F%2F…` reaches the handler with the raw path
        // still encoded; the bare-URL fallback must percent-decode it
        // before `Url::parse` (the encoded form has no scheme separator).
        let params = HashMap::new();
        let target = ProxyTarget::parse(
            "https%3A%2F%2Fexample.com%2Fvideo.mp4%3Ftoken%3Dabc",
            None,
            &params,
        )
        .expect("encoded bare URL target");
        assert_eq!(
            target.url.as_str(),
            "https://example.com/video.mp4?token=abc"
        );
    }

    #[tokio::test]
    async fn encoded_bare_proxy_url_reaches_upstream() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind local upstream");
        let address = listener.local_addr().expect("local upstream address");
        let upstream = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept local request");
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await;
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                )
                .await
                .expect("write local response");
            stream.shutdown().await.expect("close local response");
        });

        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let settings = crate::routes::system::ServerSettings {
            proxy_streams_enabled: true,
            ..crate::routes::system::ServerSettings::default()
        };
        let state = crate::state::AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings,
            config_dir.path().to_path_buf(),
        )
        .await;

        let encoded_target = format!("http%3A%2F%2F{address}%2Fhello.txt");
        let uri: axum::http::Uri = format!("/proxy/{encoded_target}")
            .parse()
            .expect("valid request URI");
        let response = proxy_handler(
            State(state),
            uri,
            axum::extract::RawQuery(None),
            Query(HashMap::new()),
            HeaderMap::new(),
            Method::GET,
        )
        .await;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "encoded bare URL must reach the upstream handler, not 400"
        );
        assert_eq!(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("read response body"),
            "hello"
        );
        upstream.await.expect("upstream task");
    }

    #[test]
    fn proxy_target_rejects_empty_and_relative_targets() {
        for d in ["", "/relative/path.mp4", "not a url"] {
            let mut params = HashMap::new();
            params.insert("d".to_string(), d.to_string());
            assert!(
                ProxyTarget::parse("", None, &params).is_err(),
                "target {d:?} must be rejected"
            );
        }
    }

    #[test]
    fn proxy_target_standard_format_ignores_the_raw_query() {
        // In standard format the target (including its signature
        // query) is fully inside d=; the outer raw query must not
        // overwrite it.
        let mut params = HashMap::new();
        params.insert(
            "d".to_string(),
            "https://example.com/video.mp4?sig=1".to_string(),
        );
        let target =
            ProxyTarget::parse("", Some("sig=2&other=3"), &params).expect("valid standard target");
        assert_eq!(target.url.query(), Some("sig=1"));
    }

    #[test]
    fn proxy_target_header_values_keep_their_colons() {
        // Header values are URLs themselves (Referer chains); only
        // the first colon separates name from value.
        let params = HashMap::new();
        let target = ProxyTarget::parse(
            "d=https%3A%2F%2Fexample.com&h=Referer:https%3A%2F%2Fcdn.example%2Fref/page",
            None,
            &params,
        )
        .expect("valid path target");

        assert_eq!(
            target.custom_headers.get("Referer"),
            Some(&"https://cdn.example/ref".to_string())
        );
    }

    #[test]
    fn blocked_local_proxy_reason_blocks_loopback_aliases() {
        let refresh = Url::parse("http://127.0.0.2:11470/trackers/refresh").expect("valid url");
        let update = Url::parse("http://127.0.0.2:11470/update/check").expect("valid url");
        let other_port = Url::parse("http://127.0.0.2:9999/trackers/refresh").expect("valid url");

        assert!(blocked_local_proxy_reason(&Method::POST, &refresh, 11470).is_some());
        assert!(blocked_local_proxy_reason(&Method::GET, &update, 11470).is_some());
        assert!(blocked_local_proxy_reason(&Method::POST, &other_port, 11470).is_none());
    }

    #[tokio::test]
    async fn redirected_playlist_keeps_original_extension_and_rewrites_against_final_url() {
        let upstream = upstream_response(
            Method::GET,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 19\r\nConnection: close\r\n\r\n#EXTM3U\nsegment.ts\n",
        )
        .await;
        let target = test_target("media/playlist.m3u8");
        let final_url = Url::parse("https://cdn.example.com/stream/token").expect("valid url");

        let response = proxy_response(upstream, Method::GET, &target, &final_url).await;
        assert_eq!(response.status(), StatusCode::OK);
        let rewritten = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let rewritten = String::from_utf8(rewritten.to_vec()).expect("utf8");
        assert!(
            rewritten.contains("/proxy/?d=https%3A%2F%2Fcdn.example.com%2Fstream%2Fsegment.ts"),
            "unexpected rewritten playlist: {rewritten}"
        );
    }
}
