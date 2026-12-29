use crate::error::{AppError, AppResult};
use crate::routes::compat;
use crate::state::AppState;
use crate::updater::version::UpdateChannel;
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::{HeaderMap, header},
    response::IntoResponse,
};
use enginefs::backend::{
    TorrentEncryptionMode, TorrentHandle, TorrentPrivacyConfig, TorrentProxyType,
};
use serde_json::Value;
use std::collections::HashMap;

async fn combined_engine_stats(
    state: &AppState,
) -> HashMap<String, enginefs::backend::EngineStats> {
    let mut engines = state.engine.get_all_statistics().await;
    if std::sync::Arc::ptr_eq(&state.engine, &state.download_engine) {
        return engines;
    }
    let download_engines = state.download_engine.get_all_statistics().await;

    // Direct playback/download requests use download_engine when disk-backed
    // mode is available. Prefer those stats for duplicate info hashes so UI
    // speed/peer counters reflect the active transfer.
    for (hash, stats) in download_engines {
        engines.insert(hash, stats);
    }

    engines
}

#[derive(serde::Deserialize)]
pub(crate) struct StatsParams {
    pub sys: Option<String>, // "1"
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct SysStats {
    pub loadavg: [f64; 3],
    pub cpus: Vec<CpuStats>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct CpuStats {
    pub model: String,
    pub speed: u64,
}

pub(crate) async fn get_stats(
    State(state): State<AppState>,
    Query(params): Query<StatsParams>,
) -> impl IntoResponse {
    let engines = combined_engine_stats(&state).await;

    // Convert engines HashMap to Value
    let mut root: serde_json::Map<String, Value> = serde_json::Map::new();

    for (hash, stats) in engines {
        root.insert(hash, serde_json::to_value(stats).unwrap_or(Value::Null));
    }

    // sysinfo scans every process/CPU and can take tens of
    // milliseconds; keep it off the async worker threads.
    if params.sys.as_deref() == Some("1")
        && let Ok(Some(val)) = tokio::task::spawn_blocking(collect_sys_stats).await
    {
        root.insert("sys".to_string(), val);
    }

    Json(Value::Object(root))
}

fn collect_sys_stats() -> Option<Value> {
    let system = sysinfo::System::new_all().ok()?;
    let loadavg = sysinfo::System::load_average().unwrap_or_default();
    let sys = SysStats {
        loadavg: [loadavg.one, loadavg.five, loadavg.fifteen],
        cpus: system
            .cpus()
            .iter()
            .map(|cpu| CpuStats {
                model: cpu.brand().to_string(),
                speed: cpu.frequency(),
            })
            .collect(),
    };
    serde_json::to_value(sys).ok()
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct SuccessResponse {
    pub success: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct AvailableInterfacesResponse {
    #[serde(rename = "availableInterfaces")]
    pub available_interfaces: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct DeviceInfoResponse {
    #[serde(rename = "availableHardwareAccelerations")]
    pub available_hardware_accelerations: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct HwaccelProfilesResponse {
    pub success: bool,
    pub profiles: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CertificateSuccessResponse {
    #[serde(rename = "ipAddress")]
    pub ip_address: String,
    pub domain: String,
    pub port: u16,
}

pub(crate) async fn heartbeat() -> Json<SuccessResponse> {
    Json(SuccessResponse { success: true })
}

pub(crate) async fn network_info() -> Json<AvailableInterfacesResponse> {
    let mut interfaces = Vec::new();
    if let Ok(if_addrs) = if_addrs::get_if_addrs() {
        for iface in if_addrs {
            if !iface.is_loopback()
                && let if_addrs::IfAddr::V4(addr) = iface.addr
            {
                interfaces.push(addr.ip.to_string());
            }
        }
    }
    Json(AvailableInterfacesResponse {
        available_interfaces: interfaces,
    })
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "JSON settings schema mirrors upstream Stremio server.js settings"
)]
pub struct ServerSettings {
    #[serde(rename = "appPath")]
    pub app_path: String,
    #[serde(rename = "serverVersion")]
    pub server_version: String,
    #[serde(rename = "cacheRoot")]
    pub cache_root: String,
    #[serde(rename = "cacheSize")]
    pub cache_size: Option<f64>,
    #[serde(rename = "proxyStreamsEnabled")]
    pub proxy_streams_enabled: bool,
    #[serde(rename = "btMaxConnections")]
    pub bt_max_connections: u64,
    #[serde(rename = "btHandshakeTimeout")]
    pub bt_handshake_timeout: u64,
    #[serde(rename = "btRequestTimeout")]
    pub bt_request_timeout: u64,
    #[serde(rename = "btDownloadSpeedSoftLimit")]
    pub bt_download_speed_soft_limit: f64,
    #[serde(rename = "btDownloadSpeedHardLimit")]
    pub bt_download_speed_hard_limit: f64,
    #[serde(rename = "btMinPeersForStable")]
    pub bt_min_peers_for_stable: u64,
    #[serde(rename = "btEnableDht", default = "default_bt_enable_dht")]
    pub bt_enable_dht: bool,
    #[serde(rename = "btEnablePex", default = "default_bt_enable_pex")]
    pub bt_enable_pex: bool,
    #[serde(rename = "btEnableLsd", default = "default_bt_enable_lsd")]
    pub bt_enable_lsd: bool,
    #[serde(rename = "btEncryptionMode", default)]
    pub bt_encryption_mode: TorrentEncryptionMode,
    #[serde(rename = "btAnonymousMode", default = "default_bt_anonymous_mode")]
    pub bt_anonymous_mode: bool,
    #[serde(
        rename = "btAllowMultipleConnectionsPerIp",
        default = "default_bt_allow_multiple_connections_per_ip"
    )]
    pub bt_allow_multiple_connections_per_ip: bool,
    #[serde(
        rename = "btListenInterfaces",
        default = "default_bt_listen_interfaces"
    )]
    pub bt_listen_interfaces: String,
    #[serde(rename = "btOutgoingInterfaces", default)]
    pub bt_outgoing_interfaces: String,
    #[serde(rename = "btOutgoingPort", default)]
    pub bt_outgoing_port: u16,
    #[serde(rename = "btNumOutgoingPorts", default)]
    pub bt_num_outgoing_ports: u16,
    #[serde(rename = "btProxyType", default)]
    pub bt_proxy_type: TorrentProxyType,
    #[serde(rename = "btProxyHost", default)]
    pub bt_proxy_host: String,
    #[serde(rename = "btProxyPort", default)]
    pub bt_proxy_port: u16,
    #[serde(rename = "btProxyUsername", default)]
    pub bt_proxy_username: String,
    #[serde(rename = "btProxyPassword", default)]
    pub bt_proxy_password: String,
    #[serde(rename = "btProxyHostnames", default = "default_bt_proxy_hostnames")]
    pub bt_proxy_hostnames: bool,
    #[serde(
        rename = "btProxyPeerConnections",
        default = "default_bt_proxy_peer_connections"
    )]
    pub bt_proxy_peer_connections: bool,
    #[serde(
        rename = "btProxyTrackerConnections",
        default = "default_bt_proxy_tracker_connections"
    )]
    pub bt_proxy_tracker_connections: bool,
    #[serde(
        rename = "btProxySendHostInConnect",
        default = "default_bt_proxy_send_host_in_connect"
    )]
    pub bt_proxy_send_host_in_connect: bool,
    #[serde(
        rename = "btValidateHttpsTrackers",
        default = "default_bt_validate_https_trackers"
    )]
    pub bt_validate_https_trackers: bool,
    #[serde(rename = "btSsrfMitigation", default = "default_bt_ssrf_mitigation")]
    pub bt_ssrf_mitigation: bool,
    #[serde(rename = "remoteHttps")]
    pub remote_https: Option<String>,
    #[serde(rename = "transcodeProfile")]
    pub transcode_profile: Option<String>,
    #[serde(rename = "autoUpdateEnabled", default = "default_auto_update_enabled")]
    pub auto_update_enabled: bool,
    #[serde(rename = "updateChannel", default)]
    pub update_channel: UpdateChannel,
    #[serde(
        rename = "updateCheckIntervalHours",
        default = "default_update_check_interval_hours"
    )]
    pub update_check_interval_hours: u64,

    /// Cached list of fastest trackers (ranked by RTT)
    #[serde(rename = "cachedTrackers", default)]
    pub cached_trackers: Vec<String>,

    /// Unix timestamp (seconds) when trackers were last updated
    #[serde(rename = "trackersLastUpdated", default)]
    pub trackers_last_updated: i64,

    /// URL to fetch public tracker list (configurable)
    #[serde(rename = "trackersSourceUrl", default = "default_trackers_url")]
    pub trackers_source_url: String,

    /// When true (default), torrents continue seeding after download
    /// completes, improving swarm health and download speeds from reciprocal
    /// peers.  When false, torrents are paused once their download finishes.
    #[serde(rename = "seedingEnabled", default = "default_seeding_enabled")]
    pub seeding_enabled: bool,
}

pub(crate) fn default_trackers_url() -> String {
    "https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt".to_string()
}

pub(crate) fn default_seeding_enabled() -> bool {
    false
}

pub(crate) fn default_auto_update_enabled() -> bool {
    true
}

pub(crate) fn default_update_check_interval_hours() -> u64 {
    6
}

pub(crate) fn default_bt_enable_dht() -> bool {
    true
}

pub(crate) fn default_bt_enable_pex() -> bool {
    true
}

pub(crate) fn default_bt_enable_lsd() -> bool {
    true
}

pub(crate) fn default_bt_anonymous_mode() -> bool {
    false
}

pub(crate) fn default_bt_allow_multiple_connections_per_ip() -> bool {
    false
}

pub(crate) fn default_bt_listen_interfaces() -> String {
    enginefs::backend::TorrentPrivacyConfig::default().bt_listen_interfaces
}

pub(crate) fn default_bt_proxy_hostnames() -> bool {
    true
}

pub(crate) fn default_bt_proxy_peer_connections() -> bool {
    false
}

pub(crate) fn default_bt_proxy_tracker_connections() -> bool {
    true
}

pub(crate) fn default_bt_proxy_send_host_in_connect() -> bool {
    false
}

pub(crate) fn default_bt_validate_https_trackers() -> bool {
    true
}

pub(crate) fn default_bt_ssrf_mitigation() -> bool {
    true
}

fn parse_torrent_encryption_mode(value: &Value) -> Option<TorrentEncryptionMode> {
    if let Some(code) = value.as_u64() {
        return match code {
            0 => Some(TorrentEncryptionMode::Allow),
            1 => Some(TorrentEncryptionMode::Require),
            2 => Some(TorrentEncryptionMode::Disable),
            _ => None,
        };
    }

    let raw = value.as_str()?.trim();
    if raw.eq_ignore_ascii_case("allow")
        || raw.eq_ignore_ascii_case("allowEncryption")
        || raw.eq_ignore_ascii_case("enabled")
    {
        Some(TorrentEncryptionMode::Allow)
    } else if raw.eq_ignore_ascii_case("require")
        || raw.eq_ignore_ascii_case("requireEncryption")
        || raw.eq_ignore_ascii_case("forced")
    {
        Some(TorrentEncryptionMode::Require)
    } else if raw.eq_ignore_ascii_case("disable")
        || raw.eq_ignore_ascii_case("disableEncryption")
        || raw.eq_ignore_ascii_case("disabled")
    {
        Some(TorrentEncryptionMode::Disable)
    } else {
        None
    }
}

fn parse_torrent_proxy_type(value: &Value) -> Option<TorrentProxyType> {
    if let Some(code) = value.as_u64() {
        return match code {
            0 => Some(TorrentProxyType::None),
            1 => Some(TorrentProxyType::Socks4),
            2 => Some(TorrentProxyType::Socks5),
            3 => Some(TorrentProxyType::Socks5Password),
            4 => Some(TorrentProxyType::Http),
            5 => Some(TorrentProxyType::HttpPassword),
            _ => None,
        };
    }

    let raw = value.as_str()?.trim();
    if raw.eq_ignore_ascii_case("none") || raw.eq_ignore_ascii_case("disabled") {
        Some(TorrentProxyType::None)
    } else if raw.eq_ignore_ascii_case("socks4") {
        Some(TorrentProxyType::Socks4)
    } else if raw.eq_ignore_ascii_case("socks5") {
        Some(TorrentProxyType::Socks5)
    } else if raw.eq_ignore_ascii_case("socks5Password")
        || raw.eq_ignore_ascii_case("socks5_password")
        || raw.eq_ignore_ascii_case("socks5_pw")
    {
        Some(TorrentProxyType::Socks5Password)
    } else if raw.eq_ignore_ascii_case("http") {
        Some(TorrentProxyType::Http)
    } else if raw.eq_ignore_ascii_case("httpPassword")
        || raw.eq_ignore_ascii_case("http_password")
        || raw.eq_ignore_ascii_case("http_pw")
    {
        Some(TorrentProxyType::HttpPassword)
    } else {
        None
    }
}

impl Default for ServerSettings {
    fn default() -> Self {
        let cache_root = std::env::var("STREMIO_CACHE_ROOT")
            .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.cache/stremio-server")))
            .unwrap_or_else(|_| {
                std::env::temp_dir()
                    .join("stremio-cache")
                    .to_string_lossy()
                    .to_string()
            });

        let torrent = enginefs::backend::TorrentSpeedProfile::default();
        Self {
            app_path: std::env::current_exe().map_or_else(
                |_| "/usr/bin/stremio-server".to_string(),
                |p| p.to_string_lossy().to_string(),
            ),
            server_version: env!("CARGO_PKG_VERSION").to_string(),
            cache_root,
            cache_size: Some(10.0 * 1024.0 * 1024.0 * 1024.0), // 10GB
            proxy_streams_enabled: false,
            bt_max_connections: torrent.bt_max_connections,
            bt_handshake_timeout: torrent.bt_handshake_timeout,
            bt_request_timeout: torrent.bt_request_timeout,
            bt_download_speed_soft_limit: torrent.bt_download_speed_soft_limit,
            bt_download_speed_hard_limit: torrent.bt_download_speed_hard_limit,
            bt_min_peers_for_stable: torrent.bt_min_peers_for_stable,
            bt_enable_dht: default_bt_enable_dht(),
            bt_enable_pex: default_bt_enable_pex(),
            bt_enable_lsd: default_bt_enable_lsd(),
            bt_encryption_mode: TorrentEncryptionMode::default(),
            bt_anonymous_mode: default_bt_anonymous_mode(),
            bt_allow_multiple_connections_per_ip: default_bt_allow_multiple_connections_per_ip(),
            bt_listen_interfaces: default_bt_listen_interfaces(),
            bt_outgoing_interfaces: String::new(),
            bt_outgoing_port: 0,
            bt_num_outgoing_ports: 0,
            bt_proxy_type: TorrentProxyType::default(),
            bt_proxy_host: String::new(),
            bt_proxy_port: 0,
            bt_proxy_username: String::new(),
            bt_proxy_password: String::new(),
            bt_proxy_hostnames: default_bt_proxy_hostnames(),
            bt_proxy_peer_connections: default_bt_proxy_peer_connections(),
            bt_proxy_tracker_connections: default_bt_proxy_tracker_connections(),
            bt_proxy_send_host_in_connect: default_bt_proxy_send_host_in_connect(),
            bt_validate_https_trackers: default_bt_validate_https_trackers(),
            bt_ssrf_mitigation: default_bt_ssrf_mitigation(),
            remote_https: None,
            transcode_profile: None,
            auto_update_enabled: default_auto_update_enabled(),
            update_channel: UpdateChannel::default(),
            update_check_interval_hours: default_update_check_interval_hours(),
            cached_trackers: Vec::new(),
            trackers_last_updated: 0,
            trackers_source_url: default_trackers_url(),
            seeding_enabled: default_seeding_enabled(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct ServerSettingsResponse {
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    pub options: Vec<()>,
    pub values: ServerSettings,
}

/// Returns server settings in the `SettingsResponse` format expected by stremio-core
/// Response format: { "baseUrl": "http://...", "values": { ...settings } }
pub(crate) async fn get_settings(State(state): State<AppState>) -> Json<ServerSettingsResponse> {
    let settings = state.settings.read().await;
    Json(ServerSettingsResponse {
        base_url: state.base_url.clone(),
        options: Vec::new(),
        values: settings.clone(),
    })
}

/// `cacheSize` patch presence: serde's `Option` handling collapses a
/// missing field and an explicit JSON null into the same `None`, so this
/// wrapper keeps them apart — omitted leaves the limit unchanged, while
/// an explicit null (or a number, including zero) replaces it.
#[derive(Debug, Clone, Default)]
pub(crate) enum CacheSizePatch {
    #[default]
    Omitted,
    Explicit(Option<f64>),
}

impl<'de> serde::Deserialize<'de> for CacheSizePatch {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct CacheSizeVisitor;

        impl<'a> serde::de::Visitor<'a> for CacheSizeVisitor {
            type Value = CacheSizePatch;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a number of bytes or null")
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(CacheSizePatch::Explicit(None))
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(CacheSizePatch::Explicit(None))
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'a>,
            {
                use serde::Deserialize as _;
                Option::<f64>::deserialize(deserializer).map(CacheSizePatch::Explicit)
            }
        }

        deserializer.deserialize_option(CacheSizeVisitor)
    }
}

#[derive(serde::Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub(crate) struct ServerSettingsPatch {
    #[serde(rename = "cacheRoot")]
    pub cache_root: Option<String>,
    #[serde(rename = "cacheSize")]
    pub cache_size: CacheSizePatch,
    #[serde(rename = "proxyStreamsEnabled")]
    pub proxy_streams_enabled: Option<bool>,
    #[serde(rename = "transcodeProfile")]
    pub transcode_profile: Option<serde_json::Value>,
    #[serde(rename = "btMaxConnections")]
    pub bt_max_connections: Option<u64>,
    #[serde(rename = "btHandshakeTimeout")]
    pub bt_handshake_timeout: Option<u64>,
    #[serde(rename = "btRequestTimeout")]
    pub bt_request_timeout: Option<u64>,
    #[serde(rename = "btDownloadSpeedSoftLimit")]
    pub bt_download_speed_soft_limit: Option<f64>,
    #[serde(rename = "btDownloadSpeedHardLimit")]
    pub bt_download_speed_hard_limit: Option<f64>,
    #[serde(rename = "btMinPeersForStable")]
    pub bt_min_peers_for_stable: Option<u64>,
    #[serde(rename = "btEnableDht")]
    pub bt_enable_dht: Option<bool>,
    #[serde(rename = "btEnablePex")]
    pub bt_enable_pex: Option<bool>,
    #[serde(rename = "btEnableLsd")]
    pub bt_enable_lsd: Option<bool>,
    #[serde(rename = "btEncryptionMode")]
    pub bt_encryption_mode: Option<serde_json::Value>,
    #[serde(rename = "btAnonymousMode")]
    pub bt_anonymous_mode: Option<bool>,
    #[serde(rename = "btAllowMultipleConnectionsPerIp")]
    pub bt_allow_multiple_connections_per_ip: Option<bool>,
    #[serde(rename = "btListenInterfaces")]
    pub bt_listen_interfaces: Option<String>,
    #[serde(rename = "btOutgoingInterfaces")]
    pub bt_outgoing_interfaces: Option<String>,
    #[serde(rename = "btOutgoingPort")]
    pub bt_outgoing_port: Option<u16>,
    #[serde(rename = "btNumOutgoingPorts")]
    pub bt_num_outgoing_ports: Option<u16>,
    #[serde(rename = "btProxyType")]
    pub bt_proxy_type: Option<serde_json::Value>,
    #[serde(rename = "btProxyHost")]
    pub bt_proxy_host: Option<String>,
    #[serde(rename = "btProxyPort")]
    pub bt_proxy_port: Option<u16>,
    #[serde(rename = "btProxyUsername")]
    pub bt_proxy_username: Option<String>,
    #[serde(rename = "btProxyPassword")]
    pub bt_proxy_password: Option<String>,
    #[serde(rename = "btProxyHostnames")]
    pub bt_proxy_hostnames: Option<bool>,
    #[serde(rename = "btProxyPeerConnections")]
    pub bt_proxy_peer_connections: Option<bool>,
    #[serde(rename = "btProxyTrackerConnections")]
    pub bt_proxy_tracker_connections: Option<bool>,
    #[serde(rename = "btProxySendHostInConnect")]
    pub bt_proxy_send_host_in_connect: Option<bool>,
    #[serde(rename = "btValidateHttpsTrackers")]
    pub bt_validate_https_trackers: Option<bool>,
    #[serde(rename = "btSsrfMitigation")]
    pub bt_ssrf_mitigation: Option<bool>,
    #[serde(rename = "remoteHttps")]
    pub remote_https: Option<serde_json::Value>,
    #[serde(rename = "autoUpdateEnabled")]
    pub auto_update_enabled: Option<bool>,
    #[serde(rename = "updateChannel")]
    pub update_channel: Option<serde_json::Value>,
    #[serde(rename = "updateCheckIntervalHours")]
    pub update_check_interval_hours: Option<u64>,
    #[serde(rename = "seedingEnabled")]
    pub seeding_enabled: Option<bool>,
}

impl ServerSettingsPatch {
    pub(crate) fn apply(mut self, settings: &mut ServerSettings) {
        self.apply_general_fields(settings);
        self.apply_bt_fields(settings);
        self.apply_proxy_and_update_fields(settings);
    }

    fn apply_general_fields(&mut self, settings: &mut ServerSettings) {
        if let Some(v) = self.transcode_profile.take() {
            if v.is_null() {
                settings.transcode_profile = None;
            } else if let Some(s) = v.as_str() {
                settings.transcode_profile = Some(s.to_string());
            }
        }
        if let CacheSizePatch::Explicit(v) = &self.cache_size {
            settings.cache_size = *v;
        }
        if let Some(s) = self.cache_root.take() {
            settings.cache_root = s;
        }
        if let Some(b) = self.proxy_streams_enabled {
            settings.proxy_streams_enabled = b;
        }
        if let Some(v) = self.remote_https.take() {
            if v.is_null() {
                settings.remote_https = None;
            } else if let Some(s) = v.as_str() {
                settings.remote_https = Some(s.to_string());
            }
        }
        if let Some(v) = self.seeding_enabled {
            settings.seeding_enabled = v;
        }
    }

    fn apply_bt_fields(&mut self, settings: &mut ServerSettings) {
        if let Some(n) = self.bt_max_connections {
            settings.bt_max_connections =
                if n == 0 || n >= enginefs::backend::LEGACY_UNLIMITED_BT_MAX_CONNECTIONS {
                    enginefs::backend::DEFAULT_BT_MAX_CONNECTIONS
                } else {
                    n
                };
        }
        if let Some(n) = self.bt_handshake_timeout {
            settings.bt_handshake_timeout = n;
        }
        if let Some(n) = self.bt_request_timeout {
            settings.bt_request_timeout = n;
        }
        if let Some(n) = self.bt_download_speed_soft_limit {
            settings.bt_download_speed_soft_limit = n;
        }
        if let Some(n) = self.bt_download_speed_hard_limit {
            settings.bt_download_speed_hard_limit = n;
        }
        if let Some(n) = self.bt_min_peers_for_stable {
            settings.bt_min_peers_for_stable = n;
        }
        if let Some(v) = self.bt_enable_dht {
            settings.bt_enable_dht = v;
        }
        if let Some(v) = self.bt_enable_pex {
            settings.bt_enable_pex = v;
        }
        if let Some(v) = self.bt_enable_lsd {
            settings.bt_enable_lsd = v;
        }
        if let Some(v) = self
            .bt_encryption_mode
            .as_ref()
            .and_then(parse_torrent_encryption_mode)
        {
            settings.bt_encryption_mode = v;
        }
        if let Some(v) = self.bt_anonymous_mode {
            settings.bt_anonymous_mode = v;
        }
        if let Some(v) = self.bt_allow_multiple_connections_per_ip {
            settings.bt_allow_multiple_connections_per_ip = v;
        }
        if let Some(v) = self.bt_listen_interfaces.take() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                settings.bt_listen_interfaces = trimmed.to_string();
            }
        }
        if let Some(v) = self.bt_outgoing_interfaces.take() {
            settings.bt_outgoing_interfaces = v.trim().to_string();
        }
        if let Some(v) = self.bt_outgoing_port {
            settings.bt_outgoing_port = v;
        }
        if let Some(v) = self.bt_num_outgoing_ports {
            settings.bt_num_outgoing_ports = v;
        }
        if let Some(v) = self.bt_validate_https_trackers {
            settings.bt_validate_https_trackers = v;
        }
        if let Some(v) = self.bt_ssrf_mitigation {
            settings.bt_ssrf_mitigation = v;
        }
    }

    fn apply_proxy_and_update_fields(&mut self, settings: &mut ServerSettings) {
        if let Some(v) = self
            .bt_proxy_type
            .as_ref()
            .and_then(parse_torrent_proxy_type)
        {
            settings.bt_proxy_type = v;
        }
        if let Some(v) = self.bt_proxy_host.take() {
            settings.bt_proxy_host = v.trim().to_string();
        }
        if let Some(v) = self.bt_proxy_port {
            settings.bt_proxy_port = v;
        }
        if let Some(v) = self.bt_proxy_username.take() {
            settings.bt_proxy_username = v;
        }
        if let Some(v) = self.bt_proxy_password.take() {
            settings.bt_proxy_password = v;
        }
        if let Some(v) = self.bt_proxy_hostnames {
            settings.bt_proxy_hostnames = v;
        }
        if let Some(v) = self.bt_proxy_peer_connections {
            settings.bt_proxy_peer_connections = v;
        }
        if let Some(v) = self.bt_proxy_tracker_connections {
            settings.bt_proxy_tracker_connections = v;
        }
        if let Some(v) = self.bt_proxy_send_host_in_connect {
            settings.bt_proxy_send_host_in_connect = v;
        }
        if let Some(v) = self.auto_update_enabled {
            settings.auto_update_enabled = v;
        }
        if let Some(v) = self.update_channel.take()
            && let Some(s) = v.as_str()
        {
            settings.update_channel = if s.eq_ignore_ascii_case("prerelease") {
                UpdateChannel::Prerelease
            } else {
                UpdateChannel::Stable
            };
        }
        if let Some(v) = self.update_check_interval_hours {
            settings.update_check_interval_hours = v.max(1);
        }
    }
}

/// Names of the patch fields the caller actually set (wire names).
/// Values are never logged: the patch carries credentials and local paths.
fn patch_field_names(patch: &ServerSettingsPatch) -> Vec<&'static str> {
    let flags: [(&str, bool); 36] = [
        ("cacheRoot", patch.cache_root.is_some()),
        (
            "cacheSize",
            !matches!(patch.cache_size, CacheSizePatch::Omitted),
        ),
        ("proxyStreamsEnabled", patch.proxy_streams_enabled.is_some()),
        ("transcodeProfile", patch.transcode_profile.is_some()),
        ("btMaxConnections", patch.bt_max_connections.is_some()),
        ("btHandshakeTimeout", patch.bt_handshake_timeout.is_some()),
        ("btRequestTimeout", patch.bt_request_timeout.is_some()),
        (
            "btDownloadSpeedSoftLimit",
            patch.bt_download_speed_soft_limit.is_some(),
        ),
        (
            "btDownloadSpeedHardLimit",
            patch.bt_download_speed_hard_limit.is_some(),
        ),
        (
            "btMinPeersForStable",
            patch.bt_min_peers_for_stable.is_some(),
        ),
        ("btEnableDht", patch.bt_enable_dht.is_some()),
        ("btEnablePex", patch.bt_enable_pex.is_some()),
        ("btEnableLsd", patch.bt_enable_lsd.is_some()),
        ("btEncryptionMode", patch.bt_encryption_mode.is_some()),
        ("btAnonymousMode", patch.bt_anonymous_mode.is_some()),
        (
            "btAllowMultipleConnectionsPerIp",
            patch.bt_allow_multiple_connections_per_ip.is_some(),
        ),
        ("btListenInterfaces", patch.bt_listen_interfaces.is_some()),
        (
            "btOutgoingInterfaces",
            patch.bt_outgoing_interfaces.is_some(),
        ),
        ("btOutgoingPort", patch.bt_outgoing_port.is_some()),
        ("btNumOutgoingPorts", patch.bt_num_outgoing_ports.is_some()),
        ("btProxyType", patch.bt_proxy_type.is_some()),
        ("btProxyHost", patch.bt_proxy_host.is_some()),
        ("btProxyPort", patch.bt_proxy_port.is_some()),
        ("btProxyUsername", patch.bt_proxy_username.is_some()),
        ("btProxyPassword", patch.bt_proxy_password.is_some()),
        ("btProxyHostnames", patch.bt_proxy_hostnames.is_some()),
        (
            "btProxyPeerConnections",
            patch.bt_proxy_peer_connections.is_some(),
        ),
        (
            "btProxyTrackerConnections",
            patch.bt_proxy_tracker_connections.is_some(),
        ),
        (
            "btProxySendHostInConnect",
            patch.bt_proxy_send_host_in_connect.is_some(),
        ),
        (
            "btValidateHttpsTrackers",
            patch.bt_validate_https_trackers.is_some(),
        ),
        ("btSsrfMitigation", patch.bt_ssrf_mitigation.is_some()),
        ("remoteHttps", patch.remote_https.is_some()),
        ("autoUpdateEnabled", patch.auto_update_enabled.is_some()),
        ("updateChannel", patch.update_channel.is_some()),
        (
            "updateCheckIntervalHours",
            patch.update_check_interval_hours.is_some(),
        ),
        ("seedingEnabled", patch.seeding_enabled.is_some()),
    ];
    flags
        .into_iter()
        .filter(|(_, present)| *present)
        .map(|(name, _)| name)
        .collect()
}

pub(crate) async fn update_settings(
    state: &AppState,
    patch: ServerSettingsPatch,
) -> anyhow::Result<()> {
    // Field names only, never values: the patch carries the proxy password,
    // host, interfaces, and cache root.
    tracing::debug!(
        fields = ?patch_field_names(&patch),
        "update_settings: applying patch"
    );

    // Serialize the whole update (snapshot → patch → save → publish)
    // under the update lock: without it, a second update could snapshot
    // the first update's not-yet-persisted candidate and interleave the
    // two writes. The lock is held to the end of this function on every
    // path, and is always acquired before the save lock inside
    // `save_settings`.
    let _update_guard = state.settings_update_lock.lock().await;

    // Build the candidate locally; live settings (and therefore GETs)
    // keep showing the previous values until the candidate persists.
    let mut settings = state.settings.read().await.clone();
    if let Some(ref candidate_cache_root) = patch.cache_root {
        let trimmed = candidate_cache_root.trim();
        if trimmed.contains('\0') {
            anyhow::bail!("cache root cannot contain null bytes");
        }
        if !trimmed.is_empty()
            && crate::downloader::paths_overlap(
                std::path::Path::new(trimmed),
                state.download_manager.root_dir(),
            )
        {
            anyhow::bail!("cache root cannot overlap with persistent offline downloads directory");
        }
    }
    patch.apply(&mut settings);

    let seeding_enabled = settings.seeding_enabled;

    // Build new speed profile from updated settings
    let new_profile = enginefs::backend::TorrentSpeedProfile {
        bt_download_speed_hard_limit: settings.bt_download_speed_hard_limit,
        bt_download_speed_soft_limit: settings.bt_download_speed_soft_limit,
        bt_handshake_timeout: settings.bt_handshake_timeout,
        bt_max_connections: settings.bt_max_connections,
        bt_min_peers_for_stable: settings.bt_min_peers_for_stable,
        bt_request_timeout: settings.bt_request_timeout,
    };
    let new_privacy = TorrentPrivacyConfig {
        bt_enable_dht: settings.bt_enable_dht,
        bt_enable_pex: settings.bt_enable_pex,
        bt_enable_lsd: settings.bt_enable_lsd,
        bt_encryption_mode: settings.bt_encryption_mode,
        bt_anonymous_mode: settings.bt_anonymous_mode,
        bt_allow_multiple_connections_per_ip: settings.bt_allow_multiple_connections_per_ip,
        bt_listen_interfaces: settings.bt_listen_interfaces.clone(),
        bt_outgoing_interfaces: settings.bt_outgoing_interfaces.clone(),
        bt_outgoing_port: settings.bt_outgoing_port,
        bt_num_outgoing_ports: settings.bt_num_outgoing_ports,
        bt_proxy_type: settings.bt_proxy_type,
        bt_proxy_host: settings.bt_proxy_host.clone(),
        bt_proxy_port: settings.bt_proxy_port,
        bt_proxy_username: settings.bt_proxy_username.clone(),
        bt_proxy_password: settings.bt_proxy_password.clone(),
        bt_proxy_hostnames: settings.bt_proxy_hostnames,
        bt_proxy_peer_connections: settings.bt_proxy_peer_connections,
        bt_proxy_tracker_connections: settings.bt_proxy_tracker_connections,
        bt_proxy_send_host_in_connect: settings.bt_proxy_send_host_in_connect,
        bt_validate_https_trackers: settings.bt_validate_https_trackers,
        bt_ssrf_mitigation: settings.bt_ssrf_mitigation,
    };

    // Persist BEFORE publishing in memory or applying to engines: if
    // the write fails, live settings stay at the previous values, so
    // API state never diverges from disk and a rejected patch is never
    // observable (previously the error returned 500 while memory/
    // engines had already moved on, and a restart silently reverted).
    state.save_settings(&settings).await?;
    *state.settings.write().await = settings;

    // Apply updated torrent session settings dynamically.
    state
        .engine
        .update_torrent_settings(&new_profile, &new_privacy)
        .await;
    state
        .download_engine
        .update_torrent_settings(&new_profile, &new_privacy)
        .await;

    state.engine.set_seeding_enabled(seeding_enabled);
    state.download_engine.set_seeding_enabled(seeding_enabled);

    Ok(())
}

pub(crate) async fn set_settings(
    State(state): State<AppState>,
    Json(patch): Json<ServerSettingsPatch>,
) -> AppResult<Json<SuccessResponse>> {
    if let Some(ref candidate_cache_root) = patch.cache_root {
        let trimmed = candidate_cache_root.trim();
        if trimmed.contains('\0') {
            return Err(AppError::bad_request(
                "cache root cannot contain null bytes",
            ));
        }
        if !trimmed.is_empty()
            && crate::downloader::paths_overlap(
                std::path::Path::new(trimmed),
                state.download_manager.root_dir(),
            )
        {
            return Err(AppError::bad_request(
                "cache root cannot overlap with persistent offline downloads directory",
            ));
        }
    }
    update_settings(&state, patch)
        .await
        .map_err(|e| AppError::internal(anyhow::anyhow!("Failed to save settings: {e}")))?;
    Ok(Json(SuccessResponse { success: true }))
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

/// Validate that a loopback tracker-refresh request comes from the local
/// server itself rather than a cross-origin browser page or a DNS-rebinding
/// hostname. Non-browser local clients may omit `Origin`; `null` origins are
/// always rejected.
fn refresh_request_is_local(state: &AppState, headers: &HeaderMap) -> bool {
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
        if !url_host_is_loopback(parsed.host().as_ref())
            || parsed.port_or_known_default() != Some(state.http_addr.port())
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
        {
            return false;
        }
        if !url_host_is_loopback(parsed.host().as_ref())
            || parsed.port_or_known_default() != Some(state.http_addr.port())
        {
            return false;
        }
    }

    true
}

pub(crate) async fn refresh_trackers(
    State(state): State<AppState>,
    crate::state::PeerAddr(peer): crate::state::PeerAddr,
    headers: HeaderMap,
) -> axum::response::Response {
    if !peer.is_some_and(|addr| addr.ip().is_loopback())
        || !refresh_request_is_local(&state, &headers)
    {
        return (
            axum::http::StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "success": false,
                "error": "tracker refresh endpoint is local-only"
            })),
        )
            .into_response();
    }

    // Fetch deadlines live inside `TrackerManager::fetch_trackers` so an
    // outer timeout can never cancel `save_trackers` after atomic rename and
    // leave disk ahead of live in-memory settings.
    let mut any_updated = false;
    match state.engine.refresh_trackers().await {
        Ok(outcome) => {
            if outcome == enginefs::TrackerRefreshOutcome::Updated {
                any_updated = true;
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "Manual tracker refresh failed for primary engine");
            return (
                axum::http::StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "success": false,
                    "error": "Failed to refresh trackers"
                })),
            )
                .into_response();
        }
    }

    if !std::sync::Arc::ptr_eq(&state.engine, &state.download_engine) {
        match state.download_engine.refresh_trackers().await {
            Ok(outcome) => {
                if outcome == enginefs::TrackerRefreshOutcome::Updated {
                    any_updated = true;
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "Manual tracker refresh failed for download engine");
                return (
                    axum::http::StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({
                        "success": false,
                        "error": "Failed to refresh trackers"
                    })),
                )
                    .into_response();
            }
        }
    }

    let status = if any_updated {
        "updated"
    } else {
        "kept_existing"
    };
    (
        axum::http::StatusCode::OK,
        Json(serde_json::json!({
            "success": true,
            "updated": any_updated,
            "status": status
        })),
    )
        .into_response()
}

pub(crate) async fn get_device_info() -> Json<DeviceInfoResponse> {
    let profiles = probe_hwaccel().await;
    Json(DeviceInfoResponse {
        available_hardware_accelerations: profiles,
    })
}

pub(crate) async fn hwaccel_profiler() -> Json<HwaccelProfilesResponse> {
    let profiles = probe_hwaccel().await;
    Json(HwaccelProfilesResponse {
        success: true,
        profiles,
    })
}

static HWACCEL_PROFILES: tokio::sync::OnceCell<Vec<String>> = tokio::sync::OnceCell::const_new();

pub(crate) async fn probe_hwaccel() -> Vec<String> {
    HWACCEL_PROFILES
        .get_or_init(probe_hwaccel_uncached)
        .await
        .clone()
}

async fn probe_hwaccel_uncached() -> Vec<String> {
    let mut profiles = Vec::new();
    let output = match tokio::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .await
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_string(),
        Err(_) => return profiles,
    };

    if output.contains("h264_nvenc") {
        profiles.push("nvenc".to_string());
        if verify_h264_encoder("h264_nvenc").await {
            profiles.push("nvenc:verified".to_string());
        }
    }
    if output.contains("h264_vaapi") {
        profiles.push("vaapi".to_string());
        if verify_h264_encoder("h264_vaapi").await {
            profiles.push("vaapi:verified".to_string());
        }
    }
    if output.contains("h264_vdpau") {
        profiles.push("vdpau".to_string());
    }
    if output.contains("h264_qsv") {
        profiles.push("qsv".to_string());
        if verify_h264_encoder("h264_qsv").await {
            profiles.push("qsv:verified".to_string());
        }
    }
    if output.contains("h264_omx") {
        profiles.push("omx".to_string());
    }
    if output.contains("h264_v4l2m2m") {
        profiles.push("v4l2m2m".to_string());
        if verify_h264_encoder("h264_v4l2m2m").await {
            profiles.push("v4l2m2m:verified".to_string());
        }
    }
    if output.contains("h264_videotoolbox") {
        profiles.push("videotoolbox".to_string());
        if verify_h264_encoder("h264_videotoolbox").await {
            profiles.push("videotoolbox:verified".to_string());
        }
    }
    if output.contains("h264_mediacodec") {
        profiles.push("mediacodec".to_string());
    }

    profiles
}

async fn verify_h264_encoder(encoder: &str) -> bool {
    let mut cmd = tokio::process::Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=64x64:rate=1:duration=1",
        "-frames:v",
        "1",
        "-an",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
    ]);

    let output = match tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => {
            tracing::debug!(encoder, error = %err, "hardware encoder verification failed to spawn");
            return false;
        }
        Err(_) => {
            tracing::debug!(encoder, "hardware encoder verification timed out");
            return false;
        }
    };

    if output.status.success() {
        tracing::info!(encoder, "hardware encoder verified");
        true
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        tracing::debug!(
            encoder,
            status = ?output.status.code(),
            stderr = %stderr.trim(),
            "hardware encoder listed by FFmpeg but failed verification"
        );
        false
    }
}

#[derive(serde::Serialize)]
struct CertificateGetRequest<'a> {
    #[serde(rename = "authKey")]
    auth_key: &'a str,
    #[serde(rename = "ipAddress")]
    ip_address: &'a str,
}

#[derive(serde::Deserialize)]
struct CertificateApiResponse {
    result: Option<CertificateApiResult>,
}

#[derive(serde::Deserialize)]
struct CertificateApiResult {
    certificate: Option<String>,
}

#[derive(serde::Deserialize)]
struct InnerCertData {
    certificate: Option<String>,
    #[serde(rename = "privateKey")]
    private_key: Option<String>,
    #[serde(rename = "commonName")]
    common_name: Option<String>,
}

pub(crate) async fn get_https(
    State(state): State<AppState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> AppResult<Json<CertificateSuccessResponse>> {
    let ip_address = params
        .get("ipAddress")
        .ok_or_else(|| AppError::bad_request("Missing ipAddress"))?;
    let auth_key = params
        .get("authKey")
        .ok_or_else(|| AppError::bad_request("Missing authKey"))?;

    let api_url = "https://api.strem.io/api/certificateGet";

    let payload = CertificateGetRequest {
        auth_key,
        ip_address,
    };

    let resp = state
        .http_client
        .post(api_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| AppError::internal(anyhow::anyhow!("API error: {e}")))?;

    let api_resp: CertificateApiResponse = resp
        .json()
        .await
        .map_err(|e| AppError::internal(anyhow::anyhow!("JSON error: {e}")))?;

    // Parity with http_client_804.js: parse certificate response
    let result = api_resp
        .result
        .ok_or_else(|| AppError::not_found("No certificate found in response"))?;

    let cert_data_str = result
        .certificate
        .ok_or_else(|| AppError::not_found("Certificate field missing"))?;

    let cert_data: InnerCertData = serde_json::from_str(&cert_data_str).map_err(|_| {
        AppError::internal(anyhow::anyhow!("Failed to parse inner certificate JSON"))
    })?;

    // Save to disk for main.rs HTTPS listener
    if let (Some(cert), Some(key)) = (
        cert_data.certificate.as_deref(),
        cert_data.private_key.as_deref(),
    ) {
        let cert_path = state.config_dir.join("https-cert.pem");
        let key_path = state.config_dir.join("https-key.pem");

        if let Err(e) = tokio::fs::write(&cert_path, cert).await {
            tracing::error!("Failed to write https-cert.pem: {e}");
            return Err(AppError::internal(anyhow::anyhow!(
                "Failed to write https-cert.pem: {e}"
            )));
        }
        if let Err(e) = tokio::fs::write(&key_path, key).await {
            tracing::error!("Failed to write https-key.pem: {e}");
            return Err(AppError::internal(anyhow::anyhow!(
                "Failed to write https-key.pem: {e}"
            )));
        }
        tracing::info!("Saved HTTPS certificates");
    }

    let domain = format!(
        "{}-{}",
        ip_address.replace('.', "-"),
        cert_data
            .common_name
            .as_deref()
            .unwrap_or("")
            .replace('*', "")
    );

    Ok(Json(CertificateSuccessResponse {
        ip_address: ip_address.clone(),
        domain,
        port: state.http_addr.port(),
    }))
}

pub(crate) async fn get_samples(
    axum::extract::Path(filename): axum::extract::Path<String>,
) -> AppResult {
    Err(AppError::not_found(format!("Sample {filename} not found")))
}

pub(crate) async fn get_engine_stats(
    State(state): State<AppState>,
    axum::extract::Path(info_hash): axum::extract::Path<String>,
) -> AppResult<Json<enginefs::backend::EngineStats>> {
    let info_hash = info_hash.to_lowercase();
    if !compat::is_info_hash(&info_hash) {
        return Err(AppError::bad_request(format!(
            "invalid info hash: {info_hash}"
        )));
    }

    // Try to get existing engine, or auto-create from info hash
    let engine = if let Some(e) = state.download_engine.get_engine(&info_hash).await {
        e
    } else if let Some(e) = state.engine.get_engine(&info_hash).await {
        e
    } else {
        tracing::info!("Auto-creating engine for stats request: {info_hash}");
        let magnet = format!("magnet:?xt=urn:btih:{info_hash}");
        let source = enginefs::backend::TorrentSource::Url(magnet);
        state
            .download_engine
            .add_torrent(source, None)
            .await
            .map_err(|e| AppError::internal(anyhow::anyhow!("Failed to create engine: {e}")))?
    };

    let engine_stats = engine.get_statistics().await;
    Ok(Json(engine_stats))
}

pub(crate) async fn get_file_stats(
    State(state): State<AppState>,
    axum::extract::Path((info_hash, requested_idx)): axum::extract::Path<(String, String)>,
    RawQuery(query_str): RawQuery,
) -> AppResult<Json<enginefs::backend::EngineStats>> {
    let info_hash = info_hash.to_lowercase();
    if !compat::is_info_hash(&info_hash) {
        return Err(AppError::bad_request(format!(
            "invalid info hash: {info_hash}"
        )));
    }

    // Try to get existing engine, or auto-create from info hash
    let engine = if let Some(e) = state.download_engine.get_engine(&info_hash).await {
        e
    } else if let Some(e) = state.engine.get_engine(&info_hash).await {
        e
    } else {
        tracing::info!("Auto-creating engine for file stats request: {info_hash}");
        let magnet = format!("magnet:?xt=urn:btih:{info_hash}");
        let source = enginefs::backend::TorrentSource::Url(magnet);
        state
            .download_engine
            .add_torrent(source, None)
            .await
            .map_err(|e| AppError::internal(anyhow::anyhow!("Failed to create engine: {e}")))?
    };

    let files = engine.handle.get_files().await;
    let candidates = files
        .iter()
        .enumerate()
        .map(|(index, file)| compat::FileCandidate {
            index,
            name: &file.name,
            length: file.length,
        })
        .collect::<Vec<_>>();
    let filters = compat::query_values(query_str.as_deref(), "f");
    let idx = compat::resolve_file_idx(&requested_idx, &candidates, &filters)
        .map_err(AppError::not_found)?;

    state
        .stream_engine()
        .refresh_existing_hls_playback(&info_hash, idx, "stats-json")
        .await;

    let mut engine_stats = engine.get_statistics().await;
    if idx >= engine_stats.files.len() {
        return Err(AppError::not_found("File index out of bounds"));
    }

    let file = &engine_stats.files[idx];
    engine_stats.stream_name = file.name.clone();
    engine_stats.stream_len = file.length;
    engine_stats.stream_progress = progress_ratio(file.downloaded, file.length);

    Ok(Json(engine_stats))
}

#[expect(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    reason = "Progress ratio for stats display does not require 53-bit exactness"
)]
fn progress_ratio(downloaded: u64, length: u64) -> f64 {
    if length > 0 {
        (downloaded as f64 / length as f64).min(1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Path;

    #[test]
    fn patch_field_names_report_presence_without_values() {
        let patch = ServerSettingsPatch {
            bt_proxy_password: Some("sekrit".to_owned()),
            bt_max_connections: Some(50),
            ..Default::default()
        };
        let names = patch_field_names(&patch);
        assert_eq!(names, ["btMaxConnections", "btProxyPassword"]);
        assert!(
            !format!("{names:?}").contains("sekrit"),
            "patch values must never be logged"
        );
    }
    use std::sync::Arc;

    fn settings_with(cache_root: &str) -> ServerSettings {
        ServerSettings {
            cache_root: cache_root.to_owned(),
            ..ServerSettings::default()
        }
    }

    fn refresh_headers(entries: &[(&str, &str)]) -> axum::http::HeaderMap {
        let mut headers = axum::http::HeaderMap::new();
        for (name, value) in entries {
            headers.insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).expect("header name"),
                axum::http::HeaderValue::from_str(value).expect("header value"),
            );
        }
        headers
    }

    fn local_refresh_headers() -> axum::http::HeaderMap {
        refresh_headers(&[("host", "127.0.0.1:11470")])
    }

    #[tokio::test]
    async fn update_settings_persists_before_applying() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings_with("/original-cache"),
            config_dir.path().to_path_buf(),
        )
        .await;

        let patch = ServerSettingsPatch {
            cache_root: Some("/new-cache".to_owned()),
            ..Default::default()
        };
        update_settings(&state, patch)
            .await
            .expect("update succeeds");

        assert_eq!(state.settings.read().await.cache_root, "/new-cache");
        let on_disk: serde_json::Value = serde_json::from_str(
            &tokio::fs::read_to_string(config_dir.path().join("settings.json"))
                .await
                .expect("settings file written"),
        )
        .expect("settings file parses");
        assert_eq!(on_disk["cacheRoot"], "/new-cache");
    }

    #[tokio::test]
    async fn cache_size_patch_distinguishes_omitted_zero_and_explicit_null() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings_with("/original-cache"),
            config_dir.path().to_path_buf(),
        )
        .await;
        let finite = state.settings.read().await.cache_size;
        assert!(
            finite.is_some_and(|n| n > 0.0),
            "seeded finite limit: {finite:?}"
        );

        // Omitted field leaves the limit unchanged.
        let patch: ServerSettingsPatch = serde_json::from_str("{}").expect("empty patch parses");
        update_settings(&state, patch)
            .await
            .expect("update succeeds");
        assert_eq!(state.settings.read().await.cache_size, finite);

        // Zero is a finite limit, not unlimited.
        let patch: ServerSettingsPatch =
            serde_json::from_str(r#"{"cacheSize":0}"#).expect("zero patch parses");
        update_settings(&state, patch)
            .await
            .expect("update succeeds");
        assert_eq!(state.settings.read().await.cache_size, Some(0.0));

        // Explicit null clears the limit (Infinite) and persists as null.
        let patch: ServerSettingsPatch =
            serde_json::from_str(r#"{"cacheSize":null}"#).expect("null patch parses");
        update_settings(&state, patch)
            .await
            .expect("update succeeds");
        assert_eq!(state.settings.read().await.cache_size, None);
        let on_disk: serde_json::Value = serde_json::from_str(
            &tokio::fs::read_to_string(config_dir.path().join("settings.json"))
                .await
                .expect("settings file written"),
        )
        .expect("settings file parses");
        assert!(
            on_disk
                .get("cacheSize")
                .is_some_and(serde_json::Value::is_null),
            "persisted settings must carry an explicit null cacheSize: {on_disk}"
        );
        let reloaded: ServerSettings = serde_json::from_value(on_disk).expect("settings reload");
        assert_eq!(reloaded.cache_size, None, "reloaded limit stays unlimited");
    }

    #[tokio::test]
    async fn update_settings_rolls_back_memory_when_save_fails() {
        let config_dir = tempfile::tempdir().expect("config dir");
        // Force the persist step to fail: settings.json is a directory, so
        // the atomic rename onto it cannot succeed.
        tokio::fs::create_dir(config_dir.path().join("settings.json"))
            .await
            .expect("settings.json directory");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings_with("/original-cache"),
            config_dir.path().to_path_buf(),
        )
        .await;

        let patch = ServerSettingsPatch {
            cache_root: Some("/new-cache".to_owned()),
            ..Default::default()
        };
        let result = update_settings(&state, patch).await;
        assert!(
            result.is_err(),
            "unwritable settings file must fail the update"
        );
        assert_eq!(
            state.settings.read().await.cache_root,
            "/original-cache",
            "memory must roll back when persisting fails (no divergence from disk)"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_failed_updates_all_roll_back_to_the_original() {
        let config_dir = tempfile::tempdir().expect("config dir");
        // Every save fails: settings.json is a directory.
        tokio::fs::create_dir(config_dir.path().join("settings.json"))
            .await
            .expect("settings.json directory");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings_with("/original-cache"),
            config_dir.path().to_path_buf(),
        )
        .await;

        // Overlapping failed updates: each one's rollback snapshot must be
        // the pre-update settings, never another update's rejected patch.
        // Without the update lock, a later rollback can restore a snapshot
        // that already contains an earlier rejected patch.
        for round in 0..10 {
            let barrier = Arc::new(tokio::sync::Barrier::new(4));
            let mut tasks = Vec::new();
            for idx in 0..4_usize {
                let task_state = state.clone();
                let task_barrier = Arc::clone(&barrier);
                tasks.push(tokio::spawn(async move {
                    task_barrier.wait().await;
                    let patch = ServerSettingsPatch {
                        cache_root: Some(format!("/rejected-{idx}")),
                        ..Default::default()
                    };
                    update_settings(&task_state, patch).await
                }));
            }
            for task in tasks {
                let result = task.await.expect("update task");
                assert!(result.is_err(), "round {round}: save must fail");
            }
            assert_eq!(
                state.settings.read().await.cache_root,
                "/original-cache",
                "round {round}: no rejected patch may survive concurrent rollbacks"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_successful_updates_keep_memory_and_disk_in_agreement() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings_with("/original-cache"),
            config_dir.path().to_path_buf(),
        )
        .await;

        for round in 0..10 {
            let barrier = Arc::new(tokio::sync::Barrier::new(4));
            let mut tasks = Vec::new();
            for idx in 0..4_usize {
                let task_state = state.clone();
                let task_barrier = Arc::clone(&barrier);
                tasks.push(tokio::spawn(async move {
                    task_barrier.wait().await;
                    let patch = ServerSettingsPatch {
                        cache_root: Some(format!("/accepted-{round}-{idx}")),
                        ..Default::default()
                    };
                    update_settings(&task_state, patch)
                        .await
                        .expect("update succeeds");
                }));
            }
            for task in tasks {
                task.await.expect("update task");
            }

            // Whichever update lands last, disk must agree with memory: an
            // older snapshot must never overwrite a newer one after the fact.
            let memory = state.settings.read().await.cache_root.clone();
            let on_disk: serde_json::Value = serde_json::from_str(
                &tokio::fs::read_to_string(config_dir.path().join("settings.json"))
                    .await
                    .expect("settings file written"),
            )
            .expect("settings file parses");
            assert_eq!(
                on_disk["cacheRoot"], memory,
                "round {round}: final on-disk settings must match final in-memory settings"
            );
            assert!(
                memory.starts_with(&format!("/accepted-{round}-")),
                "round {round}: one of the accepted patches won: {memory}"
            );
        }
    }

    #[tokio::test]
    async fn engine_stats_rejects_malformed_info_hash_without_creating_engine() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            settings_with("/cache"),
            config_dir.path().to_path_buf(),
        )
        .await;

        for malformed in ["nothex", "xyz-123", "0123"] {
            let result = get_engine_stats(State(state.clone()), Path(malformed.to_owned())).await;
            // Assert the specific rejection: without the `is_info_hash`
            // guard, the magnet parse below fails with an internal
            // error and no engine — also an `Err` with nothing created —
            // so a bare `is_err` would not catch removal of the guard.
            assert!(
                matches!(&result, Err(AppError::BadRequest(message)) if message.contains("invalid info hash")),
                "malformed info hash {malformed} must be a BadRequest from the \
                 info-hash guard, got {result:?}"
            );
            assert!(
                state.download_engine.get_engine(malformed).await.is_none(),
                "no engine may be created for malformed hash {malformed}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[expect(
        clippy::too_many_lines,
        reason = "Covers loopback, header, persistence, and tracker-refresh success/failure paths"
    )]
    async fn refresh_trackers_requires_loopback_peer_and_succeeds_locally() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let body = "udp://local.example:1337\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let settings = Arc::new(tokio::sync::RwLock::new(ServerSettings {
            trackers_source_url: format!("http://{addr}/trackers.txt"),
            ..settings_with("/cache")
        }));
        let update_lock = Arc::new(tokio::sync::Mutex::new(()));
        let storage = Arc::new(crate::state::TrackerStorageBridge::new(
            Arc::clone(&settings),
            config_dir.path().join("settings.json"),
            Arc::clone(&update_lock),
        ));
        let engine = Arc::new(
            enginefs::EngineFS::new_with_storage(
                engine_root.path().to_path_buf(),
                enginefs::backend::BackendConfig::default(),
                Some(storage),
            )
            .await
            .expect("engine with storage"),
        );
        let state = AppState {
            settings_update_lock: update_lock,
            ..AppState::new_with_shared_settings(engine, settings, config_dir.path().to_path_buf())
        };

        // Missing and non-loopback peers fail closed with 403.
        for peer in [
            None,
            Some(std::net::SocketAddr::from(([192, 0, 2, 1], 1234))),
        ] {
            let resp = refresh_trackers(
                State(state.clone()),
                crate::state::PeerAddr(peer),
                local_refresh_headers(),
            )
            .await;
            assert_eq!(resp.status(), axum::http::StatusCode::FORBIDDEN);
        }

        // Cross-origin browsers, DNS-rebinding Host headers, and `null`
        // origins are rejected even from a loopback peer.
        let local_peer =
            crate::state::PeerAddr(Some(std::net::SocketAddr::from(([127, 0, 0, 1], 5555))));
        for headers in [
            refresh_headers(&[("host", "evil.example:11470")]),
            refresh_headers(&[("host", "127.0.0.1:9999")]),
            refresh_headers(&[("host", "127.0.0.1:11470"), ("origin", "null")]),
            refresh_headers(&[
                ("host", "127.0.0.1:11470"),
                ("origin", "https://evil.example"),
            ]),
            refresh_headers(&[
                ("host", "127.0.0.1:11470"),
                ("origin", "http://127.0.0.1:9999"),
            ]),
        ] {
            let resp = refresh_trackers(State(state.clone()), local_peer, headers).await;
            assert_eq!(resp.status(), axum::http::StatusCode::FORBIDDEN);
        }

        // Loopback peer succeeds and persists synchronously before returning.
        let ok = refresh_trackers(
            State(state.clone()),
            local_peer,
            refresh_headers(&[
                ("host", "127.0.0.1:11470"),
                ("origin", "http://127.0.0.1:11470"),
            ]),
        )
        .await;
        assert_eq!(ok.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(ok.into_body(), 1024)
            .await
            .expect("body bytes");
        let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body");
        assert_eq!(payload["success"], true);
        assert_eq!(payload["updated"], true);
        assert_eq!(payload["status"], "updated");
        assert_eq!(
            state.settings.read().await.cached_trackers,
            ["udp://local.example:1337"]
        );
        let on_disk: ServerSettings = serde_json::from_str(
            &tokio::fs::read_to_string(config_dir.path().join("settings.json"))
                .await
                .expect("read persisted settings"),
        )
        .expect("parse persisted settings");
        assert_eq!(on_disk.cached_trackers, ["udp://local.example:1337"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refresh_trackers_reports_kept_existing_on_empty_upstream_list() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n\n\n";
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let existing = vec!["udp://keep.example:1337".to_owned()];
        let settings = Arc::new(tokio::sync::RwLock::new(ServerSettings {
            trackers_source_url: format!("http://{addr}/trackers.txt"),
            cached_trackers: existing.clone(),
            ..settings_with("/cache")
        }));
        let update_lock = Arc::new(tokio::sync::Mutex::new(()));
        let storage = Arc::new(crate::state::TrackerStorageBridge::new(
            Arc::clone(&settings),
            config_dir.path().join("settings.json"),
            Arc::clone(&update_lock),
        ));
        let engine = Arc::new(
            enginefs::EngineFS::new_with_storage(
                engine_root.path().to_path_buf(),
                enginefs::backend::BackendConfig::default(),
                Some(storage),
            )
            .await
            .expect("engine with storage"),
        );
        let state = AppState {
            settings_update_lock: update_lock,
            ..AppState::new_with_shared_settings(engine, settings, config_dir.path().to_path_buf())
        };

        let resp = refresh_trackers(
            State(state.clone()),
            crate::state::PeerAddr(Some(std::net::SocketAddr::from(([127, 0, 0, 1], 5555)))),
            local_refresh_headers(),
        )
        .await;
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 1024)
            .await
            .expect("body bytes");
        let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body");
        assert_eq!(payload["success"], true);
        assert_eq!(payload["updated"], false);
        assert_eq!(payload["status"], "kept_existing");
        assert_eq!(state.settings.read().await.cached_trackers, existing);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refresh_trackers_returns_bad_gateway_on_upstream_failure_and_keeps_existing_cache() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 512];
                let _ = socket.read(&mut buf).await;
                let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let existing = vec!["udp://keep.example:1337".to_owned()];
        let settings = Arc::new(tokio::sync::RwLock::new(ServerSettings {
            trackers_source_url: format!("http://{addr}/trackers.txt"),
            cached_trackers: existing.clone(),
            ..settings_with("/cache")
        }));
        let update_lock = Arc::new(tokio::sync::Mutex::new(()));
        let storage = Arc::new(crate::state::TrackerStorageBridge::new(
            Arc::clone(&settings),
            config_dir.path().join("settings.json"),
            Arc::clone(&update_lock),
        ));
        let engine = Arc::new(
            enginefs::EngineFS::new_with_storage(
                engine_root.path().to_path_buf(),
                enginefs::backend::BackendConfig::default(),
                Some(storage),
            )
            .await
            .expect("engine with storage"),
        );
        let state = AppState {
            settings_update_lock: update_lock,
            ..AppState::new_with_shared_settings(engine, settings, config_dir.path().to_path_buf())
        };

        let resp = refresh_trackers(
            State(state.clone()),
            crate::state::PeerAddr(Some(std::net::SocketAddr::from(([127, 0, 0, 1], 5555)))),
            local_refresh_headers(),
        )
        .await;
        assert_eq!(resp.status(), axum::http::StatusCode::BAD_GATEWAY);
        assert_eq!(state.settings.read().await.cached_trackers, existing);
    }
}
