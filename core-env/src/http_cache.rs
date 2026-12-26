use std::{
    collections::HashSet,
    net::IpAddr,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use base64::Engine as _;
use http::{HeaderMap, Method, request::Parts};
use serde::Deserialize;
use stremio_core::runtime::EnvError;

use crate::{get_db_conn, sanitized_url_for_log, spawn_on_runtime};

const MAX_CACHE_BYTES: i64 = 256 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 8 * 1024 * 1024;
const MAX_AGE_SECONDS: i64 = 30 * 24 * 60 * 60;
const REVALIDATE_AFTER_SECONDS: i64 = 60;
const ACCESS_TOUCH_INTERVAL_SECONDS: i64 = 60 * 60;
const MAINTENANCE_WRITE_INTERVAL: usize = 64;
const CATALOG_MAX_RETRIES: usize = 3;
const CATALOG_RETRY_BASE_DELAY_MS: u64 = 250;

static REVALIDATING: std::sync::LazyLock<Mutex<HashSet<String>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashSet::new()));
static WRITES_SINCE_MAINTENANCE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceKind {
    Manifest,
    Catalog,
    AddonCatalog,
    Meta,
    LegacyCatalog,
    LegacyMeta,
}

impl ResourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Manifest => "manifest",
            Self::Catalog => "catalog",
            Self::AddonCatalog => "addon_catalog",
            Self::Meta => "meta",
            Self::LegacyCatalog => "legacy_catalog",
            Self::LegacyMeta => "legacy_meta",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CacheRequest {
    cache_key: String,
    resource_kind: ResourceKind,
    url: String,
    headers: HeaderMap,
}

impl CacheRequest {
    pub(crate) fn classify(parts: &Parts) -> Option<Self> {
        // Only representation headers participate in the cache identity
        // (`cache_key` hashes Accept/Accept-Language). Any other header —
        // Authorization, Cookie, an addon-specific API key — could vary
        // the response without varying the key, so such requests bypass
        // the cache entirely instead of being served another credential's
        // response.
        if parts.method != Method::GET
            || parts
                .headers
                .iter()
                .any(|(name, _)| !matches!(name.as_str(), "accept" | "accept-language"))
        {
            return None;
        }

        let mut url = url::Url::parse(&parts.uri.to_string()).ok()?;
        if !matches!(url.scheme(), "http" | "https") || is_loopback(&url) {
            return None;
        }
        url.set_fragment(None);

        let resource_kind = classify_path(&url)?;
        let canonical_url = url.to_string();
        let cache_key = cache_key(&canonical_url, &parts.headers);
        Some(Self {
            cache_key,
            resource_kind,
            url: canonical_url,
            headers: parts.headers.clone(),
        })
    }

    /// Test-only constructor: `classify` rejects loopback URLs, so fetch
    /// integration tests against a local scripted server build requests
    /// directly.
    #[cfg(test)]
    pub(crate) fn for_test(cache_key: &str, resource_kind: ResourceKind, url: String) -> Self {
        Self {
            cache_key: cache_key.to_owned(),
            resource_kind,
            url,
            headers: HeaderMap::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HttpCacheEntry {
    pub(crate) resource_kind: String,
    pub(crate) status: i64,
    pub(crate) body: Vec<u8>,
    pub(crate) etag: Option<String>,
    pub(crate) last_modified: Option<String>,
    pub(crate) stored_at: i64,
    pub(crate) validated_at: i64,
    pub(crate) accessed_at: i64,
}

impl HttpCacheEntry {
    fn validation_time(&self) -> i64 {
        if self.validated_at == 0 {
            self.stored_at
        } else {
            self.validated_at
        }
    }

    fn is_expired(&self, now: i64) -> bool {
        now.saturating_sub(self.validation_time()) > MAX_AGE_SECONDS
    }

    fn should_revalidate(&self, now: i64) -> bool {
        // A future validation timestamp (clock moved backwards after the
        // entry was stored) must revalidate now, not suppress it.
        self.validated_at == 0
            || self.validated_at > now
            || now.saturating_sub(self.validated_at) >= REVALIDATE_AFTER_SECONDS
    }

    fn should_touch_access(&self, now: i64) -> bool {
        self.accessed_at > now
            || now.saturating_sub(self.accessed_at) >= ACCESS_TOUCH_INTERVAL_SECONDS
    }
}

#[derive(Debug)]
struct NetworkResponse {
    status: u16,
    body: Vec<u8>,
    etag: Option<String>,
    last_modified: Option<String>,
    no_store: bool,
    no_cache: bool,
    vary_star: bool,
}

pub(crate) async fn fetch<OUT>(
    request: CacheRequest,
    client: reqwest::Client,
) -> Result<OUT, EnvError>
where
    for<'de> OUT: Deserialize<'de> + Send + 'static,
{
    let now = chrono::Utc::now().timestamp();
    match read_entry(&request.cache_key).await {
        Ok(Some(entry))
            if entry.resource_kind == request.resource_kind.as_str()
                && (200..300).contains(&entry.status)
                && !entry.is_expired(now) =>
        {
            match crate::deserialize_response_body::<OUT>(&entry.body) {
                Ok(value) => {
                    if entry.should_touch_access(now) {
                        schedule_access_touch(request.cache_key.clone(), now);
                    }
                    if entry.should_revalidate(now) {
                        schedule_revalidation::<OUT>(request, entry, client);
                    }
                    return Ok(value);
                }
                Err(error) => {
                    tracing::debug!(%error, "discarding corrupt cached JSON response");
                    if let Err(error) = delete_entry(&request.cache_key).await {
                        tracing::debug!(%error, "corrupt HTTP cache entry deletion failed");
                    }
                }
            }
        }
        Ok(Some(_)) => {
            if let Err(error) = delete_entry(&request.cache_key).await {
                tracing::debug!(%error, "expired HTTP cache entry deletion failed");
            }
        }
        Ok(None) => {}
        Err(error) => {
            tracing::debug!(%error, "HTTP cache read unavailable; using network");
        }
    }

    let response = send_request_with_retry(&client, &request, None).await?;

    // Mirror the uncached status rule in `fetch_http`: an error status
    // must not deserialize as a successful payload (an error body shaped
    // like OUT would otherwise succeed), and it must never be cached.
    if !(200..300).contains(&response.status) {
        let status = response.status;
        tracing::error!(
            url = %sanitized_url_for_log(&request.url),
            status,
            "HTTP cache request failed with error status"
        );
        return Err(EnvError::Fetch(crate::http_error_message(
            status,
            response.body.len(),
        )));
    }

    let value = crate::deserialize_response_body::<OUT>(&response.body)
        .map_err(|error| EnvError::Fetch(error.to_string()))?;

    if response_is_storable(&response) {
        let stored_at = chrono::Utc::now().timestamp();
        spawn_on_runtime(async move {
            if let Err(error) = write_response(&request, response, stored_at).await {
                tracing::debug!(%error, "HTTP cache write failed");
            }
        });
    }

    Ok(value)
}

fn schedule_revalidation<OUT>(request: CacheRequest, entry: HttpCacheEntry, client: reqwest::Client)
where
    for<'de> OUT: Deserialize<'de> + Send + 'static,
{
    let Some(guard) = RevalidationGuard::acquire(request.cache_key.clone()) else {
        return;
    };

    spawn_on_runtime(async move {
        let _guard = guard;
        let validators = Validators {
            etag: entry.etag.clone(),
            last_modified: entry.last_modified.clone(),
        };
        let response = match send_request(&client, &request, Some(&validators)).await {
            Ok(response) => response,
            Err(error) => {
                tracing::debug!(%error, "HTTP cache background revalidation failed");
                return;
            }
        };
        let now = chrono::Utc::now().timestamp();

        if response.no_store || response.vary_star {
            if let Err(error) = delete_entry(&request.cache_key).await {
                tracing::debug!(%error, "HTTP cache removal after cache-control failed");
            }
            return;
        }

        if response.status == reqwest::StatusCode::NOT_MODIFIED.as_u16() {
            let validated_at = if entry.validated_at == 0 || response.no_cache {
                0
            } else {
                now
            };
            if let Err(error) = mark_validated(
                &request.cache_key,
                validated_at,
                now,
                response.etag.as_deref(),
                response.last_modified.as_deref(),
            )
            .await
            {
                tracing::debug!(%error, "HTTP cache validation timestamp update failed");
            }
            return;
        }

        if !response_is_storable(&response)
            || crate::deserialize_response_body::<OUT>(&response.body).is_err()
        {
            return;
        }

        if i64::from(response.status) == entry.status
            && response.body == entry.body
            && response.etag == entry.etag
            && response.last_modified == entry.last_modified
        {
            let validated_at = if response.no_cache { 0 } else { now };
            if let Err(error) = mark_validated(
                &request.cache_key,
                validated_at,
                now,
                response.etag.as_deref(),
                response.last_modified.as_deref(),
            )
            .await
            {
                tracing::debug!(%error, "HTTP cache unchanged validation update failed");
            }
            return;
        }

        if let Err(error) = write_response(&request, response, now).await {
            tracing::debug!(%error, "HTTP cache revalidation write failed");
        }
    });
}

#[derive(Debug)]
struct Validators {
    etag: Option<String>,
    last_modified: Option<String>,
}

async fn send_request_with_retry(
    client: &reqwest::Client,
    request: &CacheRequest,
    validators: Option<&Validators>,
) -> Result<NetworkResponse, EnvError> {
    let max_retries = match request.resource_kind {
        ResourceKind::Catalog | ResourceKind::LegacyCatalog => CATALOG_MAX_RETRIES,
        _ => 0,
    };
    let mut retries = 0;

    loop {
        match send_request(client, request, validators).await {
            Ok(response) if max_retries > 0 && is_transient_http_status(response.status) => {
                if retries == max_retries {
                    return Err(EnvError::Fetch(http_status_message(response.status)));
                }
                retries += 1;
                log_catalog_retry(request, retries, Some(response.status), None);
            }
            Ok(response) => return Ok(response),
            Err(error) if retries < max_retries => {
                retries += 1;
                log_catalog_retry(request, retries, None, Some(&error));
            }
            Err(error) => return Err(error),
        }

        tokio::time::sleep(catalog_retry_delay(retries)).await;
    }
}

fn is_transient_http_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

fn catalog_retry_delay(retry: usize) -> std::time::Duration {
    let multiplier = 1_u64 << retry.saturating_sub(1).min(CATALOG_MAX_RETRIES - 1);
    std::time::Duration::from_millis(CATALOG_RETRY_BASE_DELAY_MS * multiplier)
}

fn http_status_message(status: u16) -> String {
    reqwest::StatusCode::from_u16(status)
        .ok()
        .and_then(|parsed_status| {
            parsed_status
                .canonical_reason()
                .map(|reason| format!("HTTP {status} {reason}"))
        })
        .unwrap_or_else(|| format!("HTTP {status}"))
}

fn log_catalog_retry(
    request: &CacheRequest,
    retry: usize,
    status: Option<u16>,
    error: Option<&EnvError>,
) {
    tracing::warn!(
        url = %sanitized_url_for_log(&request.url),
        retry,
        max_retries = CATALOG_MAX_RETRIES,
        status,
        error = error.map(ToString::to_string),
        "addon catalog request failed; retrying"
    );
}

async fn send_request(
    client: &reqwest::Client,
    request: &CacheRequest,
    validators: Option<&Validators>,
) -> Result<NetworkResponse, EnvError> {
    send_request_with_limit(client, request, validators, crate::MAX_HTTP_BODY_BYTES).await
}

async fn send_request_with_limit(
    client: &reqwest::Client,
    request: &CacheRequest,
    validators: Option<&Validators>,
    max_body_bytes: usize,
) -> Result<NetworkResponse, EnvError> {
    let log_url = sanitized_url_for_log(&request.url);
    let mut builder = client.get(&request.url);
    for (name, value) in &request.headers {
        builder = builder.header(name.as_str(), value.as_bytes());
    }
    if let Some(validators) = validators {
        if let Some(etag) = validators.etag.as_deref() {
            builder = builder.header(reqwest::header::IF_NONE_MATCH, etag);
        } else if let Some(last_modified) = validators.last_modified.as_deref() {
            builder = builder.header(reqwest::header::IF_MODIFIED_SINCE, last_modified);
        }
    }

    tracing::debug!(method = "GET", url = %log_url, "Sending Core API request");
    let start = std::time::Instant::now();
    let response = builder.send().await.map_err(|error| {
        let error = error.without_url();
        tracing::error!(url = %log_url, error = %error, "Core API request failed");
        EnvError::Fetch(error.to_string())
    })?;
    let elapsed = start.elapsed().as_millis();
    let status = response.status();
    if elapsed > 2_000 {
        tracing::warn!(url = %log_url, %status, elapsed_ms = elapsed, "Core API request took longer than threshold");
    } else {
        tracing::debug!(url = %log_url, %status, elapsed_ms = elapsed, "Core API request completed");
    }

    let headers = response.headers();
    let etag = header_string(headers, reqwest::header::ETAG);
    let last_modified = header_string(headers, reqwest::header::LAST_MODIFIED);
    let cache_control = header_string(headers, reqwest::header::CACHE_CONTROL)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let vary_star = headers
        .get_all(reqwest::header::VARY)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|value| value.trim() == "*");
    // Capped streaming read: `response.bytes()` would load an unbounded
    // body into memory before the storability size check ever runs.
    let body = crate::read_response_body_capped(response, max_body_bytes).await?;

    Ok(NetworkResponse {
        status: status.as_u16(),
        body,
        etag,
        last_modified,
        no_store: directive_present(&cache_control, "no-store"),
        no_cache: directive_present(&cache_control, "no-cache"),
        vary_star,
    })
}

fn response_is_storable(response: &NetworkResponse) -> bool {
    (200..300).contains(&response.status)
        && response.body.len() <= MAX_ENTRY_BYTES
        && !response.no_store
        && !response.vary_star
}

fn header_string(
    headers: &reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn directive_present(value: &str, directive: &str) -> bool {
    value
        .split(',')
        .filter_map(|part| part.split(';').next())
        .filter_map(|part| part.trim().split('=').next())
        .any(|part| part.eq_ignore_ascii_case(directive))
}

pub(crate) async fn read_entry(cache_key: &str) -> Result<Option<HttpCacheEntry>, String> {
    let conn = get_db_conn().await.map_err(|error| error.to_string())?;
    let mut rows = conn
        .query(
            "SELECT resource_kind, status, body, etag, last_modified, stored_at, validated_at, accessed_at
             FROM http_cache WHERE cache_key = ?",
            [cache_key],
        )
        .await
        .map_err(|error| error.to_string())?;
    let Some(row) = rows.next().await.map_err(|error| error.to_string())? else {
        return Ok(None);
    };

    Ok(Some(HttpCacheEntry {
        resource_kind: row.get(0).map_err(|error| error.to_string())?,
        status: row.get(1).map_err(|error| error.to_string())?,
        body: row.get(2).map_err(|error| error.to_string())?,
        etag: row.get(3).map_err(|error| error.to_string())?,
        last_modified: row.get(4).map_err(|error| error.to_string())?,
        stored_at: row.get(5).map_err(|error| error.to_string())?,
        validated_at: row.get(6).map_err(|error| error.to_string())?,
        accessed_at: row.get(7).map_err(|error| error.to_string())?,
    }))
}

async fn write_response(
    request: &CacheRequest,
    response: NetworkResponse,
    now: i64,
) -> Result<(), String> {
    let conn = get_db_conn().await.map_err(|error| error.to_string())?;
    let size_bytes = i64::try_from(response.body.len()).map_err(|error| error.to_string())?;
    let validated_at = if response.no_cache { 0 } else { now };
    conn.execute(
        "INSERT INTO http_cache (
            cache_key, resource_kind, status, body, etag, last_modified,
            stored_at, validated_at, accessed_at, size_bytes
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(cache_key) DO UPDATE SET
            resource_kind = excluded.resource_kind,
            status = excluded.status,
            body = excluded.body,
            etag = excluded.etag,
            last_modified = excluded.last_modified,
            stored_at = excluded.stored_at,
            validated_at = excluded.validated_at,
            accessed_at = excluded.accessed_at,
            size_bytes = excluded.size_bytes",
        (
            request.cache_key.clone(),
            request.resource_kind.as_str().to_owned(),
            i64::from(response.status),
            response.body,
            response.etag,
            response.last_modified,
            now,
            validated_at,
            now,
            size_bytes,
        ),
    )
    .await
    .map_err(|error| error.to_string())?;
    drop(conn);

    if WRITES_SINCE_MAINTENANCE.fetch_add(1, Ordering::Relaxed) % MAINTENANCE_WRITE_INTERVAL
        == MAINTENANCE_WRITE_INTERVAL - 1
        && let Err(error) = maintain().await
    {
        tracing::debug!(%error, "periodic HTTP cache maintenance failed");
    }
    Ok(())
}

fn schedule_access_touch(cache_key: String, now: i64) {
    spawn_on_runtime(async move {
        let Ok(conn) = get_db_conn().await else {
            return;
        };
        if let Err(error) = conn
            .execute(
                "UPDATE http_cache SET accessed_at = ? WHERE cache_key = ?",
                (now, cache_key),
            )
            .await
        {
            tracing::debug!(%error, "HTTP cache access timestamp update failed");
        }
    });
}

async fn delete_entry(cache_key: &str) -> Result<(), String> {
    let conn = get_db_conn().await.map_err(|error| error.to_string())?;
    conn.execute("DELETE FROM http_cache WHERE cache_key = ?", [cache_key])
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

async fn mark_validated(
    cache_key: &str,
    validated_at: i64,
    accessed_at: i64,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<(), String> {
    let conn = get_db_conn().await.map_err(|error| error.to_string())?;
    conn.execute(
        "UPDATE http_cache SET
            validated_at = ?,
            accessed_at = ?,
            stored_at = CASE WHEN ? = 0 THEN ? ELSE stored_at END,
            etag = COALESCE(?, etag),
            last_modified = COALESCE(?, last_modified)
         WHERE cache_key = ?",
        (
            validated_at,
            accessed_at,
            validated_at,
            accessed_at,
            etag,
            last_modified,
            cache_key,
        ),
    )
    .await
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) async fn maintain() -> Result<(), String> {
    let mut conn = get_db_conn().await.map_err(|error| error.to_string())?;
    let cutoff = chrono::Utc::now().timestamp() - MAX_AGE_SECONDS;
    conn.execute(
        "DELETE FROM http_cache WHERE validated_at > 0 AND validated_at < ?",
        [cutoff],
    )
    .await
    .map_err(|error| error.to_string())?;
    conn.execute(
        "DELETE FROM http_cache WHERE validated_at = 0 AND stored_at < ?",
        [cutoff],
    )
    .await
    .map_err(|error| error.to_string())?;

    let mut total_rows = conn
        .query("SELECT COALESCE(SUM(size_bytes), 0) FROM http_cache", ())
        .await
        .map_err(|error| error.to_string())?;
    let total = total_rows
        .next()
        .await
        .map_err(|error| error.to_string())?
        .map(|row| row.get::<i64>(0))
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    drop(total_rows);
    if total <= MAX_CACHE_BYTES {
        return Ok(());
    }

    let mut rows = conn
        .query(
            "SELECT cache_key, size_bytes FROM http_cache ORDER BY accessed_at ASC",
            (),
        )
        .await
        .map_err(|error| error.to_string())?;
    let mut remaining = total;
    let mut evictions = Vec::new();
    while remaining > MAX_CACHE_BYTES {
        let Some(row) = rows.next().await.map_err(|error| error.to_string())? else {
            break;
        };
        let cache_key: String = row.get(0).map_err(|error| error.to_string())?;
        let size_bytes: i64 = row.get(1).map_err(|error| error.to_string())?;
        remaining = remaining.saturating_sub(size_bytes.max(0));
        evictions.push(cache_key);
    }
    drop(rows);

    let transaction = conn
        .transaction()
        .await
        .map_err(|error| error.to_string())?;
    for cache_key in evictions {
        transaction
            .execute("DELETE FROM http_cache WHERE cache_key = ?", [cache_key])
            .await
            .map_err(|error| error.to_string())?;
    }
    transaction
        .commit()
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn cache_key(canonical_url: &str, headers: &HeaderMap) -> String {
    let mut identity = String::with_capacity(canonical_url.len() + 96);
    identity.push_str("GET\n");
    identity.push_str(canonical_url);
    for name in [http::header::ACCEPT, http::header::ACCEPT_LANGUAGE] {
        identity.push('\n');
        identity.push_str(name.as_str());
        identity.push(':');
        // Every value, not just the first: `send_request` forwards all of
        // them, so a second value must not collapse into the first's entry.
        let values: Vec<&str> = headers
            .get_all(&name)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .map(str::trim)
            .collect();
        identity.push_str(&values.join(","));
    }
    blake3::hash(identity.as_bytes()).to_hex().to_string()
}

fn is_loopback(url: &url::Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            // 0.0.0.0 / :: also reach the local streaming server.
            .is_ok_and(|address| address.is_loopback() || address.is_unspecified())
}

fn classify_path(url: &url::Url) -> Option<ResourceKind> {
    let path = url.path();
    if path.ends_with("/manifest.json") || path == "/manifest.json" {
        return Some(ResourceKind::Manifest);
    }
    if path.ends_with("/q.json") || path == "/q.json" {
        return classify_legacy(url);
    }
    let segments = path.split('/').filter(|segment| !segment.is_empty());
    for segment in segments {
        match segment {
            "catalog" => return Some(ResourceKind::Catalog),
            "addon_catalog" => return Some(ResourceKind::AddonCatalog),
            "meta" => return Some(ResourceKind::Meta),
            _ => {}
        }
    }
    None
}

fn classify_legacy(url: &url::Url) -> Option<ResourceKind> {
    let encoded = url
        .query_pairs()
        .find_map(|(name, value)| (name == "b").then(|| value.into_owned()))?
        .replace(' ', "+");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let value: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    match value.get("method").and_then(serde_json::Value::as_str) {
        Some("meta.find") => Some(ResourceKind::LegacyCatalog),
        Some("meta" | "meta.get") => Some(ResourceKind::LegacyMeta),
        _ => None,
    }
}

struct RevalidationGuard {
    cache_key: String,
}

impl RevalidationGuard {
    fn acquire(cache_key: String) -> Option<Self> {
        let revalidating = &*REVALIDATING;
        let inserted = {
            let mut revalidating = revalidating
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            revalidating.insert(cache_key.clone())
        };
        inserted.then(|| Self { cache_key })
    }
}

impl Drop for RevalidationGuard {
    fn drop(&mut self) {
        let revalidating = &*REVALIDATING;
        revalidating
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.cache_key);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ACCESS_TOUCH_INTERVAL_SECONDS, CATALOG_MAX_RETRIES, CacheRequest, HttpCacheEntry,
        MAX_AGE_SECONDS, MAX_ENTRY_BYTES, NetworkResponse, REVALIDATE_AFTER_SECONDS, ResourceKind,
        cache_key, catalog_retry_delay, directive_present, http_status_message,
        is_transient_http_status, response_is_storable, send_request_with_retry,
    };
    use base64::Engine as _;
    use http::Request;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn classify(url: &str) -> Option<ResourceKind> {
        let (parts, ()) = Request::get(url)
            .body(())
            .expect("valid request")
            .into_parts();
        CacheRequest::classify(&parts).map(|request| request.resource_kind)
    }

    #[test]
    fn classifies_only_the_selected_remote_resources() {
        assert_eq!(
            classify("https://example.com/manifest.json"),
            Some(ResourceKind::Manifest)
        );
        assert_eq!(
            classify("https://example.com/catalog/movie/top.json"),
            Some(ResourceKind::Catalog)
        );
        assert_eq!(
            classify("https://example.com/meta/series/tt1.json"),
            Some(ResourceKind::Meta)
        );
        assert_eq!(classify("https://example.com/stream/movie/tt1.json"), None);
        assert_eq!(
            classify("https://example.com/subtitles/movie/tt1.json"),
            None
        );
        assert_eq!(
            classify("http://127.0.0.1:11470/catalog/movie/top.json"),
            None
        );
    }

    #[test]
    fn authenticated_requests_bypass_cache() {
        let (parts, ()) = Request::get("https://example.com/catalog/movie/top.json")
            .header(http::header::AUTHORIZATION, "Bearer private")
            .body(())
            .expect("valid request")
            .into_parts();

        assert!(CacheRequest::classify(&parts).is_none());
    }

    #[test]
    fn legacy_classifier_accepts_meta_and_rejects_streams() {
        let meta = base64::engine::general_purpose::STANDARD
            .encode(r#"{"jsonrpc":"2.0","method":"meta.find","params":[]}"#);
        let stream = base64::engine::general_purpose::STANDARD
            .encode(r#"{"jsonrpc":"2.0","method":"stream.find","params":[]}"#);

        assert_eq!(
            classify(&format!("https://example.com/q.json?b={meta}")),
            Some(ResourceKind::LegacyCatalog)
        );
        assert_eq!(
            classify(&format!("https://example.com/q.json?b={stream}")),
            None
        );
    }

    #[test]
    fn catalog_retry_policy_is_bounded_and_transient_only() {
        assert_eq!(CATALOG_MAX_RETRIES, 3);
        assert!(is_transient_http_status(408));
        assert!(is_transient_http_status(429));
        assert!(is_transient_http_status(500));
        assert!(is_transient_http_status(504));
        assert!(is_transient_http_status(599));
        assert!(!is_transient_http_status(400));
        assert!(!is_transient_http_status(404));
        assert!(!is_transient_http_status(200));
        assert_eq!(catalog_retry_delay(1).as_millis(), 250);
        assert_eq!(catalog_retry_delay(2).as_millis(), 500);
        assert_eq!(catalog_retry_delay(3).as_millis(), 1_000);
        assert_eq!(http_status_message(504), "HTTP 504 Gateway Timeout");
    }

    #[tokio::test]
    async fn catalog_request_succeeds_after_three_transient_failures() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test server");
        let address = listener.local_addr().expect("test server address");
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = Arc::clone(&attempts);
        let server = tokio::spawn(async move {
            for attempt in 0..=CATALOG_MAX_RETRIES {
                let (mut stream, _) = listener.accept().await.expect("accept request");
                let mut request = [0_u8; 1024];
                let _ = stream.read(&mut request).await.expect("read request");
                server_attempts.fetch_add(1, Ordering::SeqCst);
                let (status, body) = if attempt < CATALOG_MAX_RETRIES {
                    ("504 Gateway Timeout", "retry")
                } else {
                    ("200 OK", "{}")
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream
                    .write_all(response.as_bytes())
                    .await
                    .expect("write response");
            }
        });
        let request = CacheRequest {
            cache_key: "retry-test".to_owned(),
            resource_kind: ResourceKind::Catalog,
            url: format!("http://{address}/catalog/movie/top.json"),
            headers: http::HeaderMap::new(),
        };

        let response = send_request_with_retry(&reqwest::Client::new(), &request, None)
            .await
            .expect("fourth request succeeds");
        server.await.expect("test server");

        assert_eq!(response.status, 200);
        assert_eq!(attempts.load(Ordering::SeqCst), CATALOG_MAX_RETRIES + 1);
    }

    #[test]
    fn cache_identity_is_hashed_and_representation_sensitive() {
        let mut headers = http::HeaderMap::new();
        let first = cache_key("https://example.com/meta/movie/tt1.json", &headers);
        headers.insert(http::header::ACCEPT_LANGUAGE, "fr".parse().expect("header"));
        let second = cache_key("https://example.com/meta/movie/tt1.json", &headers);

        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
        assert!(!first.contains("example.com"));
    }

    #[test]
    fn no_cache_entries_revalidate_on_every_hit_without_immediate_expiry() {
        let entry = HttpCacheEntry {
            resource_kind: "meta".to_owned(),
            status: 200,
            body: Vec::new(),
            etag: None,
            last_modified: None,
            stored_at: 10_000,
            validated_at: 0,
            accessed_at: 10_000,
        };

        assert!(entry.should_revalidate(10_001));
        assert!(!entry.is_expired(10_001));
    }

    #[test]
    fn non_get_cookie_and_non_http_requests_bypass_cache() {
        let (parts, ()) = Request::post("https://example.com/catalog/movie/top.json")
            .body(())
            .expect("valid request")
            .into_parts();
        assert!(CacheRequest::classify(&parts).is_none());

        let (parts, ()) = Request::get("https://example.com/catalog/movie/top.json")
            .header(http::header::COOKIE, "session=private")
            .body(())
            .expect("valid request")
            .into_parts();
        assert!(CacheRequest::classify(&parts).is_none());

        assert_eq!(classify("ftp://example.com/catalog/movie/top.json"), None);
    }

    #[test]
    fn loopback_hosts_bypass_cache_by_name_and_ipv6() {
        assert_eq!(
            classify("http://localhost:11470/catalog/movie/top.json"),
            None
        );
        assert_eq!(classify("http://[::1]:11470/catalog/movie/top.json"), None);
        // A public host that merely starts with "localhost" is remote.
        assert_eq!(
            classify("https://localhost.example.com/catalog/movie/top.json"),
            Some(ResourceKind::Catalog)
        );
    }

    #[test]
    fn manifest_and_catalog_paths_match_by_whole_segment() {
        assert_eq!(
            classify("https://example.com/api/manifest.json"),
            Some(ResourceKind::Manifest)
        );
        assert_eq!(
            classify("https://example.com/catalogue/movie/top.json"),
            None
        );
        assert_eq!(classify("https://example.com/metax/movie.json"), None);
    }

    #[test]
    fn fragment_does_not_change_cache_identity() {
        let key = |url: &str| {
            let (parts, ()) = Request::get(url)
                .body(())
                .expect("valid request")
                .into_parts();
            CacheRequest::classify(&parts)
                .expect("cacheable request")
                .cache_key
        };

        assert_eq!(
            key("https://example.com/meta/movie/tt1.json#section"),
            key("https://example.com/meta/movie/tt1.json")
        );
    }

    #[test]
    fn accept_header_is_part_of_cache_identity() {
        let mut headers = http::HeaderMap::new();
        headers.insert(
            http::header::ACCEPT,
            "application/json".parse().expect("header"),
        );
        let first = cache_key("https://example.com/meta/movie/tt1.json", &headers);
        headers.insert(http::header::ACCEPT, "text/html".parse().expect("header"));
        let second = cache_key("https://example.com/meta/movie/tt1.json", &headers);

        assert_ne!(first, second);
    }

    #[test]
    fn response_storable_matrix() {
        let response = |status, body_len, no_store, vary_star| NetworkResponse {
            status,
            body: vec![0; body_len],
            etag: None,
            last_modified: None,
            no_store,
            no_cache: false,
            vary_star,
        };

        assert!(response_is_storable(&response(200, 10, false, false)));
        assert!(response_is_storable(&response(299, 10, false, false)));
        assert!(!response_is_storable(&response(300, 10, false, false)));
        assert!(!response_is_storable(&response(404, 10, false, false)));
        assert!(response_is_storable(&response(
            200,
            MAX_ENTRY_BYTES,
            false,
            false
        )));
        assert!(!response_is_storable(&response(
            200,
            MAX_ENTRY_BYTES + 1,
            false,
            false
        )));
        assert!(!response_is_storable(&response(200, 10, true, false)));
        assert!(!response_is_storable(&response(200, 10, false, true)));
    }

    #[test]
    fn entry_expiry_and_revalidate_boundaries_are_exact() {
        let entry = HttpCacheEntry {
            resource_kind: "meta".to_owned(),
            status: 200,
            body: Vec::new(),
            etag: None,
            last_modified: None,
            stored_at: 10_000,
            validated_at: 10_000,
            accessed_at: 10_000,
        };

        assert!(!entry.is_expired(10_000 + MAX_AGE_SECONDS));
        assert!(entry.is_expired(10_000 + MAX_AGE_SECONDS + 1));
        assert!(!entry.should_revalidate(10_000 + REVALIDATE_AFTER_SECONDS - 1));
        assert!(entry.should_revalidate(10_000 + REVALIDATE_AFTER_SECONDS));
        assert!(!entry.should_touch_access(10_000 + ACCESS_TOUCH_INTERVAL_SECONDS - 1));
        assert!(entry.should_touch_access(10_000 + ACCESS_TOUCH_INTERVAL_SECONDS));
        assert!(entry.should_touch_access(9_999));
    }

    #[test]
    fn cache_control_directives_are_case_insensitive() {
        // Directive names are case-insensitive (RFC 9111); a server
        // sending "No-Store" must not have its response cached.
        assert!(directive_present("No-Store", "no-store"));
        assert!(directive_present("max-age=60, NO-CACHE", "no-cache"));
        assert!(directive_present("no-store=1", "no-store"));
        assert!(!directive_present("x-no-store", "no-store"));
        assert!(!directive_present("max-age=60", "no-store"));
    }

    #[test]
    fn unspecified_addresses_bypass_cache_like_loopback() {
        // 0.0.0.0 / :: reach the local streaming server on Linux but are
        // not `is_loopback`; caching them would serve a local-server
        // response to a later remote request for the same URL shape.
        assert_eq!(
            classify("http://0.0.0.0:11470/catalog/movie/top.json"),
            None
        );
        assert_eq!(classify("http://[::]:11470/catalog/movie/top.json"), None);
    }

    #[test]
    fn requests_with_non_representation_headers_bypass_cache() {
        // Any header outside the Accept/Accept-Language identity could
        // vary the response without varying the cache key.
        for (name, value) in [
            ("X-Api-Key", "secret"),
            ("X-Addon-Token", "secret"),
            (http::header::AUTHORIZATION.as_str(), "Bearer x"),
            (http::header::COOKIE.as_str(), "a=b"),
        ] {
            let (parts, ()) = Request::get("https://example.com/catalog/movie/top.json")
                .header(name, value)
                .body(())
                .expect("valid request")
                .into_parts();
            assert!(
                CacheRequest::classify(&parts).is_none(),
                "{name} header must bypass the cache"
            );
        }

        // Representation headers alone remain cacheable.
        let (parts, ()) = Request::get("https://example.com/catalog/movie/top.json")
            .header(http::header::ACCEPT, "application/json")
            .header(http::header::ACCEPT_LANGUAGE, "en")
            .body(())
            .expect("valid request")
            .into_parts();
        assert!(CacheRequest::classify(&parts).is_some());
    }

    #[test]
    fn second_accept_value_changes_cache_identity() {
        let mut headers = http::HeaderMap::new();
        headers.append(
            http::header::ACCEPT,
            "application/json".parse().expect("header"),
        );
        let single = cache_key("https://example.com/meta/movie/tt1.json", &headers);
        headers.append(http::header::ACCEPT, "text/html".parse().expect("header"));
        let doubled = cache_key("https://example.com/meta/movie/tt1.json", &headers);

        assert_ne!(
            single, doubled,
            "a forwarded second Accept value must not collapse into the first entry"
        );
    }

    #[test]
    fn future_validation_timestamp_revalidates_instead_of_suppressing() {
        let mut entry = HttpCacheEntry {
            resource_kind: "meta".to_owned(),
            status: 200,
            body: Vec::new(),
            etag: None,
            last_modified: None,
            stored_at: 10_000,
            validated_at: 10_000 + 3_600,
            accessed_at: 10_000,
        };

        // Clock skew: validated_at is an hour in the future relative to
        // `now`. The entry is not expired, but must not suppress
        // revalidation for the skewed duration.
        assert!(!entry.is_expired(10_000));
        assert!(entry.should_revalidate(10_000));

        entry.validated_at = 0;
        entry.stored_at = 10_000 + 3_600;
        assert!(entry.should_revalidate(10_000));
        assert!(!entry.is_expired(10_000));
    }

    #[tokio::test]
    async fn oversized_cached_response_body_is_rejected_before_parsing() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test server");
        let address = listener.local_addr().expect("test server address");
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept request");
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await;
            let body = "z".repeat(4096);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
        });

        let request = CacheRequest {
            cache_key: "oversized-test".to_owned(),
            resource_kind: ResourceKind::Catalog,
            url: format!("http://{address}/catalog/movie/top.json"),
            headers: http::HeaderMap::new(),
        };
        let error = super::send_request_with_limit(&reqwest::Client::new(), &request, None, 1024)
            .await
            .expect_err("a body over the cap must fail instead of loading into memory");
        assert!(
            format!("{error:?}").contains("exceeds 1024"),
            "cap named in error: {error:?}"
        );
        server.await.expect("test server");
    }

    #[test]
    fn duplicate_revalidation_guard_returns_none_without_deadlock() {
        use super::RevalidationGuard;

        let key = "test-revalidation-key".to_owned();
        let first = RevalidationGuard::acquire(key.clone());
        assert!(first.is_some());
        assert!(RevalidationGuard::acquire(key.clone()).is_none());
        drop(first);
        assert!(RevalidationGuard::acquire(key).is_some());
    }
}
