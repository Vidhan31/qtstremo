//! Safe outbound HTTP(S) fetching for media downloads and assets with SSRF protection.

use crate::downloader::types::{MAX_ASSET_BYTES, guess_asset_content_type};
use crate::net::{
    LookupFuture, PublicOnlyResolver, preflight_public_url, system_dns_lookup,
    validate_public_redirect,
};
use reqwest::header::{self, HeaderMap, HeaderName, HeaderValue};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// Maximum redirects followed manually on outbound media and asset requests.
pub const MAX_REDIRECTS: usize = 5;

/// Asset request timeout matching upstream server.js 4.25.2.
pub const ASSET_TIMEOUT: Duration = Duration::from_secs(30);

/// Optional read-only cache lookup supplied by the host client so cached image
/// bytes can be reused without re-fetching from the network.
pub trait ImageCacheLookup: Send + Sync {
    /// Returns cached encoded bytes for `url` if already present, never fetching.
    fn get_cached_bytes(
        &self,
        url: String,
    ) -> Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send + '_>>;
}

/// Builds a reqwest client that forbids automatic redirects and resolves only public IPs.
#[must_use]
pub fn build_public_client() -> reqwest::Client {
    build_public_client_with_lookup(system_dns_lookup)
}

pub(crate) fn build_public_client_with_lookup(lookup: fn(&str) -> LookupFuture) -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(PublicOnlyResolver::with_lookup(lookup)))
        .pool_idle_timeout(Some(Duration::from_secs(90)))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Validates and converts caller-supplied HTTPS request headers, rejecting CR/LF
/// and hop-by-hop headers that must not be forged.
#[must_use]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "single scheme flag distinguishing HTTPS origins from plain HTTP"
)]
pub fn sanitize_request_headers(headers: &[(String, String)], is_https: bool) -> HeaderMap {
    let mut map = HeaderMap::new();
    if !is_https {
        return map;
    }
    for (name, value) in headers {
        let name = name.trim();
        let value = value.trim();
        if name.is_empty()
            || name.contains(['\r', '\n', ':'])
            || value.contains(['\r', '\n'])
            || matches!(
                name.to_ascii_lowercase().as_str(),
                "host" | "range" | "if-range" | "content-length" | "transfer-encoding"
            )
        {
            continue;
        }
        if let (Ok(hname), Ok(hval)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            map.insert(hname, hval);
        }
    }
    map
}

/// Rejects plaintext HTTP URLs carrying embedded userinfo credentials so reqwest
/// cannot transmit Basic authorization headers without encryption.
///
/// # Errors
///
/// Returns an error string when `url` uses `http://` and specifies a username or password.
pub fn reject_plaintext_http_credentials(url: &Url) -> Result<(), String> {
    if url.scheme() == "http" && (!url.username().is_empty() || url.password().is_some()) {
        return Err("plaintext HTTP URLs must not contain credentials".to_owned());
    }
    Ok(())
}

/// Sends a GET request while validating every redirect hop for public-host SSRF safety.
///
/// # Errors
///
/// Returns a user-safe error string if validation, DNS resolution, redirects, or transport fail.
pub async fn get_public_following_redirects(
    client: &reqwest::Client,
    initial_url: Url,
    extra_headers: &[(String, String)],
    range: Option<(u64, Option<&str>)>,
    timeout: Option<Duration>,
    lookup: fn(&str) -> LookupFuture,
) -> Result<(Url, reqwest::Response), String> {
    let initial_origin = initial_url.origin();
    let mut current = initial_url;
    let mut send_extra_headers = true;
    let mut redirects = 0usize;
    loop {
        reject_plaintext_http_credentials(&current)?;
        preflight_public_url(&current, lookup).await?;
        if current.origin() != initial_origin {
            // Once a redirect leaves the initial origin, permanently drop caller-supplied
            // headers (including Authorization/Cookie) for this and all subsequent hops.
            send_extra_headers = false;
        }
        let hop_headers = if send_extra_headers {
            extra_headers
        } else {
            &[]
        };
        let headers = sanitize_request_headers(hop_headers, current.scheme() == "https");
        let mut req = client.get(current.clone()).headers(headers);
        if let Some(limit) = timeout {
            req = req.timeout(limit);
        }
        if let Some((offset, validator)) = range
            && offset > 0
        {
            req = req.header(header::RANGE, format!("bytes={offset}-"));
            if let Some(val) = validator
                && !val.trim().is_empty()
            {
                req = req.header(header::IF_RANGE, val.trim());
            }
        }
        let resp = req
            .send()
            .await
            .map_err(|err| format!("request failed: {}", err.without_url()))?;
        if !resp.status().is_redirection() {
            return Ok((current, resp));
        }
        let Some(location) = resp
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
        else {
            return Ok((current, resp));
        };
        if redirects >= MAX_REDIRECTS {
            return Err("too many redirects".to_owned());
        }
        current = validate_public_redirect(&current, &location)?;
        redirects += 1;
    }
}

/// Parses an HTTP `Content-Range: bytes start-end/total` response header.
#[must_use]
pub fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let total = if total_part.trim() == "*" {
        None
    } else {
        Some(total_part.trim().parse::<u64>().ok()?)
    };
    let (start_s, end_s) = range_part.trim().split_once('-')?;
    let start = start_s.trim().parse::<u64>().ok()?;
    let end = end_s.trim().parse::<u64>().ok()?;
    (start <= end).then_some((start, end, total))
}

/// Extracts a strong `ETag` (non-weak `W/` tags rejected) for `If-Range` validation.
#[must_use]
pub fn extract_strong_etag(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::ETAG)?.to_str().ok()?.trim();
    (!value.is_empty()
        && !value.starts_with("W/")
        && value.starts_with('"')
        && value.ends_with('"'))
    .then(|| value.to_owned())
}

/// Extracts `Last-Modified` header value when present.
#[must_use]
pub fn extract_last_modified(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::LAST_MODIFIED)?
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Returns `true` when response content type or URL clearly represents a manifest
/// or HTML error page rather than a playable offline media file.
#[must_use]
pub fn is_unplayable_media_response(content_type: Option<&str>, url: &Url) -> bool {
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/html")
            || lower.contains("application/xhtml")
            || lower.contains("mpegurl")
            || lower.contains("dash+xml")
        {
            return true;
        }
    }
    let path = std::path::Path::new(url.path());
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u8") || ext.eq_ignore_ascii_case("mpd"))
}

/// Lightweight magic-byte check rejecting HTML/XML/empty payloads for artwork assets.
#[must_use]
pub fn is_valid_artwork_bytes(bytes: &[u8]) -> bool {
    if bytes.len() < 8 {
        return false;
    }
    let is_png = bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let is_gif = bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a");
    let is_webp = bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
    let is_bmp = bytes.starts_with(b"BM");
    let is_avif = bytes.len() >= 12 && &bytes[4..8] == b"ftyp";
    is_png || is_jpeg || is_gif || is_webp || is_bmp || is_avif
}

/// Fetches an asset body capped at [`MAX_ASSET_BYTES`] and returns `(bytes, content_type)`.
///
/// # Errors
///
/// Returns a user-safe error string if the fetch fails, exceeds size limits, or fails validation.
pub async fn fetch_asset_bytes(
    client: &reqwest::Client,
    url_str: &str,
    key: &str,
    image_cache: Option<&dyn ImageCacheLookup>,
    lookup: fn(&str) -> LookupFuture,
) -> Result<(Vec<u8>, String), String> {
    let is_artwork = matches!(key, "poster" | "background" | "logo" | "thumbnail");
    if is_artwork
        && let Some(cache) = image_cache
        && let Some(cached) = cache.get_cached_bytes(url_str.to_owned()).await
        && cached.len() <= MAX_ASSET_BYTES
        && is_valid_artwork_bytes(&cached)
    {
        let ct = guess_asset_content_type(None, key, Some(url_str));
        return Ok((cached, ct));
    }

    let url = Url::parse(url_str).map_err(|_| "invalid asset url".to_owned())?;
    let (final_url, mut resp) =
        get_public_following_redirects(client, url, &[], None, Some(ASSET_TIMEOUT), lookup).await?;
    if !resp.status().is_success() {
        return Err(format!(
            "asset request returned HTTP {}",
            resp.status().as_u16()
        ));
    }
    if let Some(len) = resp.content_length()
        && usize::try_from(len).is_ok_and(|n| n > MAX_ASSET_BYTES)
    {
        return Err("asset exceeds 10 MiB limit".to_owned());
    }
    let response_ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|err| format!("asset read failed: {}", err.without_url()))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_ASSET_BYTES {
            return Err("asset exceeds 10 MiB limit".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Err("asset response was empty".to_owned());
    }
    if is_artwork && !is_valid_artwork_bytes(&bytes) {
        return Err("asset response is not a supported image".to_owned());
    }
    let ct = guess_asset_content_type(response_ct.as_deref(), key, Some(final_url.as_str()));
    Ok((bytes, ct))
}
