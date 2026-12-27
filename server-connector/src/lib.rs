//! Client connector for communicating with the Stremio streaming server.

use anyhow::Context;
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Streaming server configuration payload exchanged with `/settings`.
/// `Debug` is hand-written below: the payload carries the proxy password,
/// so no field (password included) may ever render through `{:?}`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "JSON settings payload mirrors upstream Stremio server.js schema"
)]
pub struct SettingsPayload {
    /// Root directory for torrent and archive cache storage.
    #[serde(rename = "cacheRoot", default)]
    pub cache_root: String,
    /// Maximum cache size in bytes (`None` means unlimited / Infinite).
    #[serde(rename = "cacheSize", default)]
    pub cache_size: Option<f64>,
    /// Whether HTTP stream proxying is enabled.
    #[serde(rename = "proxyStreamsEnabled", default)]
    pub proxy_streams_enabled: bool,
    /// Maximum number of concurrent `BitTorrent` peer connections.
    #[serde(rename = "btMaxConnections", default)]
    pub bt_max_connections: u64,
    /// `BitTorrent` handshake timeout in milliseconds.
    #[serde(rename = "btHandshakeTimeout", default)]
    pub bt_handshake_timeout: u64,
    /// `BitTorrent` piece request timeout in milliseconds.
    #[serde(rename = "btRequestTimeout", default)]
    pub bt_request_timeout: u64,
    /// Soft download speed limit in bytes per second.
    #[serde(rename = "btDownloadSpeedSoftLimit", default)]
    pub bt_download_speed_soft_limit: f64,
    /// Hard download speed limit in bytes per second.
    #[serde(rename = "btDownloadSpeedHardLimit", default)]
    pub bt_download_speed_hard_limit: f64,
    /// Minimum number of peers considered stable.
    #[serde(rename = "btMinPeersForStable", default)]
    pub bt_min_peers_for_stable: u64,
    /// Whether `BitTorrent` DHT is enabled.
    #[serde(rename = "btEnableDht", default)]
    pub bt_enable_dht: bool,
    /// Whether `BitTorrent` peer exchange (PEX) is enabled.
    #[serde(rename = "btEnablePex", default)]
    pub bt_enable_pex: bool,
    /// Whether `BitTorrent` local service discovery (LSD) is enabled.
    #[serde(rename = "btEnableLsd", default)]
    pub bt_enable_lsd: bool,
    /// `BitTorrent` protocol encryption mode.
    #[serde(rename = "btEncryptionMode", default)]
    pub bt_encryption_mode: String,
    /// Whether `BitTorrent` anonymous mode is enabled.
    #[serde(rename = "btAnonymousMode", default)]
    pub bt_anonymous_mode: bool,
    /// Whether multiple `BitTorrent` connections per IP are permitted.
    #[serde(rename = "btAllowMultipleConnectionsPerIp", default)]
    pub bt_allow_multiple_connections_per_ip: bool,
    /// Comma-separated `BitTorrent` listen interfaces.
    #[serde(rename = "btListenInterfaces", default)]
    pub bt_listen_interfaces: String,
    /// Comma-separated `BitTorrent` outgoing interfaces.
    #[serde(rename = "btOutgoingInterfaces", default)]
    pub bt_outgoing_interfaces: String,
    /// Starting port for outgoing `BitTorrent` connections.
    #[serde(rename = "btOutgoingPort", default)]
    pub bt_outgoing_port: u16,
    /// Number of outgoing `BitTorrent` ports to bind.
    #[serde(rename = "btNumOutgoingPorts", default)]
    pub bt_num_outgoing_ports: u16,
    /// Proxy type for `BitTorrent` traffic.
    #[serde(rename = "btProxyType", default)]
    pub bt_proxy_type: String,
    /// Proxy hostname for `BitTorrent` traffic.
    #[serde(rename = "btProxyHost", default)]
    pub bt_proxy_host: String,
    /// Proxy port for `BitTorrent` traffic.
    #[serde(rename = "btProxyPort", default)]
    pub bt_proxy_port: u16,
    /// Proxy username for `BitTorrent` traffic.
    #[serde(rename = "btProxyUsername", default)]
    pub bt_proxy_username: String,
    /// Proxy password for `BitTorrent` traffic.
    #[serde(rename = "btProxyPassword", default)]
    pub bt_proxy_password: String,
    /// Whether to resolve hostnames through the proxy.
    #[serde(rename = "btProxyHostnames", default)]
    pub bt_proxy_hostnames: bool,
    /// Whether to proxy `BitTorrent` peer connections.
    #[serde(rename = "btProxyPeerConnections", default)]
    pub bt_proxy_peer_connections: bool,
    /// Whether to proxy `BitTorrent` tracker connections.
    #[serde(rename = "btProxyTrackerConnections", default)]
    pub bt_proxy_tracker_connections: bool,
    /// Whether to send the target host in CONNECT requests.
    #[serde(rename = "btProxySendHostInConnect", default)]
    pub bt_proxy_send_host_in_connect: bool,
    /// Whether to validate TLS certificates for HTTPS trackers.
    #[serde(rename = "btValidateHttpsTrackers", default)]
    pub bt_validate_https_trackers: bool,
    /// Whether SSRF mitigation is enabled for `BitTorrent` trackers/peers.
    #[serde(rename = "btSsrfMitigation", default)]
    pub bt_ssrf_mitigation: bool,
    /// Whether automatic updates are enabled.
    #[serde(rename = "autoUpdateEnabled", default)]
    pub auto_update_enabled: bool,
    /// Selected update channel (e.g. `stable`, `prerelease`).
    #[serde(rename = "updateChannel", default)]
    pub update_channel: String,
    /// Interval between update checks in hours.
    #[serde(rename = "updateCheckIntervalHours", default)]
    pub update_check_interval_hours: u64,
    /// Whether torrent seeding after download completion is enabled.
    #[serde(rename = "seedingEnabled", default)]
    pub seeding_enabled: bool,
}

impl std::fmt::Debug for SettingsPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsPayload").finish_non_exhaustive()
    }
}

/// Snapshot of active server log file paths.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogsSnapshot {
    /// Directory containing log files. Required on the wire: a
    /// payload without it is not a logs snapshot (an error body or
    /// an empty object), and must not deserialize into an empty
    /// directory that callers then present as "no logs".
    #[serde(alias = "logDir")]
    pub log_dir: String,
    /// Path to the current human-readable log file, if any.
    #[serde(default, alias = "currentHumanLog")]
    pub current_human_log: Option<String>,
    /// Path to the current JSON-structured log file, if any.
    #[serde(default, alias = "currentJsonLog")]
    pub current_json_log: Option<String>,
}

/// Tail contents of the current server log file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrentLogTail {
    /// Path to the log file that was read, if any.
    #[serde(default)]
    pub path: Option<String>,
    /// Recent log text content.
    pub content: String,
}

/// Changelog and update status payload returned by `/update/changelog`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogPayload {
    /// Currently running application version.
    pub current_version: String,
    /// Latest available version, if known.
    pub latest_version: Option<String>,
    /// Release tag associated with the latest version.
    pub tag: Option<String>,
    /// URL to the release page.
    pub release_url: Option<String>,
    /// Publication timestamp string.
    pub published_at: Option<String>,
    /// Active update channel.
    pub channel: String,
    /// Current update state.
    pub state: String,
    /// Parsed changelog sections.
    pub sections: Vec<ChangelogSectionPayload>,
    /// Error message if fetching the changelog failed.
    pub error: Option<String>,
}

/// A categorized section of changelog entries.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogSectionPayload {
    /// Section heading (e.g. `Bug Fixes`).
    pub title: String,
    /// Bullet items in this section.
    pub items: Vec<String>,
}

/// Abstraction for querying and configuring the streaming server.
#[async_trait::async_trait]
pub trait ServerConnector: Send + Sync + 'static {
    /// Fetches settings together with the server-reported version.
    /// The default drops the version; the HTTP/in-process transports
    /// override it with the payload's own `serverVersion`.
    async fn get_settings_snapshot(&self) -> Result<SettingsSnapshot> {
        Ok(SettingsSnapshot {
            settings: self.get_settings().await?,
            server_version: String::new(),
        })
    }
    /// Fetches the current server settings.
    async fn get_settings(&self) -> Result<SettingsPayload>;
    /// Applies updated server settings.
    async fn apply_settings(&self, settings: SettingsPayload) -> Result<()>;
    /// Fetches the active log directory and file paths.
    async fn get_logs(&self) -> Result<LogsSnapshot>;
    /// Fetches the tail of the current server log.
    async fn get_current_log(&self) -> Result<CurrentLogTail>;
    /// Endpoint URL this connector targets, when it knows one.
    /// `None` for connectors that cannot report it (callers that need
    /// the destination must keep their current connector unchanged).
    fn server_url(&self) -> Option<String> {
        None
    }
    /// Fetches release changelog details, optionally bypassing cache when `force` is true.
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Trait method mirrors /update/changelog?force= query parameter"
    )]
    async fn get_changelog(&self, force: bool) -> Result<ChangelogPayload>;
    /// Exports a zipped diagnostics bundle from the server.
    async fn export_diagnostics(&self) -> Result<Vec<u8>>;
}

#[cfg(feature = "in-process")]
static IN_PROCESS_ROUTER: std::sync::RwLock<Option<(u64, axum::Router)>> =
    std::sync::RwLock::new(None);

#[cfg(feature = "in-process")]
fn in_process_router() -> Result<axum::Router> {
    let generation = stream_server::global_state_generation();
    if let Ok(guard) = IN_PROCESS_ROUTER.read()
        && let Some((cached_gen, router)) = guard.as_ref()
        && *cached_gen == generation
    {
        return Ok(router.clone());
    }

    let (generation, app_state) = {
        let guard = stream_server::GLOBAL_STATE
            .read()
            .map_err(|e| anyhow::anyhow!("Failed to read GLOBAL_STATE lock: {e}"))?;
        let generation = stream_server::global_state_generation();
        let Some(app_state) = guard.clone() else {
            drop(guard);
            if let Ok(mut cache) = IN_PROCESS_ROUTER.write() {
                *cache = None;
            }
            return Err(anyhow::anyhow!("stream-server AppState is not initialized"));
        };
        (generation, app_state)
    };
    let router = stream_server::build_router(app_state);
    if let Ok(mut cache) = IN_PROCESS_ROUTER.write() {
        *cache = Some((generation, router.clone()));
    }
    Ok(router)
}

/// Default [`ServerConnector`] implementation supporting both in-process Axum dispatch and HTTP.
#[derive(Debug)]
pub struct AppServerConnector {
    server_url: String,
    http_client: reqwest::Client,
}

/// Combined settings and server version snapshot returned by `/settings`.
///
/// Two response shapes exist in the wild and both must parse:
/// - the flat upstream shape (`{"serverVersion": …, "cacheRoot": …, …}`),
/// - this server's nested shape (`{"baseUrl": …, "values": {…settings…}}`,
///   mirroring the `SettingsResponse` format stremio-core expects).
///
/// A payload carrying neither shape — an error body, a future schema that
/// renamed the fields, `{}`, or a partial payload missing fields
/// stremio-core requires — is rejected instead of deserializing through
/// per-field defaults into zero-valued fields that a later
/// `apply_settings` would write back over the server's real configuration.
#[derive(Debug)]
pub struct SettingsSnapshot {
    /// Server settings payload.
    pub settings: SettingsPayload,
    /// Server version string.
    pub server_version: String,
}

impl<'de> serde::Deserialize<'de> for SettingsSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        /// Fields stremio-core's streaming-server `Settings` requires
        /// (no serde default upstream): a real `/settings` response
        /// always carries every one of them. Requiring all of them —
        /// not just any one sentinel — keeps a partial or truncated
        /// payload from deserializing through per-field defaults into
        /// zeroes that a later read-modify-write would persist over
        /// the server's real configuration.
        const REQUIRED_FIELDS: &[&str] = &[
            "appPath",
            "cacheRoot",
            "cacheSize",
            "serverVersion",
            "btMaxConnections",
            "btHandshakeTimeout",
            "btRequestTimeout",
            "btDownloadSpeedSoftLimit",
            "btDownloadSpeedHardLimit",
            "btMinPeersForStable",
        ];

        let mut value = serde_json::Value::deserialize(deserializer)?;
        let outer_version = value
            .as_object()
            .ok_or_else(|| D::Error::custom("settings response is not an object"))?
            .get("serverVersion")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        // A `values` key selects the nested envelope; a non-object
        // `values` is a malformed envelope, not a flat payload that
        // happens to share keys with the outer object. Consume the
        // envelope (or the whole object) instead of cloning it twice.
        let settings_value = match value
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("settings response is not an object"))?
            .remove("values")
        {
            Some(values @ serde_json::Value::Object(_)) => values,
            Some(_) => {
                return Err(D::Error::custom(
                    "settings response `values` is not an object",
                ));
            }
            None => value,
        };
        let fields = settings_value
            .as_object()
            .ok_or_else(|| D::Error::custom("settings response is not an object"))?;
        if let Some(missing) = REQUIRED_FIELDS
            .iter()
            .find(|field| !fields.contains_key(**field))
        {
            return Err(D::Error::custom(format!(
                "settings response is missing required field `{missing}`; \
                 refusing to substitute zero-valued defaults"
            )));
        }
        for field in ["appPath", "cacheRoot", "serverVersion"] {
            if !fields[field].is_string() {
                return Err(D::Error::custom(format!(
                    "settings field `{field}` is not a string"
                )));
            }
        }
        let inner_version = settings_value
            .get("serverVersion")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let settings: SettingsPayload =
            serde_json::from_value(settings_value).map_err(D::Error::custom)?;
        // Negative or non-finite sizes/speeds are never produced by a
        // real server (JSON `1e999` parses to infinity); accepting
        // them would poison every later write and the cache-size
        // display derived from this snapshot.
        let invalid_value = match settings.cache_size {
            Some(size) if !size.is_finite() || size < 0.0 => Some("cacheSize"),
            _ if !settings.bt_download_speed_soft_limit.is_finite()
                || settings.bt_download_speed_soft_limit < 0.0 =>
            {
                Some("btDownloadSpeedSoftLimit")
            }
            _ if !settings.bt_download_speed_hard_limit.is_finite()
                || settings.bt_download_speed_hard_limit < 0.0 =>
            {
                Some("btDownloadSpeedHardLimit")
            }
            _ => None,
        };
        if let Some(field) = invalid_value {
            return Err(D::Error::custom(format!(
                "settings field `{field}` has an invalid value"
            )));
        }
        let server_version = outer_version.or(inner_version).unwrap_or_default();
        Ok(Self {
            settings,
            server_version,
        })
    }
}

/// Fail on non-2xx responses for both transports. The error body is never
/// copied into the message: callers log these errors, and bodies can echo
/// request URLs or credentials. Without this, in-process dispatch (and
/// settings writes) deserialized error bodies as successful payloads.
fn ensure_success_status(status: u16, body: &[u8]) -> Result<()> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    tracing::warn!(
        status,
        body_len = body.len(),
        "server connector request returned an error status"
    );
    anyhow::bail!(
        "HTTP {status} (error body {} bytes, content redacted)",
        body.len()
    );
}

/// Whether `server_url` names the embedded server bound at `embedded`:
/// plain HTTP on a loopback host at the embedded server's port. A remote
/// selection (other host, other port, or HTTPS) returns `false`.
#[cfg_attr(not(feature = "in-process"), allow(dead_code))]
fn is_embedded_url(server_url: &str, embedded: Option<std::net::SocketAddr>) -> bool {
    let Some(embedded) = embedded else {
        return false;
    };
    let Ok(url) = reqwest::Url::parse(server_url) else {
        return false;
    };
    url.scheme() == "http"
        && matches!(
            url.host_str(),
            Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
        )
        && url.port() == Some(embedded.port())
        // Only the root endpoint is the embedded server; a path-prefixed
        // selection (e.g. /remote/) is a different deployment.
        && matches!(url.path(), "" | "/")
}

impl AppServerConnector {
    /// Creates a new connector targeting `server_url`.
    ///
    /// # Panics
    ///
    /// Panics if the HTTP client with request timeouts cannot be
    /// built; silently falling back to a timeout-less client would
    /// let a stalled remote body hang callers indefinitely.
    pub fn new(server_url: impl AsRef<str>) -> Self {
        Self {
            server_url: server_url.as_ref().trim_end_matches('/').to_string(),
            // A finite total timeout bounds the whole request including
            // response-body completion; a connect timeout alone would
            // let a stalled remote body hang the caller indefinitely.
            http_client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .connect_timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("server connector HTTP client with timeouts must build"),
        }
    }

    /// Whether this connector's endpoint is the embedded server itself.
    /// Only then may dispatch stay in-process; a selected remote server
    /// must be reached over HTTP even in in-process builds.
    #[cfg(feature = "in-process")]
    fn is_embedded_endpoint(&self) -> bool {
        let embedded = match stream_server::GLOBAL_STATE.read() {
            Ok(guard) => guard.as_ref().map(|state| state.http_addr),
            Err(error) => {
                tracing::debug!(error = %error, "server GLOBAL_STATE lock poisoned; treating endpoint as remote");
                None
            }
        };
        is_embedded_url(&self.server_url, embedded)
    }

    #[cfg(feature = "in-process")]
    async fn dispatch_in_process<IN, OUT>(
        &self,
        method: http::Method,
        path: &str,
        body: Option<IN>,
    ) -> Result<OUT>
    where
        IN: serde::Serialize + Send + 'static,
        for<'de> OUT: serde::Deserialize<'de> + Send + 'static,
    {
        use http::Request;
        use tower::ServiceExt;

        let router = in_process_router()?;

        let body_bytes = if let Some(b) = body {
            serde_json::to_vec(&b)?
        } else {
            Vec::new()
        };

        let req = Request::builder()
            .method(method)
            .uri(path)
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body_bytes))?;

        let response = router
            .oneshot(req)
            .await
            .map_err(|e| anyhow::anyhow!("Router dispatch failed: {e}"))?;

        let status = response.status().as_u16();
        let body_data = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to read response body: {e}"))?;

        ensure_success_status(status, &body_data)?;
        let result: OUT = serde_json::from_slice(&body_data)?;
        Ok(result)
    }

    async fn dispatch_http<IN, OUT>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<IN>,
    ) -> Result<OUT>
    where
        IN: serde::Serialize + Send + 'static,
        for<'de> OUT: serde::Deserialize<'de> + Send + 'static,
    {
        let url = format!("{}{}", self.server_url, path);
        let mut builder = self.http_client.request(method.clone(), &url);

        if let Some(b) = body {
            builder = builder.json(&b);
        }

        let resp = match builder.send().await {
            Ok(resp) => resp,
            Err(error) => {
                let error = error.without_url();
                tracing::warn!(
                    method = %method,
                    path = path.split('?').next().unwrap_or(path),
                    error = %error,
                    "server connector HTTP request failed"
                );
                return Err(error).context("Failed to send HTTP request");
            }
        };

        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.context("Failed to read response body")?;
        ensure_success_status(status, &bytes)?;

        let val: OUT = serde_json::from_slice(&bytes).context("Failed to parse JSON response")?;
        Ok(val)
    }
}

#[async_trait::async_trait]
impl ServerConnector for AppServerConnector {
    fn server_url(&self) -> Option<String> {
        Some(self.server_url.clone())
    }

    async fn get_settings_snapshot(&self) -> Result<SettingsSnapshot> {
        #[cfg(feature = "in-process")]
        if self.is_embedded_endpoint() {
            return self
                .dispatch_in_process(http::Method::GET, "/settings", None::<()>)
                .await;
        }
        self.dispatch_http(reqwest::Method::GET, "/settings", None::<()>)
            .await
    }

    async fn get_settings(&self) -> Result<SettingsPayload> {
        self.get_settings_snapshot()
            .await
            .map(|snapshot| snapshot.settings)
    }

    async fn apply_settings(&self, settings: SettingsPayload) -> Result<()> {
        #[cfg(feature = "in-process")]
        if self.is_embedded_endpoint() {
            let _: serde_json::Value = self
                .dispatch_in_process(http::Method::POST, "/settings", Some(settings))
                .await?;
            return Ok(());
        }
        let _: serde_json::Value = self
            .dispatch_http(reqwest::Method::POST, "/settings", Some(settings))
            .await?;
        Ok(())
    }

    async fn get_logs(&self) -> Result<LogsSnapshot> {
        #[cfg(feature = "in-process")]
        if self.is_embedded_endpoint() {
            return self
                .dispatch_in_process(http::Method::GET, "/diagnostics/logs", None::<()>)
                .await;
        }
        self.dispatch_http(reqwest::Method::GET, "/diagnostics/logs", None::<()>)
            .await
    }

    async fn get_current_log(&self) -> Result<CurrentLogTail> {
        #[cfg(feature = "in-process")]
        if self.is_embedded_endpoint() {
            return self
                .dispatch_in_process(
                    http::Method::GET,
                    "/diagnostics/logs/current?format=json&lines=500",
                    None::<()>,
                )
                .await;
        }
        self.dispatch_http(
            reqwest::Method::GET,
            "/diagnostics/logs/current?format=json&lines=500",
            None::<()>,
        )
        .await
    }

    async fn get_changelog(&self, force: bool) -> Result<ChangelogPayload> {
        let path = format!("/update/changelog?force={force}");
        #[cfg(feature = "in-process")]
        if self.is_embedded_endpoint() {
            return self
                .dispatch_in_process(http::Method::GET, &path, None::<()>)
                .await;
        }
        self.dispatch_http(reqwest::Method::GET, &path, None::<()>)
            .await
    }

    async fn export_diagnostics(&self) -> Result<Vec<u8>> {
        #[cfg(feature = "in-process")]
        if self.is_embedded_endpoint() {
            use http::Request;
            use tower::ServiceExt;

            let router = in_process_router()?;

            let req = Request::builder()
                .method(http::Method::GET)
                .uri("/diagnostics/export")
                .body(axum::body::Body::empty())?;

            let response = router
                .oneshot(req)
                .await
                .map_err(|e| anyhow::anyhow!("Router dispatch failed: {e}"))?;

            let status = response.status().as_u16();
            let body_data = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .map_err(|e| anyhow::anyhow!("Failed to read response body: {e}"))?;

            ensure_success_status(status, &body_data)?;
            return Ok(body_data.to_vec());
        }
        let url = format!("{}/diagnostics/export", self.server_url);
        let resp = self.http_client.get(&url).send().await?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await?;
        ensure_success_status(status, &bytes)?;
        Ok(bytes.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_payload_debug_never_renders_the_proxy_password() {
        let mut payload: SettingsPayload =
            serde_json::from_str("{}").expect("empty settings payload");
        payload.bt_proxy_password = "sekrit-password".to_owned();
        let rendered = format!("{payload:?}");
        assert!(rendered.contains("SettingsPayload"), "{rendered}");
        assert!(
            !rendered.contains("sekrit-password"),
            "password leaked: {rendered}"
        );
    }

    #[test]
    fn embedded_url_matches_only_the_bound_loopback_port() {
        let embedded = Some(std::net::SocketAddr::from(([127, 0, 0, 1], 11470)));
        assert!(is_embedded_url("http://127.0.0.1:11470", embedded));
        assert!(is_embedded_url("http://localhost:11470/", embedded));
        assert!(is_embedded_url("http://[::1]:11470", embedded));
        assert!(!is_embedded_url("https://127.0.0.1:11470", embedded));
        assert!(!is_embedded_url("http://127.0.0.1:11470/remote/", embedded));
        assert!(!is_embedded_url("http://127.0.0.1:11471", embedded));
        assert!(!is_embedded_url("http://server.example:11470", embedded));
        assert!(!is_embedded_url("http://127.0.0.1:11470", None));
        assert!(!is_embedded_url("not a url", embedded));
    }

    #[test]
    fn success_statuses_pass_and_error_statuses_redact_the_body() {
        assert!(ensure_success_status(200, b"{}").is_ok());
        assert!(ensure_success_status(204, b"").is_ok());
        assert!(ensure_success_status(299, b"").is_ok());

        let error = ensure_success_status(404, b"{\"error\":\"no such settings\"}")
            .expect_err("404 must be an error");
        let message = format!("{error}");
        assert!(message.contains("404"), "status in message: {message}");
        assert!(
            !message.contains("no such settings"),
            "error body must not leak into the message: {message}"
        );

        let huge_body = vec![b'x'; 4096];
        let error = ensure_success_status(500, &huge_body).expect_err("500 must be an error");
        assert!(
            format!("{error}").len() < 600,
            "error message must stay bounded"
        );
        assert!(
            ensure_success_status(302, b"").is_err(),
            "redirects are not success"
        );
    }

    fn serve_once(status_line: &str, body: &str) -> u16 {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("local addr").port();
        let response = format!(
            "HTTP/1.1 {status_line}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let mut buffer = [0_u8; 8192];
                let _ = stream.read(&mut buffer);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        port
    }

    #[tokio::test]
    async fn apply_settings_surfaces_http_500_instead_of_reporting_success() {
        let port = serve_once("500 Internal Server Error", "{\"error\":\"disk on fire\"}");
        let connector = AppServerConnector::new(format!("http://127.0.0.1:{port}"));
        let settings: SettingsPayload = serde_json::from_str("{}").expect("empty settings payload");
        let error = connector
            .apply_settings(settings)
            .await
            .expect_err("500 on POST /settings must not report success");
        let message = format!("{error:#}");
        assert!(message.contains("500"), "status in message: {message}");
        assert!(
            !message.contains("disk on fire"),
            "server error body must be redacted from the message: {message}"
        );
    }

    #[tokio::test]
    async fn apply_settings_succeeds_on_http_200() {
        let port = serve_once("200 OK", "{\"success\":true}");
        let connector = AppServerConnector::new(format!("http://127.0.0.1:{port}"));
        let settings: SettingsPayload = serde_json::from_str("{}").expect("empty settings payload");
        connector
            .apply_settings(settings)
            .await
            .expect("200 on POST /settings applies");
    }

    // Every field stremio-core's streaming-server `Settings` requires
    // (no serde default upstream). A real upstream `GET /settings`
    // payload always carries all of them.
    const CORE_REQUIRED_SETTINGS_JSON: &str = r#"{
        "appPath": "/opt/stremio-server",
        "serverVersion": "1.0.0",
        "cacheRoot": "/data/cache",
        "cacheSize": 1073741824,
        "btMaxConnections": 42,
        "btHandshakeTimeout": 20000,
        "btRequestTimeout": 4000,
        "btDownloadSpeedSoftLimit": 2621440.0,
        "btDownloadSpeedHardLimit": 3670016.0,
        "btMinPeersForStable": 5
    }"#;

    fn core_required_settings_with(replacements: &[(&str, serde_json::Value)]) -> String {
        let mut object: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(CORE_REQUIRED_SETTINGS_JSON).expect("fixture parses");
        for (key, value) in replacements {
            object.insert((*key).to_owned(), value.clone());
        }
        serde_json::Value::Object(object).to_string()
    }

    #[test]
    fn settings_snapshot_parses_flat_upstream_shape() {
        let snapshot: SettingsSnapshot =
            serde_json::from_str(CORE_REQUIRED_SETTINGS_JSON).expect("flat settings parse");
        assert_eq!(snapshot.server_version, "1.0.0");
        assert_eq!(snapshot.settings.cache_root, "/data/cache");
        assert_eq!(snapshot.settings.cache_size, Some(1_073_741_824.0));
        assert_eq!(snapshot.settings.bt_max_connections, 42);
    }

    #[test]
    fn settings_snapshot_parses_nested_server_shape() {
        // The exact envelope this server's GET /settings produces.
        let nested = format!(
            r#"{{"baseUrl":"http://127.0.0.1:11470","options":[],"values":{CORE_REQUIRED_SETTINGS_JSON}}}"#
        );
        let snapshot: SettingsSnapshot =
            serde_json::from_str(&nested).expect("nested settings parse");
        assert_eq!(snapshot.server_version, "1.0.0");
        assert_eq!(snapshot.settings.cache_root, "/data/cache");
        assert_eq!(snapshot.settings.cache_size, Some(1_073_741_824.0));
        assert_eq!(snapshot.settings.bt_max_connections, 42);
    }

    #[test]
    fn settings_snapshot_rejects_each_missing_core_required_field() {
        // A partial payload must not zero-fill the missing fields: the
        // next read-modify-write would persist those zeroes over the
        // server's real configuration.
        for missing in [
            "appPath",
            "cacheRoot",
            "cacheSize",
            "serverVersion",
            "btMaxConnections",
            "btHandshakeTimeout",
            "btRequestTimeout",
            "btDownloadSpeedSoftLimit",
            "btDownloadSpeedHardLimit",
            "btMinPeersForStable",
        ] {
            let mut object: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(CORE_REQUIRED_SETTINGS_JSON).expect("fixture parses");
            object.remove(missing);
            let payload = serde_json::Value::Object(object).to_string();
            let nested = format!(r#"{{"baseUrl":"http://127.0.0.1:11470","values":{payload}}}"#);
            for candidate in [&payload, &nested] {
                let result: Result<SettingsSnapshot, _> = serde_json::from_str(candidate);
                assert!(
                    result.is_err(),
                    "payload missing `{missing}` must be rejected: {candidate}"
                );
            }
        }
    }

    #[test]
    fn settings_snapshot_rejects_malformed_values_and_invalid_numbers() {
        // A non-object `values` is a malformed envelope, not a flat
        // payload sharing keys with the outer object.
        let malformed_envelope = format!(
            r#"{{"values":"junk",{}}}"#,
            CORE_REQUIRED_SETTINGS_JSON.trim_start_matches('{')
        );
        let result: Result<SettingsSnapshot, _> = serde_json::from_str(&malformed_envelope);
        assert!(result.is_err(), "non-object values must be rejected");

        // Wrong-typed and negative/non-finite numeric fields must not
        // reach `apply_settings` read-modify-write cycles.
        for (field, value) in [
            ("btMaxConnections", serde_json::json!("lots")),
            ("cacheRoot", serde_json::json!(42)),
            ("serverVersion", serde_json::json!(42)),
            ("cacheSize", serde_json::json!(-1024.0)),
            ("btDownloadSpeedSoftLimit", serde_json::json!(-1.0)),
            ("btDownloadSpeedHardLimit", serde_json::json!(-1.0)),
        ] {
            let payload = core_required_settings_with(&[(field, value)]);
            let result: Result<SettingsSnapshot, _> = serde_json::from_str(&payload);
            assert!(
                result.is_err(),
                "invalid `{field}` must be rejected: {payload}"
            );
        }

        // `1e999` is valid JSON syntax but overflows f64 to infinity.
        let overflowing = CORE_REQUIRED_SETTINGS_JSON.replace("1073741824", "1e999");
        let result: Result<SettingsSnapshot, _> = serde_json::from_str(&overflowing);
        assert!(
            result.is_err(),
            "non-finite cacheSize must be rejected: {overflowing}"
        );
    }

    #[test]
    fn settings_payload_round_trips_the_full_upstream_wire_shape() {
        // Every field carries a distinctive value: a renamed serde key
        // or a skipped field changes the serialized JSON and fails
        // here, instead of silently resetting that setting upstream
        // on the next apply_settings.
        let wire = r#"{
            "cacheRoot": "/data/cache",
            "cacheSize": 5368709120.0,
            "proxyStreamsEnabled": true,
            "btMaxConnections": 123,
            "btHandshakeTimeout": 21000,
            "btRequestTimeout": 4100,
            "btDownloadSpeedSoftLimit": 111.5,
            "btDownloadSpeedHardLimit": 222.5,
            "btMinPeersForStable": 9,
            "btEnableDht": false,
            "btEnablePex": true,
            "btEnableLsd": false,
            "btEncryptionMode": "require",
            "btAnonymousMode": true,
            "btAllowMultipleConnectionsPerIp": true,
            "btListenInterfaces": "192.168.1.10",
            "btOutgoingInterfaces": "10.0.0.2",
            "btOutgoingPort": 6881,
            "btNumOutgoingPorts": 7,
            "btProxyType": "socks5Password",
            "btProxyHost": "proxy.example",
            "btProxyPort": 1080,
            "btProxyUsername": "alice",
            "btProxyPassword": "s3cret",
            "btProxyHostnames": false,
            "btProxyPeerConnections": true,
            "btProxyTrackerConnections": false,
            "btProxySendHostInConnect": true,
            "btValidateHttpsTrackers": false,
            "btSsrfMitigation": true,
            "autoUpdateEnabled": true,
            "updateChannel": "prerelease",
            "updateCheckIntervalHours": 24,
            "seedingEnabled": false
        }"#;
        let settings: SettingsPayload =
            serde_json::from_str(wire).expect("full upstream payload parses");
        assert_eq!(settings.cache_root, "/data/cache");
        assert_eq!(settings.cache_size, Some(5_368_709_120.0));
        assert!(settings.proxy_streams_enabled);
        assert_eq!(settings.bt_max_connections, 123);
        assert_eq!(settings.bt_proxy_type, "socks5Password");
        assert_eq!(settings.bt_proxy_password, "s3cret");
        assert_eq!(settings.bt_listen_interfaces, "192.168.1.10");
        assert_eq!(settings.update_channel, "prerelease");
        assert!(!settings.seeding_enabled);

        let serialized = serde_json::to_value(&settings).expect("payload serializes");
        assert_eq!(
            serialized,
            serde_json::from_str::<serde_json::Value>(wire).expect("wire literal parses"),
            "round-trip must reproduce the upstream keys and values exactly"
        );

        // The read-modify-write pattern every settings mutator uses:
        // flipping one field must change exactly that key on the wire,
        // never zero or drop the untouched fields.
        let mut mutated = settings;
        mutated.seeding_enabled = true;
        let mutated_wire = serde_json::to_value(&mutated).expect("mutated payload serializes");
        let changed_keys: Vec<&String> = serialized
            .as_object()
            .expect("serialized payload is an object")
            .keys()
            .filter(|key| serialized[*key] != mutated_wire[*key])
            .collect();
        assert_eq!(changed_keys, vec!["seedingEnabled"]);
        assert_eq!(mutated_wire["seedingEnabled"], true);
    }

    #[test]
    fn settings_snapshot_rejects_payloads_without_recognized_fields() {
        for payload in [
            "{}",
            r#"{"error":"boom"}"#,
            r#"{"baseUrl":"http://127.0.0.1:11470","options":[],"values":{}}"#,
            r#"{"success":false}"#,
            // A single sentinel field is not a settings payload.
            r#"{"btProxyPort":1080}"#,
            r#"{"cacheRoot":"/data/cache"}"#,
        ] {
            let result: Result<SettingsSnapshot, _> = serde_json::from_str(payload);
            assert!(
                result.is_err(),
                "payload without settings fields must not deserialize to zeroes: {payload}"
            );
        }
    }

    #[test]
    fn logs_snapshot_requires_a_log_directory() {
        // An error body or empty object is not a logs snapshot: it
        // must fail instead of presenting an empty directory as
        // "no logs available".
        for payload in ["{}", r#"{"error":"boom"}"#, r#"{"currentHumanLog":"x"}"#] {
            let result: Result<LogsSnapshot, _> = serde_json::from_str(payload);
            assert!(
                result.is_err(),
                "payload without a log directory must be rejected: {payload}"
            );
        }

        // Both wire spellings this server has emitted parse.
        let snake: LogsSnapshot =
            serde_json::from_str(r#"{"log_dir":"/var/log/stremio","currentHumanLog":null}"#)
                .expect("snake_case log_dir parses");
        assert_eq!(snake.log_dir, "/var/log/stremio");
        let camel: LogsSnapshot =
            serde_json::from_str(r#"{"logDir":"/var/log/stremio"}"#).expect("camelCase parses");
        assert_eq!(camel.log_dir, "/var/log/stremio");
        assert_eq!(camel.current_human_log, None);
    }

    #[test]
    fn settings_snapshot_accepts_zero_limits_and_connector_reports_endpoint() {
        let zero_limits = core_required_settings_with(&[
            ("cacheSize", serde_json::json!(0.0)),
            ("btDownloadSpeedSoftLimit", serde_json::json!(0.0)),
            ("btDownloadSpeedHardLimit", serde_json::json!(0.0)),
        ]);
        let snapshot: SettingsSnapshot =
            serde_json::from_str(&zero_limits).expect("0.0 limits are valid (unlimited)");
        assert_eq!(snapshot.settings.cache_size, Some(0.0));
        assert_eq!(snapshot.settings.bt_download_speed_soft_limit, 0.0);
        assert_eq!(snapshot.settings.bt_download_speed_hard_limit, 0.0);

        let connector = AppServerConnector::new("http://127.0.0.1:11470");
        assert_eq!(
            connector.server_url().as_deref(),
            Some("http://127.0.0.1:11470")
        );
        #[cfg(feature = "in-process")]
        assert!(!connector.is_embedded_endpoint());
    }
}
