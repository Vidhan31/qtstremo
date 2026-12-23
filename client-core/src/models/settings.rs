use std::sync::Arc;

use core_env::DesktopEnv;
use server_connector::{AppServerConnector, ServerConnector};

/// Spatial audio output mode exposed in player settings.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpatialAudioMode {
    /// Standard stereo / pass-through output.
    #[default]
    Disabled,
    /// Binaural HRTF headphone downmix.
    BinauralHrtf,
    /// 7.1 virtual surround matrix.
    SurroundMatrix,
}
use stremio_core::{
    models::{
        board_catalogs::BoardCatalogs,
        common::{
            Loadable, SPOTLIGHT_CATALOGS_COUNT, board_plan, default_spotlight_requests,
            spotlight_items, spotlight_requests_from_plan,
        },
        data_export::DataExport,
    },
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionLoad, ActionStreamingServer},
    },
    types::{
        content_settings::{ContentSettingsBucket, ContentSettingsGroup},
        profile::{Profile, Settings as ProfileSettings},
        server_urls::ServerUrlsBucket,
        streaming_server::Settings as StreamingServerSettings,
    },
};

use crate::{
    app_model::{AppModel, AppModelField},
    config::{AppConfig, RgbaColor, parse_rgba_hex},
    ui::{
        BoardCatalogEntryView, BoardCatalogsSyncView, DataExportSyncView, SettingsSyncView,
        UiEvent, UiHandle,
    },
};

const SPATIAL_AUDIO_MODE_SETTING: &str = "spatial_audio_mode";

/// Port through which `SettingsController` controls spatial audio
/// settings on the active playback engine without depending on a UI toolkit.
pub trait PlaybackSettingsPort: Send + Sync + 'static {
    fn set_spatial_audio_mode(&self, mode: SpatialAudioMode);
}

/// Initial settings state returned during startup before async DB/server sync completes.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "TIDB visibility toggles are independent binary preferences"
)]
pub struct SettingsBootstrapView {
    pub interface_language_options: Vec<String>,
    pub spatial_audio_mode_label: String,
    pub spatial_audio_status: String,
    pub tidb_show_intro: bool,
    pub tidb_show_recap: bool,
    pub tidb_show_credits: bool,
    pub tidb_show_preview: bool,
    pub custom_titlebar: bool,
    pub app_version: String,
    pub build_version: String,
}

/// Formats a `stremio-core` `Loadable` streaming-server settings state into a UI status badge string.
#[must_use]
pub fn streaming_server_status_label<T, E>(loadable: &Loadable<T, E>) -> &'static str {
    match loadable {
        Loadable::Ready(_) => "Online",
        Loadable::Err(_) => "Error",
        Loadable::Loading => "Loading",
    }
}

fn spatial_audio_mode_from_value(value: &str) -> Option<SpatialAudioMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "disabled" => Some(SpatialAudioMode::Disabled),
        "binaural-hrtf" | "binaural hrtf" => Some(SpatialAudioMode::BinauralHrtf),
        "surround-matrix" | "7.1 virtual surround" => Some(SpatialAudioMode::SurroundMatrix),
        _ => None,
    }
}

fn spatial_audio_mode_id(mode: SpatialAudioMode) -> &'static str {
    match mode {
        SpatialAudioMode::Disabled => "disabled",
        SpatialAudioMode::BinauralHrtf => "binaural-hrtf",
        SpatialAudioMode::SurroundMatrix => "surround-matrix",
    }
}

fn spatial_audio_mode_label(mode: SpatialAudioMode) -> &'static str {
    match mode {
        SpatialAudioMode::Disabled => "Disabled",
        SpatialAudioMode::BinauralHrtf => "Binaural HRTF",
        SpatialAudioMode::SurroundMatrix => "7.1 Virtual Surround",
    }
}

/// Applies a whole-`Settings` mutation under the shared settings-write
/// lock, fenced against concurrent writers and identity changes:
/// upstream `UpdateSettings` replaces the entire settings object, so a
/// clone taken before another writer (or a profile switch / sign-in /
/// logout installing a new identity) lands would silently revert
/// their fields — or overwrite the new profile's settings with the
/// outgoing profile's. The mutation is applied to a clone, the live
/// settings are re-read, and only an unchanged base is dispatched;
/// otherwise the mutation is re-applied onto the fresh clone. Updates
/// must be idempotent field assignments (all callers are).
pub fn update_profile_settings(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    update: impl FnMut(&mut ProfileSettings),
) {
    update_profile_settings_for_uid(runtime, None, update);
}

/// Like [`update_profile_settings`], but fenced to the initiating
/// profile identity: when `expected_uid` is `Some(uid)` (itself
/// `Option<UserId>`, so a guest initiator is `Some(None)`), a snapshot
/// whose live identity differs is neither retried onto nor dispatched
/// onto the new profile — the edit is dropped instead of landing on
/// whoever happens to be active when a retry runs. The base is
/// re-validated on every attempt, including the last: an exhausted
/// loop dispatches nothing rather than forcing a stale replacement.
pub fn update_profile_settings_for_uid(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    expected_uid: Option<&stremio_core::types::profile::UID>,
    mut update: impl FnMut(&mut ProfileSettings),
) {
    const MAX_ATTEMPTS: usize = 8;
    let _write_guard = crate::models::profiles_manager::settings_write_guard();
    for _attempt in 0..MAX_ATTEMPTS {
        let Ok(model) = runtime.model() else {
            return;
        };
        let base_uid = model.ctx.profile.uid();
        if expected_uid.is_some_and(|expected| expected != &base_uid) {
            return;
        }
        let base = model.ctx.profile.settings.clone();
        drop(model);
        let mut candidate = base.clone();
        update(&mut candidate);
        let still_current = runtime.model().is_ok_and(|model| {
            let live_uid = model.ctx.profile.uid();
            live_uid == base_uid
                && model.ctx.profile.settings == base
                && expected_uid.is_none_or(|expected| expected == &live_uid)
        });
        if still_current {
            runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::UpdateSettings(candidate)),
            });
            return;
        }
    }
}

struct InterfaceLanguage {
    name: &'static str,
    locale: &'static str,
    code: &'static str,
}

const INTERFACE_LANGUAGES: &[InterfaceLanguage] = &[
    InterfaceLanguage {
        name: "العربية",
        locale: "ar-AR",
        code: "ara",
    },
    InterfaceLanguage {
        name: "Беларуская",
        locale: "be-BY",
        code: "bel",
    },
    InterfaceLanguage {
        name: "български език",
        locale: "bg-BG",
        code: "bul",
    },
    InterfaceLanguage {
        name: "বাংলা",
        locale: "bn-BD",
        code: "ben",
    },
    InterfaceLanguage {
        name: "català",
        locale: "ca-ES",
        code: "cat",
    },
    InterfaceLanguage {
        name: "čeština",
        locale: "cs-CZ",
        code: "ces",
    },
    InterfaceLanguage {
        name: "dansk",
        locale: "da-DK",
        code: "dan",
    },
    InterfaceLanguage {
        name: "Deutsch",
        locale: "de-DE",
        code: "deu",
    },
    InterfaceLanguage {
        name: "ελληνικά",
        locale: "el-GR",
        code: "ell",
    },
    InterfaceLanguage {
        name: "English",
        locale: "en-US",
        code: "eng",
    },
    InterfaceLanguage {
        name: "Esperanto",
        locale: "eo-EO",
        code: "epo",
    },
    InterfaceLanguage {
        name: "español",
        locale: "es-ES",
        code: "spa",
    },
    InterfaceLanguage {
        name: "Eesti",
        locale: "et-EE",
        code: "est",
    },
    InterfaceLanguage {
        name: "euskara",
        locale: "eu-ES",
        code: "eus",
    },
    InterfaceLanguage {
        name: "فارسی",
        locale: "fa-IR",
        code: "fas",
    },
    InterfaceLanguage {
        name: "Suomi",
        locale: "fi-FI",
        code: "fin",
    },
    InterfaceLanguage {
        name: "Français",
        locale: "fr-FR",
        code: "fra",
    },
    InterfaceLanguage {
        name: "עברית",
        locale: "he-IL",
        code: "heb",
    },
    InterfaceLanguage {
        name: "हिन्दी",
        locale: "hi-IN",
        code: "hin",
    },
    InterfaceLanguage {
        name: "hrvatski jezik",
        locale: "hr-HR",
        code: "hrv",
    },
    InterfaceLanguage {
        name: "magyar",
        locale: "hu-HU",
        code: "hun",
    },
    InterfaceLanguage {
        name: "Bahasa Indonesia",
        locale: "id-ID",
        code: "ind",
    },
    InterfaceLanguage {
        name: "italiano",
        locale: "it-IT",
        code: "ita",
    },
    InterfaceLanguage {
        name: "日本語 (にほんご)",
        locale: "ja-JP",
        code: "jpn",
    },
    InterfaceLanguage {
        name: "한국어",
        locale: "ko-KR",
        code: "kor",
    },
    InterfaceLanguage {
        name: "Lietuvių",
        locale: "lt-LT",
        code: "lit",
    },
    InterfaceLanguage {
        name: "македонски јазик",
        locale: "mk-MK",
        code: "mkd",
    },
    InterfaceLanguage {
        name: "ဗမာစာ",
        locale: "my-BM",
        code: "mya",
    },
    InterfaceLanguage {
        name: "नेपाली",
        locale: "ne-NP",
        code: "nep",
    },
    InterfaceLanguage {
        name: "Norsk bokmål",
        locale: "nb-NO",
        code: "nob",
    },
    InterfaceLanguage {
        name: "Nederlands",
        locale: "nl-NL",
        code: "nld",
    },
    InterfaceLanguage {
        name: "Norsk nynorsk",
        locale: "nn-NO",
        code: "nno",
    },
    InterfaceLanguage {
        name: "ਪੰਜਾਬੀ",
        locale: "pa-IN",
        code: "pan",
    },
    InterfaceLanguage {
        name: "język polski",
        locale: "pl-PL",
        code: "pol",
    },
    InterfaceLanguage {
        name: "português Brazil",
        locale: "pt-BR",
        code: "por",
    },
    InterfaceLanguage {
        name: "português",
        locale: "pt-PT",
        code: "por",
    },
    InterfaceLanguage {
        name: "Română",
        locale: "ro-RO",
        code: "ron",
    },
    InterfaceLanguage {
        name: "русский язык",
        locale: "ru-RU",
        code: "rus",
    },
    InterfaceLanguage {
        name: "Slovenčina",
        locale: "sk-SK",
        code: "slk",
    },
    InterfaceLanguage {
        name: "slovenski jezik",
        locale: "sl-SL",
        code: "slv",
    },
    InterfaceLanguage {
        name: "српски језик",
        locale: "sr-RS",
        code: "srp",
    },
    InterfaceLanguage {
        name: "Svenska",
        locale: "sv-SE",
        code: "swe",
    },
    InterfaceLanguage {
        name: "தமிழ்",
        locale: "ta-IN",
        code: "tam",
    },
    InterfaceLanguage {
        name: "తెలుగు",
        locale: "te-IN",
        code: "tel",
    },
    InterfaceLanguage {
        name: "Türkçe",
        locale: "tr-TR",
        code: "tur",
    },
    InterfaceLanguage {
        name: "українська мова",
        locale: "uk-UA",
        code: "ukr",
    },
    InterfaceLanguage {
        name: "اُرْدُو",
        locale: "ur-PK",
        code: "urd",
    },
    InterfaceLanguage {
        name: "Tiếng Việt",
        locale: "vi-VN",
        code: "vie",
    },
    InterfaceLanguage {
        name: "中文(中华人民共和国)",
        locale: "zh-CN",
        code: "zho",
    },
    InterfaceLanguage {
        name: "中文(香港特别行政區)",
        locale: "zh-HK",
        code: "zho",
    },
    InterfaceLanguage {
        name: "中文(台灣)",
        locale: "zh-TW",
        code: "zho",
    },
];

fn legacy_language_code(value: &str) -> &str {
    match value {
        "ar" => "ara",
        "be" => "bel",
        "bg" => "bul",
        "bn" => "ben",
        "ca" => "cat",
        "cs" | "cze" => "ces",
        "da" => "dan",
        "de" | "ger" => "deu",
        "el" | "gre" => "ell",
        "en" => "eng",
        "eo" => "epo",
        "es" => "spa",
        "et" => "est",
        "eu" | "baq" => "eus",
        "fa" | "per" => "fas",
        "fi" => "fin",
        "fr" | "fre" | "free" | "fra" => "fra",
        "he" => "heb",
        "hi" => "hin",
        "hr" | "scr" => "hrv",
        "hu" => "hun",
        "id" => "ind",
        "it" => "ita",
        "ja" => "jpn",
        "ko" => "kor",
        "lt" => "lit",
        "mk" | "mac" => "mkd",
        "my" | "bur" => "mya",
        "nb" => "nob",
        "ne" => "nep",
        "nl" | "dut" => "nld",
        "nn" => "nno",
        "pa" => "pan",
        "pl" => "pol",
        "pt" => "por",
        "ro" | "rum" => "ron",
        "ru" => "rus",
        "sk" | "slo" => "slk",
        "sl" => "slv",
        "sr" | "scc" => "srp",
        "sv" => "swe",
        "ta" => "tam",
        "te" => "tel",
        "tr" => "tur",
        "uk" => "ukr",
        "ur" => "urd",
        "vi" => "vie",
        "zh" | "chi" => "zho",
        _ => value,
    }
}

fn find_interface_language(value: &str) -> Option<&'static InterfaceLanguage> {
    let value = value.trim();
    INTERFACE_LANGUAGES
        .iter()
        .find(|language| {
            language.name == value
                || language.locale.eq_ignore_ascii_case(value)
                || language.code.eq_ignore_ascii_case(value)
        })
        .or_else(|| {
            let normalized = value.to_ascii_lowercase();
            let code = legacy_language_code(&normalized);
            INTERFACE_LANGUAGES
                .iter()
                .find(|language| language.code == code)
        })
}

fn interface_language_code(value: &str) -> String {
    find_interface_language(value)
        .map_or_else(|| value.trim(), |language| language.locale)
        .to_owned()
}

fn language_code(value: &str) -> String {
    find_interface_language(value)
        .map_or_else(|| value.trim(), |language| language.code)
        .to_owned()
}

fn language_display(value: &str) -> String {
    find_interface_language(value)
        .map_or(value, |language| language.name)
        .to_owned()
}

#[must_use]
pub fn map_interface_language_to_locale(value: &str) -> &'static str {
    find_interface_language(value).map_or("en-US", |language| language.locale)
}

/// Returns ordered interface language display names with the host locale promoted first.
#[must_use]
pub fn interface_language_options() -> Vec<String> {
    let preferred_locale = "en-US";

    let mut languages = INTERFACE_LANGUAGES.iter().collect::<Vec<_>>();
    languages.sort_by_key(|language| language.name.to_lowercase());
    if let Some(index) = languages
        .iter()
        .position(|language| language.locale == preferred_locale)
    {
        let preferred = languages.remove(index);
        languages.insert(0, preferred);
    }

    languages
        .into_iter()
        .map(|language| language.name.to_owned())
        .collect()
}

#[must_use]
pub fn format_cache_size(bytes: Option<f64>) -> String {
    match bytes {
        // Non-finite values can only arrive as overflowed JSON numbers
        // (`1e999` parses to infinity); they describe an unbounded
        // cache, never a literal "inf GB" / "NaN GB" label.
        None => "Infinite".to_owned(),
        Some(bytes) if !bytes.is_finite() => "Infinite".to_owned(),
        Some(bytes) if bytes <= 0.0 => "No Caching".to_owned(),
        Some(bytes) => {
            let gb = bytes / 1024.0 / 1024.0 / 1024.0;
            format!("{gb:.1} GB")
        }
    }
}

/// Formats an [`RgbaColor`] as `#RRGGBBAA`.
#[must_use]
pub fn color_to_hex(color: RgbaColor) -> String {
    format!(
        "#{:02X}{:02X}{:02X}{:02X}",
        color.r, color.g, color.b, color.a
    )
}

#[derive(Clone, Copy)]
struct TorrentProfilePreset {
    label: &'static str,
    bt_download_speed_hard_limit: f64,
    bt_download_speed_soft_limit: f64,
    bt_handshake_timeout: u64,
    bt_max_connections: u64,
    bt_min_peers_for_stable: u64,
    bt_request_timeout: u64,
}

const TORRENT_PROFILE_PRESETS: &[TorrentProfilePreset] = &[
    TorrentProfilePreset {
        label: "Soft",
        bt_download_speed_hard_limit: 1_677_721.6,
        bt_download_speed_soft_limit: 1_677_721.6,
        bt_handshake_timeout: 20_000,
        bt_max_connections: 35,
        bt_min_peers_for_stable: 5,
        bt_request_timeout: 4_000,
    },
    TorrentProfilePreset {
        label: "Default",
        bt_download_speed_hard_limit: 3_670_016.0,
        bt_download_speed_soft_limit: 2_621_440.0,
        bt_handshake_timeout: 20_000,
        bt_max_connections: 55,
        bt_min_peers_for_stable: 5,
        bt_request_timeout: 4_000,
    },
    TorrentProfilePreset {
        label: "Fast",
        bt_download_speed_hard_limit: 39_321_600.0,
        bt_download_speed_soft_limit: 4_194_304.0,
        bt_handshake_timeout: 20_000,
        bt_max_connections: 200,
        bt_min_peers_for_stable: 10,
        bt_request_timeout: 4_000,
    },
    TorrentProfilePreset {
        label: "Ultra Fast",
        bt_download_speed_hard_limit: 78_643_200.0,
        bt_download_speed_soft_limit: 8_388_608.0,
        bt_handshake_timeout: 25_000,
        bt_max_connections: 400,
        bt_min_peers_for_stable: 10,
        bt_request_timeout: 6_000,
    },
];

fn find_torrent_profile_preset(profile: &str) -> Option<&'static TorrentProfilePreset> {
    let normalized = profile.trim().to_ascii_lowercase().replace(' ', "");
    TORRENT_PROFILE_PRESETS
        .iter()
        .find(|preset| preset.label.to_ascii_lowercase().replace(' ', "") == normalized)
}

fn derive_torrent_profile(settings: &server_connector::SettingsPayload) -> &'static str {
    TORRENT_PROFILE_PRESETS
        .iter()
        .find(|preset| {
            (settings.bt_download_speed_hard_limit - preset.bt_download_speed_hard_limit).abs()
                < 1e-6
                && (settings.bt_download_speed_soft_limit - preset.bt_download_speed_soft_limit)
                    .abs()
                    < 1e-6
                && settings.bt_handshake_timeout == preset.bt_handshake_timeout
                && settings.bt_max_connections == preset.bt_max_connections
                && settings.bt_min_peers_for_stable == preset.bt_min_peers_for_stable
                && settings.bt_request_timeout == preset.bt_request_timeout
        })
        .map_or("Custom", |preset| preset.label)
}

fn update_streaming_server_settings(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    update: impl FnOnce(&mut StreamingServerSettings),
) -> bool {
    let Ok(model) = runtime.model() else {
        return false;
    };
    let Loadable::Ready(mut settings) = model.streaming_server.settings.clone() else {
        return false;
    };
    // Upstream drops `UpdateSettings` while a cache-root update is in
    // flight, so reporting acceptance here would start callers polling
    // for a dispatch that never happened. Report busy instead; the
    // same edit is accepted once the root update settles.
    if matches!(
        model.streaming_server.cache_root_update,
        Some(Loadable::Loading)
    ) {
        return false;
    }
    drop(model);
    update(&mut settings);
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::StreamingServer),
        action: Action::StreamingServer(ActionStreamingServer::UpdateSettings(settings)),
    });
    true
}

/// Whether a newer cache-size edit has superseded the attempt waiting
/// for `bytes` to be confirmed. `seen_target` records that this
/// attempt's own dispatch was observed in the model, so a model that
/// has not applied the dispatch yet never counts as superseded.
fn cache_size_attempt_superseded(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    bytes: Option<f64>,
    seen_target: &mut bool,
) -> bool {
    runtime
        .model()
        .is_ok_and(|model| match &model.streaming_server.settings {
            Loadable::Ready(s) if s.cache_size == bytes => {
                *seen_target = true;
                false
            }
            Loadable::Ready(_) => *seen_target,
            _ => false,
        })
}

/// Controller managing user profile settings, streaming server settings, and spatial audio configuration.
#[derive(Clone)]
pub struct SettingsController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    ui: UiHandle,
    config: AppConfig,
    connector: Arc<std::sync::RwLock<Arc<dyn ServerConnector>>>,
    /// Serializes connector read-modify-write cycles so overlapping
    /// field edits cannot both read the old settings and then let the
    /// last full-payload write undo the earlier change.
    connector_write_lock: Arc<tokio::sync::Mutex<()>>,
    playback: Option<Arc<dyn PlaybackSettingsPort>>,
}

impl_opaque_debug!(SettingsController);

/// Read only the last `max_lines` lines of `path`, scanning backward
/// from EOF in chunks instead of loading the whole (potentially large
/// and actively appended) log file into memory.
fn read_last_lines(path: &std::path::Path, max_lines: usize) -> std::io::Result<Vec<String>> {
    use std::io::{Read as _, Seek as _, SeekFrom};

    const CHUNK: u64 = 8192;
    if max_lines == 0 {
        return Ok(Vec::new());
    }
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(Vec::new());
    }

    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut newlines = 0usize;
    let mut end = len;
    while end > 0 {
        let start = end.saturating_sub(CHUNK);
        let mut buf = vec![0u8; usize::try_from(end - start).unwrap_or(0)];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buf)?;
        // `split` yields one more part than there are separators.
        newlines += buf.split(|byte| *byte == b'\n').count() - 1;
        chunks.push(buf);
        end = start;
        // One extra newline covers a trailing newline at EOF, which
        // does not start a new line.
        if newlines > max_lines {
            break;
        }
    }

    chunks.reverse();
    let mut bytes = Vec::new();
    for chunk in chunks {
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().map(ToOwned::to_owned).collect();
    if lines.len() > max_lines {
        lines.drain(..lines.len() - max_lines);
    }
    Ok(lines)
}

fn open_folder(path: &std::path::Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

impl SettingsController {
    /// Creates a new [`SettingsController`] and spawns initial async settings synchronization.
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        config: AppConfig,
        ui: UiHandle,
        playback: Option<Arc<dyn PlaybackSettingsPort>>,
    ) -> (Self, SettingsBootstrapView) {
        let initial_spatial_audio_mode = runtime
            .model()
            .ok()
            .filter(|model| model.ctx.profile.settings.surround_sound)
            .map_or(SpatialAudioMode::Disabled, |_| {
                SpatialAudioMode::SurroundMatrix
            });
        if let Some(bridge) = playback.as_ref() {
            bridge.set_spatial_audio_mode(initial_spatial_audio_mode);
        }

        let server_url = runtime.model().ok().map_or_else(
            || config.server_url.clone(),
            |model| model.ctx.profile.settings.streaming_server_url.to_string(),
        );
        let connector: Arc<std::sync::RwLock<Arc<dyn ServerConnector>>> = Arc::new(
            std::sync::RwLock::new(Arc::new(AppServerConnector::new(server_url))),
        );

        let bootstrap = SettingsBootstrapView {
            interface_language_options: interface_language_options(),
            spatial_audio_mode_label: spatial_audio_mode_label(initial_spatial_audio_mode)
                .to_owned(),
            spatial_audio_status: "Checking spatial audio support…".to_owned(),
            tidb_show_intro: config.tidb_show_intro,
            tidb_show_recap: config.tidb_show_recap,
            tidb_show_credits: config.tidb_show_credits,
            tidb_show_preview: config.tidb_show_preview,
            custom_titlebar: config.custom_titlebar,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            build_version: env!("STREMIO_BUILD_VERSION").to_owned(),
        };

        let controller = Self {
            runtime,
            ui,
            config,
            connector,
            connector_write_lock: Arc::new(tokio::sync::Mutex::new(())),
            playback,
        };
        controller
            .ui
            .emit(UiEvent::SettingsBootstrapped(bootstrap.clone()));
        controller.spawn_initial_sync(initial_spatial_audio_mode);

        (controller, bootstrap)
    }

    fn raw_current_connector(&self) -> Arc<dyn ServerConnector> {
        current_connector_from(&self.connector)
    }

    /// The connector to talk to right now, bound to the profile's
    /// selected streaming server. Login, logout, and profile
    /// switches reset that selection upstream (stremio-core
    /// `settings_for` / auth handling) without touching this
    /// controller's connector, so without rebinding, reads and
    /// writes would silently go to the previously selected server.
    fn current_connector(&self) -> Arc<dyn ServerConnector> {
        self.rebind_connector_to_profile_server();
        self.raw_current_connector()
    }

    /// [`update_connector_settings`] bound to the profile's selected
    /// server: rebinding first ensures the read-modify-write cannot
    /// target a stale endpoint (see [`Self::current_connector`]).
    fn connector_update(
        &self,
        log_msg: String,
        mutate: impl FnOnce(&mut server_connector::SettingsPayload) + Send + 'static,
    ) {
        self.rebind_connector_to_profile_server();
        update_connector_settings(
            Arc::clone(&self.connector),
            self.ui.clone(),
            Arc::clone(&self.connector_write_lock),
            log_msg,
            mutate,
        );
    }

    fn set_connector_url(&self, url: String) {
        set_connector_url_on(&self.connector, url);
    }

    /// Points the connector at the profile's currently selected server
    /// when it targets a different endpoint, so the next write cannot
    /// go to a stale destination. Connectors that cannot report their
    /// URL are left untouched rather than replaced blindly.
    fn rebind_connector_to_profile_server(&self) {
        let selected = match self.runtime.model() {
            Ok(model) => model.ctx.profile.settings.streaming_server_url.to_string(),
            Err(_) => return,
        };
        let stale = self
            .raw_current_connector()
            .server_url()
            .is_some_and(|url| url.trim_end_matches('/') != selected.trim_end_matches('/'));
        if stale {
            self.set_connector_url(selected);
        }
    }

    fn spawn_initial_sync(&self, initial_spatial_audio_mode: SpatialAudioMode) {
        {
            let ui = self.ui.clone();
            let playback = self.playback.clone();
            tokio::spawn(async move {
                let stored = match crate::db::get_setting(SPATIAL_AUDIO_MODE_SETTING).await {
                    Ok(value) => value,
                    Err(error) => {
                        tracing::warn!(%error, "could not load spatial audio preference");
                        None
                    }
                };
                let mode = stored
                    .as_deref()
                    .and_then(spatial_audio_mode_from_value)
                    .unwrap_or(initial_spatial_audio_mode);
                if stored.is_none()
                    && let Err(error) = crate::db::set_setting(
                        SPATIAL_AUDIO_MODE_SETTING,
                        spatial_audio_mode_id(mode),
                    )
                    .await
                {
                    tracing::warn!(%error, "could not initialize spatial audio preference");
                }
                if let Some(bridge) = playback.as_ref() {
                    bridge.set_spatial_audio_mode(mode);
                }
                ui.emit(UiEvent::SpatialAudioSettingsUpdated {
                    mode_label: spatial_audio_mode_label(mode).to_owned(),
                });
            });
        }

        {
            spawn_streaming_server_config_sync_guarded(&self.connector, self.ui.clone());
        }

        {
            let has_api_key = crate::secure_settings::has_tidb_api_key();
            self.ui.emit(UiEvent::TidbSettingsUpdated {
                has_api_key,
                show_intro: self.config.tidb_show_intro,
                show_recap: self.config.tidb_show_recap,
                show_credits: self.config.tidb_show_credits,
                show_preview: self.config.tidb_show_preview,
            });
            emit_video_engine_state(&self.ui, &self.config);
        }
    }

    pub fn apply_cache_settings(&self, val_gb: f32) {
        // Only the negative sentinel (the "Infinite" combo entry) and
        // non-finite input clear the limit; every positive custom size
        // stays a finite cap, however large.
        let bytes = if val_gb < 0.0 || !val_gb.is_finite() {
            None
        } else if val_gb == 0.0 {
            Some(0.0)
        } else {
            Some(f64::from(val_gb) * 1024.0 * 1024.0 * 1024.0)
        };
        let accepted = update_streaming_server_settings(&self.runtime, move |settings| {
            settings.cache_size = bytes;
        });
        if !accepted {
            // Nothing was dispatched (server settings not Ready, or a
            // cache-root update is in flight): keep the last confirmed
            // size on screen and say why.
            self.ui.emit(UiEvent::CoreError(
                "Streaming server is busy or not ready; cache size unchanged. \
                 Try again when the server is online."
                    .to_owned(),
            ));
            return;
        }
        let cache_size_str = format_cache_size(bytes);
        let conn = self.current_connector();
        let connector = Arc::clone(&self.connector);
        let ui = self.ui.clone();
        let runtime = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            // Publish (and log) only once the server confirms the new
            // limit. A failed core POST flips settings to Err; poll the
            // authoritative connector state until it matches, resyncing
            // the confirmed size on failure.
            // Generous: the label is only published on confirmation, and
            // a busy machine must not turn a slow confirm into a failure.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let mut seen_target = false;
            loop {
                let core_failed = runtime
                    .model()
                    .is_ok_and(|model| matches!(model.streaming_server.settings, Loadable::Err(_)));
                // A newer cache-size change owns confirmation now; this
                // attempt was superseded before the server confirmed it.
                // Only once the optimistic target has been observed: the
                // dispatch may not have been applied to the model yet.
                if cache_size_attempt_superseded(&runtime, bytes, &mut seen_target) {
                    return;
                }
                // A server switch replaced the connector: this attempt's
                // confirmation no longer describes the selected server.
                if !Arc::ptr_eq(&conn, &current_connector_from(&connector)) {
                    return;
                }
                if !core_failed
                    && let Ok(settings) = conn.get_settings().await
                    && settings.cache_size == bytes
                {
                    // The GET was in flight while the user may have
                    // edited the size again or switched servers; only
                    // publish when this attempt still owns the edit.
                    if cache_size_attempt_superseded(&runtime, bytes, &mut seen_target)
                        || !Arc::ptr_eq(&conn, &current_connector_from(&connector))
                    {
                        return;
                    }
                    ui.emit(UiEvent::TorrentCacheSize(cache_size_str.clone()));
                    let _ = crate::db::insert_log(
                        "INFO",
                        &format!("Cache size adjusted to: {cache_size_str}"),
                    )
                    .await;
                    return;
                }
                if core_failed || std::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            // Discard the failure too when a newer edit or a server
            // switch owns the outcome now (checked at loop top, but
            // the final GET/sleep may have raced either change).
            if cache_size_attempt_superseded(&runtime, bytes, &mut seen_target)
                || !Arc::ptr_eq(&conn, &current_connector_from(&connector))
            {
                return;
            }
            ui.emit(UiEvent::CoreError(
                "Cache size could not be saved; showing the last saved size. \
                 Try again when the server is ready."
                    .to_owned(),
            ));
            spawn_streaming_server_config_sync_guarded(&connector, ui);
        });
    }

    pub fn change_interface_language(&self, lang: &str) {
        let lang = interface_language_code(lang);
        if lang.is_empty() {
            return;
        }
        // Capture the identity synchronously: the spawned write must
        // apply to the profile the user acted on, not whichever
        // profile happens to be live when the task gets scheduled
        // (interface_language is per-profile upstream).
        let target_uid = self
            .runtime
            .model()
            .ok()
            .and_then(|model| model.ctx.profile.uid());
        let rt = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            let _ = crate::db::set_setting("interface_language", &lang).await;
            let _ =
                crate::db::insert_log("INFO", &format!("Interface language changed to: {lang}"))
                    .await;
            if !rt
                .model()
                .is_ok_and(|model| model.ctx.profile.uid() == target_uid)
            {
                tracing::warn!(
                    "skipping interface language write: profile changed before it landed"
                );
                return;
            }
            // Enforce the initiating UID again inside the retry loop:
            // the check above cannot stop a profile switch landing
            // between it and a later attempt's fresh clone.
            update_profile_settings_for_uid(&rt, Some(&target_uid), |settings| {
                settings.interface_language.clone_from(&lang);
            });
        });
    }

    pub fn change_subtitles_language(&self, lang: &str) {
        let rt = Arc::clone(&self.runtime);
        let lang = language_code(lang);
        let target_uid = self
            .runtime
            .model()
            .ok()
            .and_then(|model| model.ctx.profile.uid());
        tokio::spawn(async move {
            let _ = crate::db::set_setting("subtitles_language", &lang).await;
            let _ =
                crate::db::insert_log("INFO", &format!("Subtitles language changed to: {lang}"))
                    .await;
            if !rt
                .model()
                .is_ok_and(|model| model.ctx.profile.uid() == target_uid)
            {
                tracing::warn!(
                    "skipping subtitles language write: profile changed before it landed"
                );
                return;
            }
            update_profile_settings_for_uid(&rt, Some(&target_uid), |settings| {
                // An empty preference means "unset" upstream (same
                // convention as audio_language), never Some("").
                settings.subtitles_language = (!lang.is_empty()).then(|| lang.clone());
            });
        });
    }

    pub fn change_torrent_profile(&self, profile: &str) {
        let Some(preset) = find_torrent_profile_preset(profile) else {
            return;
        };
        let accepted = update_streaming_server_settings(&self.runtime, move |settings| {
            settings.bt_download_speed_hard_limit = preset.bt_download_speed_hard_limit;
            settings.bt_download_speed_soft_limit = preset.bt_download_speed_soft_limit;
            settings.bt_handshake_timeout = preset.bt_handshake_timeout;
            settings.bt_max_connections = preset.bt_max_connections;
            settings.bt_min_peers_for_stable = preset.bt_min_peers_for_stable;
            settings.bt_request_timeout = preset.bt_request_timeout;
        });
        let runtime = Arc::clone(&self.runtime);
        let connector = Arc::clone(&self.connector);
        let ui = self.ui.clone();
        tokio::spawn(async move {
            let _ = crate::db::insert_log(
                "INFO",
                &format!("Torrent connections profile set to: {}", preset.label),
            )
            .await;
            // The profile label is derived from the connector config
            // snapshot, so refresh it once the core dispatch settles:
            // wait until the model shows all six preset fields (or the
            // dispatch failed / timed out), then project the
            // authoritative snapshot, which updates `torrentProfile`.
            if accepted {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                loop {
                    let settled =
                        runtime
                            .model()
                            .is_ok_and(|model| match &model.streaming_server.settings {
                                Loadable::Ready(settings) => {
                                    (settings.bt_download_speed_hard_limit
                                        - preset.bt_download_speed_hard_limit)
                                        .abs()
                                        < 1e-6
                                        && (settings.bt_download_speed_soft_limit
                                            - preset.bt_download_speed_soft_limit)
                                            .abs()
                                            < 1e-6
                                        && settings.bt_handshake_timeout
                                            == preset.bt_handshake_timeout
                                        && settings.bt_max_connections == preset.bt_max_connections
                                        && settings.bt_min_peers_for_stable
                                            == preset.bt_min_peers_for_stable
                                        && settings.bt_request_timeout == preset.bt_request_timeout
                                }
                                Loadable::Err(_) => true,
                                Loadable::Loading => false,
                            });
                    if settled || std::time::Instant::now() >= deadline {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
            }
            spawn_streaming_server_config_sync_guarded(&connector, ui);
        });
    }

    pub fn clear_search_history(&self) {
        let rt = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            let _ = crate::db::insert_log("INFO", "Search history cleared.").await;
            rt.dispatch(RuntimeAction {
                field: None,
                action: Action::Ctx(ActionCtx::ClearSearchHistory),
            });
        });
    }

    pub fn shutdown_server(&self) {
        tracing::info!("Closing the app and streaming server...");
        self.ui.quit();
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_hardware_acceleration(&self, enabled: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.hardware_decoding = enabled;
        });
    }

    pub fn export_data(&self) {
        let authenticated = self
            .runtime
            .model()
            .is_ok_and(|model| model.ctx.profile.auth.is_some());
        if !authenticated {
            self.ui.emit(UiEvent::DataExportSynced(DataExportSyncView {
                loading: false,
                state: Some(1),
                detail: Some(String::new()),
            }));
            return;
        }
        self.ui.emit(UiEvent::DataExportSynced(DataExportSyncView {
            loading: true,
            state: Some(2),
            detail: Some(String::new()),
        }));
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::DataExport),
            action: Action::Load(ActionLoad::DataExport),
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_binge_watching(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| settings.binge_watching = value);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_discord_rpc_enabled(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.discord_rpc_enabled = value;
        });
    }

    pub fn change_tidb_api_key(&self, value: &str) {
        if value == "••••••••••••" {
            return;
        }
        let value = value.to_owned();
        let ui = self.ui.clone();
        tokio::spawn(async move {
            if let Err(error) = crate::secure_settings::set_tidb_api_key(&value).await {
                tracing::warn!(error = %error, "failed to save TheIntroDB API key credential");
                ui.emit(UiEvent::ErrorMessage(error.to_string()));
                return;
            }
            let cfg = crate::config::load_config();
            ui.emit(UiEvent::TidbSettingsUpdated {
                has_api_key: !value.trim().is_empty(),
                show_intro: cfg.tidb_show_intro,
                show_recap: cfg.tidb_show_recap,
                show_credits: cfg.tidb_show_credits,
                show_preview: cfg.tidb_show_preview,
            });
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_custom_titlebar(&self, value: bool) {
        let mut cfg = crate::config::load_config();
        cfg.custom_titlebar = value;
        crate::config::save_config(&cfg);
    }

    pub fn change_video_renderer(&self, renderer: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_video_renderer(renderer).clone_into(&mut cfg.video_renderer);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_hwdec_override(&self, hwdec: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_hwdec_override(hwdec).clone_into(&mut cfg.hwdec_override);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_display_resample_sync(&self, enabled: bool) {
        let mut cfg = crate::config::load_config();
        cfg.display_resample_sync = enabled;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_interpolation_mode(&self, mode: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_interpolation_mode(mode).clone_into(&mut cfg.interpolation_mode);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_motion_strength(&self, strength: f32) {
        let mut cfg = crate::config::load_config();
        cfg.motion_strength = crate::config::normalize_motion_strength(strength);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_dv_p7_el_fallback(&self, enabled: bool) {
        let mut cfg = crate::config::load_config();
        cfg.dv_p7_el_fallback = enabled;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_tone_mapping(&self, mode: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_tone_mapping(mode).clone_into(&mut cfg.tone_mapping);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_target_peak(&self, peak: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_target_peak(peak).clone_into(&mut cfg.target_peak);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_deband_preset(&self, preset: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_deband_preset(preset).clone_into(&mut cfg.deband_preset);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_deinterlace_mode(&self, mode: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_deinterlace_mode(mode).clone_into(&mut cfg.deinterlace_mode);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_scaling_profile(&self, profile: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_scaling_profile(profile).clone_into(&mut cfg.scaling_profile);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_audio_device(&self, device_id: &str) {
        let mut cfg = crate::config::load_config();
        cfg.audio_device = crate::config::normalize_audio_device(device_id);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_audio_passthrough_enabled(&self, enabled: bool) {
        let mut cfg = crate::config::load_config();
        cfg.audio_passthrough_enabled = enabled;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_audio_passthrough_codecs(&self, codecs: &[String]) {
        let mut cfg = crate::config::load_config();
        cfg.audio_passthrough_codecs = crate::config::normalize_audio_passthrough_codecs(codecs);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_audio_channels(&self, channels: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_audio_channels(channels).clone_into(&mut cfg.audio_channels);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_audio_normalize_downmix(&self, enabled: bool) {
        let mut cfg = crate::config::load_config();
        cfg.audio_normalize_downmix = enabled;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_audio_loudness_preset(&self, preset: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_audio_loudness_preset(preset)
            .clone_into(&mut cfg.audio_loudness_preset);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_volume_max(&self, volume_max: u16) {
        let mut cfg = crate::config::load_config();
        cfg.volume_max = crate::config::normalize_volume_max(volume_max);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_audio_pitch_correction(&self, enabled: bool) {
        let mut cfg = crate::config::load_config();
        cfg.audio_pitch_correction = enabled;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_sub_ass_override(&self, mode: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_sub_ass_override(mode).clone_into(&mut cfg.sub_ass_override);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_secondary_sub_scale(&self, scale: f32) {
        let mut cfg = crate::config::load_config();
        cfg.secondary_sub_scale = crate::config::normalize_secondary_sub_scale(scale);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_secondary_sub_pos(&self, pos: u8) {
        let mut cfg = crate::config::load_config();
        cfg.secondary_sub_pos = crate::config::normalize_secondary_sub_pos(pos);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_sub_hdr_peak(&self, peak: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_sub_hdr_peak(peak).clone_into(&mut cfg.sub_hdr_peak);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_sub_fix_timing(&self, enabled: bool) {
        let mut cfg = crate::config::load_config();
        cfg.sub_fix_timing = enabled;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_cache_preset(&self, preset: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_cache_preset(preset).clone_into(&mut cfg.cache_preset);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_seek_precision(&self, mode: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_seek_precision(mode).clone_into(&mut cfg.seek_precision);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_screenshot_format(&self, format: &str) {
        let mut cfg = crate::config::load_config();
        crate::config::normalize_screenshot_format(format).clone_into(&mut cfg.screenshot_format);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    pub fn change_custom_shader_paths(&self, paths: &[String]) {
        let mut cfg = crate::config::load_config();
        cfg.custom_shader_paths = crate::config::normalize_custom_shader_paths(paths);
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
    }

    /// Validates, persists, and emits advanced mpv options, returning redacted rejection reasons.
    pub fn change_advanced_mpv_options(&self, options: &[String]) -> Vec<String> {
        let (accepted, rejected) = crate::config::validate_advanced_mpv_options_text(options);
        let mut cfg = crate::config::load_config();
        cfg.advanced_mpv_options = accepted;
        crate::config::save_config(&cfg);
        emit_video_engine_state(&self.ui, &cfg);
        rejected
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_tidb_show_intro(&self, value: bool) {
        let mut cfg = crate::config::load_config();
        cfg.tidb_show_intro = value;
        crate::config::save_config(&cfg);
        emit_tidb_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_tidb_show_recap(&self, value: bool) {
        let mut cfg = crate::config::load_config();
        cfg.tidb_show_recap = value;
        crate::config::save_config(&cfg);
        emit_tidb_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_tidb_show_credits(&self, value: bool) {
        let mut cfg = crate::config::load_config();
        cfg.tidb_show_credits = value;
        crate::config::save_config(&cfg);
        emit_tidb_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_tidb_show_preview(&self, value: bool) {
        let mut cfg = crate::config::load_config();
        cfg.tidb_show_preview = value;
        crate::config::save_config(&cfg);
        emit_tidb_state(&self.ui, &cfg);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_hide_spoilers(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| settings.hide_spoilers = value);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_gamepad_support(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| settings.gamepad_support = value);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_play_in_background(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.play_in_background = value;
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_subtitles_auto_select(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.subtitles_auto_select = value;
        });
    }

    pub fn change_subtitles_font(&self, value: &str) {
        let value = value.trim().to_owned();
        if !value.is_empty() {
            update_profile_settings(&self.runtime, |settings| {
                settings.subtitles_font.clone_from(&value);
            });
        }
    }

    pub fn change_subtitles_size(&self, value: &str) {
        if let Ok(value) = value.trim().parse::<u8>() {
            let value = value.clamp(50, 200);
            update_profile_settings(&self.runtime, |settings| settings.subtitles_size = value);
        }
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_subtitles_bold(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| settings.subtitles_bold = value);
    }

    pub fn change_subtitles_offset(&self, value: &str) {
        if let Ok(value) = value.trim().parse::<u8>() {
            let value = value.min(100);
            update_profile_settings(&self.runtime, |settings| settings.subtitles_offset = value);
        }
    }

    pub fn change_seek_duration(&self, value: &str) {
        if let Ok(seconds) = value.trim().parse::<u32>() {
            let milliseconds = seconds.clamp(1, 120).saturating_mul(1_000);
            update_profile_settings(&self.runtime, |settings| {
                settings.seek_time_duration = milliseconds;
            });
        }
    }

    pub fn change_seek_short_duration(&self, value: &str) {
        if let Ok(seconds) = value.trim().parse::<u32>() {
            let milliseconds = seconds.clamp(1, 120).saturating_mul(1_000);
            update_profile_settings(&self.runtime, |settings| {
                settings.seek_short_time_duration = milliseconds;
            });
        }
    }

    pub fn change_next_video_popup_duration(&self, value: &str) {
        if let Ok(seconds) = value.trim().parse::<u32>() {
            let milliseconds = seconds.min(300).saturating_mul(1_000);
            update_profile_settings(&self.runtime, |settings| {
                settings.next_video_notification_duration = milliseconds;
            });
        }
    }

    pub fn change_external_player(&self, value: &str) {
        let value = value.trim().to_owned();
        update_profile_settings(&self.runtime, |settings| {
            settings.player_type = (!value.is_empty()
                && !value.eq_ignore_ascii_case("built-in player"))
            .then(|| value.clone());
        });
    }

    pub fn change_audio_language(&self, value: &str) {
        let value = value.trim().to_owned();
        update_profile_settings(&self.runtime, |settings| {
            settings.audio_language = (!value.is_empty()).then(|| language_code(&value));
        });
    }

    pub fn change_spatial_audio_mode(&self, value: &str) {
        let Some(mode) = spatial_audio_mode_from_value(value) else {
            return;
        };
        update_profile_settings(&self.runtime, |settings| {
            settings.surround_sound = mode == SpatialAudioMode::SurroundMatrix;
        });
        if let Some(bridge) = self.playback.as_ref() {
            bridge.set_spatial_audio_mode(mode);
        }
        self.ui.emit(UiEvent::SpatialAudioStatus(
            "Applying spatial audio mode…".to_owned(),
        ));
        tokio::spawn(async move {
            if let Err(error) =
                crate::db::set_setting(SPATIAL_AUDIO_MODE_SETTING, spatial_audio_mode_id(mode))
                    .await
            {
                tracing::warn!(%error, "could not persist spatial audio preference");
            }
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_ass_subtitles_styling(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.ass_subtitles_styling = value;
        });
    }

    pub fn change_subtitles_text_color(&self, color: RgbaColor) {
        update_profile_settings(&self.runtime, |settings| {
            settings.subtitles_text_color = color_to_hex(color);
        });
    }

    pub fn change_subtitles_background_color(&self, color: RgbaColor) {
        update_profile_settings(&self.runtime, |settings| {
            settings.subtitles_background_color = color_to_hex(color);
        });
    }

    pub fn change_subtitles_outline_color(&self, color: RgbaColor) {
        update_profile_settings(&self.runtime, |settings| {
            settings.subtitles_outline_color = color_to_hex(color);
        });
    }

    pub fn toggle_trakt(&self) {
        let trakt_state = self.runtime.model().ok().and_then(|model| {
            let user_id = model.ctx.profile.auth.as_ref()?.user.id.0.clone();
            Some((model.ctx.profile.has_trakt::<DesktopEnv>(), user_id))
        });
        let Some((has_trakt, user_id)) = trakt_state else {
            return;
        };
        if has_trakt {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::LogoutTrakt),
            });
        } else if let Err(error) = open::that(format!("https://www.strem.io/trakt/auth/{user_id}"))
        {
            tracing::warn!(%error, "failed to open Trakt authentication");
        }
    }

    pub fn add_streaming_server_url(&self, value: &str) {
        // Mirror `select_streaming_server_url`: upstream
        // `UpdateSettings` rejects non-http(s) server URLs, so adding
        // one to the bucket would only leave an unusable entry the
        // picker can offer but never select. Reject it here, loudly.
        let url = match url::Url::parse(value.trim()) {
            Ok(url) if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() => url,
            _ => {
                self.ui.emit(UiEvent::CoreError(
                    "Invalid streaming server URL: must use http or https".to_owned(),
                ));
                return;
            }
        };
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::AddServerUrl(url)),
        });
    }

    pub fn select_streaming_server_url(&self, value: &str) {
        let Ok(url) = url::Url::parse(value.trim()) else {
            self.ui.emit(UiEvent::CoreError(
                "Invalid streaming server URL".to_owned(),
            ));
            return;
        };
        if !matches!(url.scheme(), "http" | "https") {
            self.ui.emit(UiEvent::CoreError(
                "Invalid streaming server URL: must use http or https".to_owned(),
            ));
            return;
        }
        let url_str = url.to_string();
        update_profile_settings(&self.runtime, |settings| {
            settings.streaming_server_url.clone_from(&url);
        });
        self.set_connector_url(url_str);
        spawn_streaming_server_config_sync_guarded(&self.connector, self.ui.clone());
    }

    pub fn reload_streaming_server(&self) {
        if let Ok(model) = self.runtime.model() {
            let selected = model.ctx.profile.settings.streaming_server_url.to_string();
            drop(model);
            self.set_connector_url(selected);
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::StreamingServer),
            action: Action::StreamingServer(ActionStreamingServer::Reload),
        });
        spawn_streaming_server_config_sync_guarded(&self.connector, self.ui.clone());
    }

    pub fn delete_streaming_server_url(&self, value: &str) {
        let Ok(url) = url::Url::parse(value.trim()) else {
            self.ui.emit(UiEvent::CoreError(
                "Invalid streaming server URL".to_owned(),
            ));
            return;
        };
        let deleted = url.to_string();
        // Only deleting the actively selected URL changes the
        // endpoint. Deleting an unused URL must leave the active
        // connector (and any in-flight confirmation guarding on
        // its identity) untouched.
        let was_selected = self.runtime.model().is_ok_and(|model| {
            model.ctx.profile.settings.streaming_server_url.to_string() == deleted
        });
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::DeleteServerUrl(url)),
        });
        if !was_selected {
            return;
        }
        // Deleting the selected URL restores the default selection
        // asynchronously; rebind the connector once the live
        // selection no longer points at the deleted server, so
        // later writes cannot keep targeting it.
        let runtime = Arc::clone(&self.runtime);
        let connector = Arc::clone(&self.connector);
        let ui = self.ui.clone();
        tokio::spawn(async move {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if let Ok(model) = runtime.model() {
                    let selected = model.ctx.profile.settings.streaming_server_url.to_string();
                    if selected != deleted {
                        set_connector_url_on(&connector, selected);
                        spawn_streaming_server_config_sync_guarded(&connector, ui);
                        return;
                    }
                }
                if std::time::Instant::now() >= deadline {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        });
    }

    pub fn change_cache_root(&self, value: &str) {
        let trimmed = value.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        // Control characters (embedded newlines/tabs from a careless
        // paste) can never be a real directory path here; sending one
        // to the server would persist a corrupt cache root.
        if trimmed.chars().any(char::is_control) {
            self.ui.emit(UiEvent::CoreError(
                "Invalid cache directory: contains control characters".to_owned(),
            ));
            return;
        }
        let Ok(model) = self.runtime.model() else {
            return;
        };
        let transport_url = model.ctx.profile.settings.streaming_server_url.clone();
        drop(model);
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::StreamingServer),
            action: Action::StreamingServer(ActionStreamingServer::UpdateCacheRoot {
                transport_url,
                cache_root: trimmed.clone(),
            }),
        });
        let connector = Arc::clone(&self.connector);
        let ui = self.ui.clone();
        let runtime = Arc::clone(&self.runtime);
        tokio::spawn(async move {
            // Wait for the core cache-root POST to settle before
            // refreshing: an immediate GET can return the old root and
            // briefly (or permanently) overwrite the confirmed value.
            // The deadline only bounds waiting for the core to accept
            // the request; once the update is in flight, keep waiting
            // for its terminal result so a slow-but-successful POST
            // still reconciles instead of being reported as failed.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let outcome = runtime
                    .model()
                    .ok()
                    .map(|model| model.streaming_server.cache_root_update.clone());
                let in_flight = matches!(outcome, Some(Some(Loadable::Loading)));
                match outcome {
                    Some(Some(Loadable::Ready(root))) if root == trimmed => {
                        let _ = crate::db::insert_log(
                            "INFO",
                            &format!("Streaming cache directory changed to: {trimmed}"),
                        )
                        .await;
                        spawn_streaming_server_config_sync_guarded(&connector, ui);
                        return;
                    }
                    // A newer cache-root change superseded this one; its
                    // own completion flow will refresh the display.
                    Some(Some(Loadable::Ready(_))) => return,
                    Some(Some(Loadable::Err(_))) => break,
                    _ if !in_flight && std::time::Instant::now() >= deadline => break,
                    _ => {}
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            tracing::warn!(cache_root = %core_env::path_for_log(std::path::Path::new(trimmed.as_str())), "streaming cache directory change did not confirm");
            ui.emit(UiEvent::CoreError(
                "Streaming cache directory could not be changed; \
                 showing the last saved directory."
                    .to_owned(),
            ));
            // Resync so the display returns to the confirmed root.
            spawn_streaming_server_config_sync_guarded(&connector, ui);
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_esc_exit_fullscreen(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.esc_exit_fullscreen = value;
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_board_spotlight_enabled(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.board_spotlight.enabled = value;
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_board_spotlight_show_catalog_rows(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| {
            settings.board_spotlight.show_catalog_rows = value;
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "mirrors upstream BoardCatalogs Selected::all"
    )]
    pub fn load_board_catalogs(&self, load_all: bool) {
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::BoardCatalogs),
            action: Action::Load(ActionLoad::BoardCatalogs(
                stremio_core::models::board_catalogs::Selected { all: load_all },
            )),
        });
    }

    pub fn unload_board_catalogs(&self) {
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::BoardCatalogs),
            action: Action::Unload,
        });
    }

    pub fn toggle_board_spotlight_catalog(
        &self,
        addon_base: &str,
        catalog_type: &str,
        catalog_id: &str,
    ) {
        let Ok(model) = self.runtime.model() else {
            return;
        };
        let plan_requests = board_plan(&model.ctx.profile, &model.ctx.content_settings)
            .into_iter()
            .map(|(_, _, request)| request)
            .collect::<Vec<_>>();
        let Some(target_request) = plan_requests
            .iter()
            .find(|request| {
                request.base.as_str() == addon_base
                    && request.path.r#type == catalog_type
                    && request.path.id == catalog_id
            })
            .cloned()
        else {
            return;
        };

        let mut settings = model.ctx.profile.settings.clone();
        let in_plan_picks_count = settings
            .board_spotlight
            .catalogs
            .iter()
            .filter(|catalog| plan_requests.contains(catalog))
            .count();

        let mut next_catalogs = if in_plan_picks_count == 0 {
            let plan = board_plan(&model.ctx.profile, &model.ctx.content_settings);
            default_spotlight_requests(&plan)
        } else {
            settings.board_spotlight.catalogs.clone()
        };
        drop(model);

        if let Some(pos) = next_catalogs.iter().position(|req| *req == target_request) {
            // The final selected catalog cannot be toggled off: an empty
            // picks list means "use defaults", so removing it here would
            // silently restore the defaults instead. Reset to default is
            // the explicit way back.
            if next_catalogs.len() <= 1 {
                return;
            }
            next_catalogs.remove(pos);
        } else {
            let active_count = next_catalogs
                .iter()
                .filter(|catalog| plan_requests.contains(catalog))
                .count();
            if active_count >= SPOTLIGHT_CATALOGS_COUNT {
                return;
            }
            next_catalogs.push(target_request);
        }

        settings.board_spotlight.catalogs = next_catalogs;
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
        });
    }

    pub fn reset_board_spotlight_catalogs(&self) {
        update_profile_settings(&self.runtime, |settings| {
            settings.board_spotlight.catalogs.clear();
        });
    }

    pub fn change_interface_scale(&self, value: u8) {
        // Only the scale steps the UI offers are valid; anything else
        // (0 would make the interface vanish, 255 unreadable) falls
        // back to 100, mirroring the Qt controller's normalization.
        // `build_sync` still projects whatever a synced profile
        // carries, so profiles written by other clients are shown
        // faithfully — only writes made here are sanitized.
        let value = match value {
            75 | 100 | 125 | 150 | 175 => value,
            _ => 100,
        };
        update_profile_settings(&self.runtime, move |settings| {
            settings.interface_scale = value;
        });
    }

    pub fn subscribe_calendar(&self) {
        let user_id = self
            .runtime
            .model()
            .ok()
            .and_then(|model| {
                model
                    .ctx
                    .profile
                    .auth
                    .as_ref()
                    .map(|auth| auth.user.id.0.clone())
            })
            .filter(|id| !id.is_empty());
        let Some(user_id) = user_id else {
            return;
        };
        if let Err(error) = open::that(format!("https://www.strem.io/calendar/{user_id}.ics")) {
            tracing::warn!(%error, "failed to open calendar subscription URL");
        }
    }

    pub fn copy_remote_url(&self, value: &str) {
        if let Err(error) =
            arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(value.to_owned()))
        {
            tracing::warn!(%error, "failed to copy remote access URL");
        }
    }

    pub fn change_streaming_https_endpoint(&self, value: &str) {
        let value = value.trim().to_owned();
        let accepted = update_streaming_server_settings(&self.runtime, |settings| {
            settings.remote_https =
                (!value.is_empty() && !value.eq_ignore_ascii_case("disabled")).then_some(value);
        });
        if !accepted {
            self.emit_streaming_settings_not_ready();
        }
    }

    pub fn change_streaming_transcode_profile(&self, value: &str) {
        let value = value.trim().to_owned();
        let accepted = update_streaming_server_settings(&self.runtime, |settings| {
            settings.transcode_profile =
                (!value.is_empty() && !value.eq_ignore_ascii_case("disabled")).then_some(value);
        });
        if !accepted {
            self.emit_streaming_settings_not_ready();
        }
    }

    /// Reports a dropped streaming-server edit (settings not Ready,
    /// or a cache-root update in flight) instead of letting the UI
    /// keep showing a value that was never dispatched.
    fn emit_streaming_settings_not_ready(&self) {
        self.ui.emit(UiEvent::CoreError(
            "Streaming server is busy or not ready; setting unchanged. \
             Try again when the server is online."
                .to_owned(),
        ));
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_pause_on_minimize(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| settings.pause_on_minimize = value);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_quit_on_close(&self, value: bool) {
        update_profile_settings(&self.runtime, |settings| settings.quit_on_close = value);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_seeding_enabled(&self, enabled: bool) {
        self.connector_update(
            format!("Torrent seeding changed to: {enabled}"),
            move |settings| settings.seeding_enabled = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_dht_enabled(&self, enabled: bool) {
        self.connector_update(
            format!("DHT network changed to: {enabled}"),
            move |settings| settings.bt_enable_dht = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_pex_enabled(&self, enabled: bool) {
        self.connector_update(
            format!("PEX network changed to: {enabled}"),
            move |settings| settings.bt_enable_pex = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_lsd_enabled(&self, enabled: bool) {
        self.connector_update(
            format!("LSD network changed to: {enabled}"),
            move |settings| settings.bt_enable_lsd = enabled,
        );
    }

    pub fn refresh_logs(&self) {
        let conn = self.current_connector();
        let ui = self.ui.clone();
        tokio::spawn(async move {
            let mut logs_combined = String::new();

            if let Ok(db_logs) = crate::db::get_logs(100).await {
                logs_combined.push_str("--- Local Application Logs (Turso DB) ---\n");
                for line in db_logs.iter().rev() {
                    logs_combined.push_str(line);
                    logs_combined.push('\n');
                }
                logs_combined.push('\n');
            }

            // The application log itself (the file this process writes):
            // last 200 lines only, read backward from EOF on a blocking
            // task (never the whole file on the async worker), best
            // effort while the writer appends.
            let app_log = crate::paths::try_get().map(|paths| paths.logs().join("stremio.log"));
            let app_lines = match app_log {
                Some(path) => tokio::task::spawn_blocking(move || read_last_lines(&path, 200))
                    .await
                    .ok()
                    .and_then(Result::ok),
                None => None,
            };
            if let Some(lines) = app_lines {
                logs_combined.push_str("--- Application Log (stremio.log) ---\n");
                for line in &lines {
                    logs_combined.push_str(line);
                    logs_combined.push('\n');
                }
                logs_combined.push('\n');
            } else {
                logs_combined.push_str("--- Application Log (stremio.log) ---\n");
                logs_combined.push_str("Application log file is not available yet.\n\n");
            }

            match conn.get_current_log().await {
                Ok(tail) if !tail.content.trim().is_empty() => {
                    logs_combined.push_str("--- Streaming Server Engine Logs ---\n");
                    logs_combined.push_str(&tail.content);
                }
                Ok(_) => {
                    logs_combined.push_str(
                        "--- Streaming Server Engine Logs ---\nNo engine logs available. \
                         In the embedded desktop app, server and engine logs are part of the \
                         application log above.\n",
                    );
                }
                Err(_) => {
                    logs_combined.push_str(
                        "--- Streaming Server Engine Logs ---\nFailed to retrieve engine logs.",
                    );
                }
            }

            ui.emit(UiEvent::StreamingLogsText(logs_combined));
        });
    }

    pub fn open_logs_folder(&self) {
        let conn = self.current_connector();
        // The desktop app's own log lives in the client logs dir; the
        // server dir is separate and empty in embedded mode, so open the
        // client dir first, then the server dir when it reports one.
        if let Some(paths) = crate::paths::try_get() {
            open_folder(paths.logs());
        }
        tokio::spawn(async move {
            if let Ok(logs) = conn.get_logs().await
                && !logs.log_dir.is_empty()
            {
                open_folder(std::path::Path::new(&logs.log_dir));
            }
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_proxy_streams_enabled(&self, enabled: bool) {
        let accepted = update_streaming_server_settings(&self.runtime, move |settings| {
            settings.proxy_streams_enabled = enabled;
        });
        if !accepted {
            self.emit_streaming_settings_not_ready();
            return;
        }
        tokio::spawn(async move {
            let _ = crate::db::insert_log("INFO", &format!("Proxy streams changed to: {enabled}"))
                .await;
        });
    }

    pub fn change_bt_encryption_mode(&self, mode: &str) {
        let canonical = encryption_mode_canonical(mode).to_owned();
        self.connector_update(
            format!("BitTorrent encryption mode changed to: {canonical}"),
            move |settings| settings.bt_encryption_mode = canonical,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_anonymous_mode(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent anonymous mode changed to: {enabled}"),
            move |settings| settings.bt_anonymous_mode = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_allow_multiple_connections_per_ip(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent multiple connections per IP changed to: {enabled}"),
            move |settings| settings.bt_allow_multiple_connections_per_ip = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_validate_https_trackers(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent validate HTTPS trackers changed to: {enabled}"),
            move |settings| settings.bt_validate_https_trackers = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_ssrf_mitigation(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent SSRF mitigation changed to: {enabled}"),
            move |settings| settings.bt_ssrf_mitigation = enabled,
        );
    }

    pub fn change_bt_proxy_type(&self, proxy_type: &str) {
        let canonical = proxy_type_canonical(proxy_type).to_owned();
        self.connector_update(
            format!("BitTorrent proxy type changed to: {canonical}"),
            move |settings| settings.bt_proxy_type = canonical,
        );
    }

    pub fn change_bt_proxy_host(&self, host: &str) {
        let host = host.trim().to_owned();
        self.connector_update(
            "BitTorrent proxy host updated".to_owned(),
            move |settings| settings.bt_proxy_host = host,
        );
    }

    pub fn change_bt_proxy_port(&self, port: u16) {
        self.connector_update(
            format!("BitTorrent proxy port changed to: {port}"),
            move |settings| settings.bt_proxy_port = port,
        );
    }

    pub fn change_bt_proxy_username(&self, username: &str) {
        let username = username.trim().to_owned();
        self.connector_update(
            "BitTorrent proxy username updated".to_owned(),
            move |settings| settings.bt_proxy_username = username,
        );
    }

    pub fn change_bt_proxy_password(&self, password: &str) {
        let password = password.to_owned();
        self.connector_update(
            "BitTorrent proxy password updated".to_owned(),
            move |settings| settings.bt_proxy_password = password,
        );
    }

    /// Saves proxy host and port in a single settings write, so the two
    /// fields cannot race as separate read-modify-write cycles.
    pub fn change_bt_proxy_host_port(&self, host: &str, port: u16) {
        let host = host.trim().to_owned();
        self.connector_update(
            "BitTorrent proxy host and port updated".to_owned(),
            move |settings| {
                settings.bt_proxy_host = host;
                settings.bt_proxy_port = port;
            },
        );
    }

    /// Saves proxy credentials in a single settings write for the same
    /// reason as [`Self::change_bt_proxy_host_port`].
    pub fn change_bt_proxy_credentials(&self, username: &str, password: &str) {
        // Bind the destination from the selected profile server first:
        // credentials must never be sent to wherever a stale connector
        // happens to point, and select/reload/delete rebinding cannot
        // be relied on to have run.
        self.rebind_connector_to_profile_server();
        let username = username.trim().to_owned();
        let password = password.to_owned();
        self.connector_update(
            "BitTorrent proxy credentials updated".to_owned(),
            move |settings| {
                settings.bt_proxy_username = username;
                settings.bt_proxy_password = password;
            },
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_hostnames(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent proxy hostnames changed to: {enabled}"),
            move |settings| settings.bt_proxy_hostnames = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_peer_connections(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent proxy peer connections changed to: {enabled}"),
            move |settings| settings.bt_proxy_peer_connections = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_tracker_connections(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent proxy tracker connections changed to: {enabled}"),
            move |settings| settings.bt_proxy_tracker_connections = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_send_host_in_connect(&self, enabled: bool) {
        self.connector_update(
            format!("BitTorrent proxy send host in CONNECT changed to: {enabled}"),
            move |settings| settings.bt_proxy_send_host_in_connect = enabled,
        );
    }
}

fn emit_tidb_state(ui: &UiHandle, cfg: &AppConfig) {
    let has_api_key = crate::secure_settings::has_tidb_api_key();
    ui.emit(UiEvent::TidbSettingsUpdated {
        has_api_key,
        show_intro: cfg.tidb_show_intro,
        show_recap: cfg.tidb_show_recap,
        show_credits: cfg.tidb_show_credits,
        show_preview: cfg.tidb_show_preview,
    });
}

fn emit_video_engine_state(ui: &UiHandle, cfg: &AppConfig) {
    ui.emit(UiEvent::VideoEngineSettingsUpdated(
        crate::ui::VideoEngineSettingsView {
            video_renderer: crate::config::normalize_video_renderer(&cfg.video_renderer).to_owned(),
            hwdec_override: crate::config::normalize_hwdec_override(&cfg.hwdec_override).to_owned(),
            display_resample_sync: cfg.display_resample_sync,
            interpolation_mode: crate::config::normalize_interpolation_mode(
                &cfg.interpolation_mode,
            )
            .to_owned(),
            motion_strength: crate::config::normalize_motion_strength(cfg.motion_strength),
            dv_p7_el_fallback: cfg.dv_p7_el_fallback,
            tone_mapping: crate::config::normalize_tone_mapping(&cfg.tone_mapping).to_owned(),
            target_peak: crate::config::normalize_target_peak(&cfg.target_peak).to_owned(),
            deband_preset: crate::config::normalize_deband_preset(&cfg.deband_preset).to_owned(),
            deinterlace_mode: crate::config::normalize_deinterlace_mode(&cfg.deinterlace_mode)
                .to_owned(),
            scaling_profile: crate::config::normalize_scaling_profile(&cfg.scaling_profile)
                .to_owned(),
            audio_device: crate::config::normalize_audio_device(&cfg.audio_device),
            audio_passthrough_enabled: cfg.audio_passthrough_enabled,
            audio_passthrough_codecs: crate::config::normalize_audio_passthrough_codecs(
                &cfg.audio_passthrough_codecs,
            ),
            audio_channels: crate::config::normalize_audio_channels(&cfg.audio_channels).to_owned(),
            audio_normalize_downmix: cfg.audio_normalize_downmix,
            audio_loudness_preset: crate::config::normalize_audio_loudness_preset(
                &cfg.audio_loudness_preset,
            )
            .to_owned(),
            volume_max: crate::config::normalize_volume_max(cfg.volume_max),
            audio_pitch_correction: cfg.audio_pitch_correction,
            sub_ass_override: crate::config::normalize_sub_ass_override(&cfg.sub_ass_override)
                .to_owned(),
            secondary_sub_scale: crate::config::normalize_secondary_sub_scale(
                cfg.secondary_sub_scale,
            ),
            secondary_sub_pos: crate::config::normalize_secondary_sub_pos(cfg.secondary_sub_pos),
            sub_hdr_peak: crate::config::normalize_sub_hdr_peak(&cfg.sub_hdr_peak).to_owned(),
            sub_fix_timing: cfg.sub_fix_timing,
            cache_preset: crate::config::normalize_cache_preset(&cfg.cache_preset).to_owned(),
            seek_precision: crate::config::normalize_seek_precision(&cfg.seek_precision).to_owned(),
            screenshot_format: crate::config::normalize_screenshot_format(&cfg.screenshot_format)
                .to_owned(),
            custom_shader_paths: crate::config::normalize_custom_shader_paths(
                &cfg.custom_shader_paths,
            ),
            advanced_mpv_options: crate::config::sanitize_advanced_mpv_options(
                &cfg.advanced_mpv_options,
            ),
        },
    ));
}

fn current_connector_from(
    connector: &Arc<std::sync::RwLock<Arc<dyn ServerConnector>>>,
) -> Arc<dyn ServerConnector> {
    Arc::clone(
        &connector
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

fn set_connector_url_on(connector: &Arc<std::sync::RwLock<Arc<dyn ServerConnector>>>, url: String) {
    let mut guard = connector
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = Arc::new(AppServerConnector::new(url));
}

/// Drops the snapshot
/// if the connector was replaced (a different server selected) while
/// the request was in flight, so a late response from the previous
/// server cannot overwrite the selected server's displayed settings.
fn spawn_streaming_server_config_sync_guarded(
    connector: &Arc<std::sync::RwLock<Arc<dyn ServerConnector>>>,
    ui: UiHandle,
) {
    let conn = current_connector_from(connector);
    let connector = Arc::clone(connector);
    tokio::spawn(async move {
        if let Ok(snapshot) = conn.get_settings_snapshot().await
            && Arc::ptr_eq(&conn, &current_connector_from(&connector))
        {
            emit_streaming_server_config(&ui, snapshot);
        }
    });
}

fn emit_streaming_server_config(ui: &UiHandle, snapshot: server_connector::SettingsSnapshot) {
    {
        let settings = snapshot.settings;
        let server_version = snapshot.server_version;

        let torrent_profile = derive_torrent_profile(&settings);

        ui.emit(UiEvent::StreamingServerConfigUpdated {
            cache_size: format_cache_size(settings.cache_size),
            cache_root: settings.cache_root,
            seeding: settings.seeding_enabled,
            dht: settings.bt_enable_dht,
            pex: settings.bt_enable_pex,
            lsd: settings.bt_enable_lsd,
            server_version,
            torrent_profile: torrent_profile.to_owned(),
            proxy_streams_enabled: settings.proxy_streams_enabled,
            bt_encryption_mode: encryption_mode_label(&settings.bt_encryption_mode),
            bt_anonymous_mode: settings.bt_anonymous_mode,
            bt_allow_multiple_connections_per_ip: settings.bt_allow_multiple_connections_per_ip,
            bt_validate_https_trackers: settings.bt_validate_https_trackers,
            bt_ssrf_mitigation: settings.bt_ssrf_mitigation,
            bt_proxy_type: proxy_type_label(&settings.bt_proxy_type),
            bt_proxy_host: settings.bt_proxy_host,
            bt_proxy_port: settings.bt_proxy_port,
            bt_proxy_username: settings.bt_proxy_username,
            bt_proxy_password: settings.bt_proxy_password,
            bt_proxy_hostnames: settings.bt_proxy_hostnames,
            bt_proxy_peer_connections: settings.bt_proxy_peer_connections,
            bt_proxy_tracker_connections: settings.bt_proxy_tracker_connections,
            bt_proxy_send_host_in_connect: settings.bt_proxy_send_host_in_connect,
        });
    }
}

fn update_connector_settings(
    connector: Arc<std::sync::RwLock<Arc<dyn ServerConnector>>>,
    ui: UiHandle,
    write_lock: Arc<tokio::sync::Mutex<()>>,
    log_msg: String,
    mutate: impl FnOnce(&mut server_connector::SettingsPayload) + Send + 'static,
) {
    tokio::spawn(async move {
        let conn = current_connector_from(&connector);
        // Hold the lock across the whole read-modify-write: overlapping
        // edits must not both read the old payload and then race their
        // full-payload writes.
        let guard = write_lock.lock().await;
        let outcome = match conn.get_settings().await {
            Ok(mut settings) => {
                mutate(&mut settings);
                conn.apply_settings(settings).await
            }
            Err(error) => Err(error),
        };
        match outcome {
            Ok(()) => {
                // Audit-log only once the write actually landed.
                let _ = crate::db::insert_log("INFO", &log_msg).await;
            }
            Err(error) => {
                tracing::warn!(%error, %log_msg, "streaming server settings write failed");
                ui.emit(UiEvent::CoreError(
                    "Streaming server settings could not be saved; \
                     showing the last saved values."
                        .to_owned(),
                ));
            }
        }
        // Re-project the authoritative server settings so the UI keeps
        // the requested values on success and drops any optimistic
        // values on failure (guarded against a server switch in flight).
        // The refresh runs under the write lock: releasing it first
        // would let the next edit's write and refresh overtake this
        // GET, and the older snapshot would then overwrite the newer
        // display when it finally landed.
        if let Ok(snapshot) = conn.get_settings_snapshot().await
            && Arc::ptr_eq(&conn, &current_connector_from(&connector))
        {
            emit_streaming_server_config(&ui, snapshot);
        }
        drop(guard);
    });
}

fn encryption_mode_label(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "allow" | "" => "Allow".to_owned(),
        "require" | "requireencryption" | "forced" => "Require".to_owned(),
        "disable" | "disableencryption" | "disabled" => "Disable".to_owned(),
        _ => trimmed.to_owned(),
    }
}

fn encryption_mode_canonical(label: &str) -> &'static str {
    match label.trim().to_ascii_lowercase().as_str() {
        "require" | "requireencryption" | "forced" => "require",
        "disable" | "disableencryption" | "disabled" => "disable",
        _ => "allow",
    }
}

fn proxy_type_label(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "none" | "" => "None".to_owned(),
        "socks4" => "SOCKS4".to_owned(),
        "socks5" => "SOCKS5".to_owned(),
        "socks5password" | "socks5_password" | "socks5_pw" | "socks5 (password)" => {
            "SOCKS5 (Password)".to_owned()
        }
        "http" => "HTTP".to_owned(),
        "httppassword" | "http_password" | "http_pw" | "http (password)" => {
            "HTTP (Password)".to_owned()
        }
        _ => trimmed.to_owned(),
    }
}

fn proxy_type_canonical(label: &str) -> &'static str {
    match label.trim().to_ascii_lowercase().as_str() {
        "socks4" => "socks4",
        "socks5" => "socks5",
        "socks5password" | "socks5_password" | "socks5_pw" | "socks5 (password)" => {
            "socks5Password"
        }
        "http" => "http",
        "httppassword" | "http_password" | "http_pw" | "http (password)" => "httpPassword",
        _ => "none",
    }
}

/// Projects profile + streaming server settings into a UI-agnostic [`SettingsSyncView`].
fn build_disabled_prefixed_options(available: &[String], current: Option<&str>) -> Vec<String> {
    let mut options = vec!["Disabled".to_owned()];
    for item in available {
        if !item.is_empty() && !item.eq_ignore_ascii_case("disabled") && !options.contains(item) {
            options.push(item.clone());
        }
    }
    if let Some(current) = current
        && !current.is_empty()
        && !current.eq_ignore_ascii_case("disabled")
        && !options.iter().any(|opt| opt == current)
    {
        options.push(current.to_owned());
    }
    options
}

#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "settings sync projects profile, trakt, server URLs, and streaming server capabilities together"
)]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "Trakt authentication is a binary upstream state projected into the UI view"
)]
pub fn build_sync(
    settings: &ProfileSettings,
    user_id: &str,
    trakt_authenticated: bool,
    server_urls: &ServerUrlsBucket,
    streaming_server_status: &str,
    streaming_settings: Option<&StreamingServerSettings>,
    network_info: Option<&stremio_core::types::streaming_server::NetworkInfo>,
    device_info: Option<&stremio_core::types::streaming_server::DeviceInfo>,
    streaming_remote_url: Option<&str>,
) -> SettingsSyncView {
    let locale = map_interface_language_to_locale(&settings.interface_language).to_owned();
    let mut url_entries = server_urls.items.iter().collect::<Vec<_>>();
    url_entries.sort_unstable_by(|(url_a, mtime_a), (url_b, mtime_b)| {
        mtime_b
            .cmp(mtime_a)
            .then_with(|| url_a.as_str().cmp(url_b.as_str()))
    });
    let urls = url_entries
        .into_iter()
        .map(|(url, _)| url.to_string())
        .collect::<Vec<_>>();

    SettingsSyncView {
        locale,
        interface_language: language_display(&settings.interface_language),
        subtitles_language: settings
            .subtitles_language
            .as_deref()
            .map_or_else(|| "English".to_owned(), language_display),
        hardware_acceleration: settings.hardware_decoding,
        binge_watching: settings.binge_watching,
        discord_rpc_enabled: settings.discord_rpc_enabled,
        hide_spoilers: settings.hide_spoilers,
        gamepad_support: settings.gamepad_support,
        play_in_background: settings.play_in_background,
        subtitles_auto_select: settings.subtitles_auto_select,
        subtitles_font: settings.subtitles_font.clone(),
        subtitles_size: settings.subtitles_size.to_string(),
        subtitles_bold: settings.subtitles_bold,
        subtitles_offset: settings.subtitles_offset.to_string(),
        seek_duration: (settings.seek_time_duration / 1_000).to_string(),
        seek_short_duration: (settings.seek_short_time_duration / 1_000).to_string(),
        next_video_popup_duration: (settings.next_video_notification_duration / 1_000).to_string(),
        external_player: settings.player_type.clone().unwrap_or_default(),
        audio_language: settings
            .audio_language
            .as_deref()
            .map_or_else(|| "English".to_owned(), language_display),
        ass_subtitles_styling: settings.ass_subtitles_styling,
        subtitles_text_color: parse_rgba_hex(&settings.subtitles_text_color),
        subtitles_background_color: parse_rgba_hex(&settings.subtitles_background_color),
        subtitles_outline_color: parse_rgba_hex(&settings.subtitles_outline_color),
        user_id: user_id.to_owned(),
        trakt_authenticated,
        streaming_server_url: settings.streaming_server_url.to_string(),
        streaming_server_urls: urls,
        streaming_server_status: streaming_server_status.to_owned(),
        streaming_https_endpoint: streaming_settings
            .map(|ss| ss.remote_https.as_deref().unwrap_or("Disabled").to_owned()),
        streaming_https_endpoint_options: build_disabled_prefixed_options(
            network_info.map_or(&[], |info| info.available_interfaces.as_slice()),
            streaming_settings.and_then(|ss| ss.remote_https.as_deref()),
        ),
        streaming_transcode_profile: streaming_settings.map(|ss| {
            ss.transcode_profile
                .as_deref()
                .unwrap_or("Disabled")
                .to_owned()
        }),
        streaming_transcode_profile_options: build_disabled_prefixed_options(
            device_info.map_or(&[], |info| info.available_hardware_accelerations.as_slice()),
            streaming_settings.and_then(|ss| ss.transcode_profile.as_deref()),
        ),
        streaming_remote_url: streaming_remote_url.unwrap_or_default().to_owned(),
        profile_lock_timeout_ms: crate::models::profiles_manager::profile_lock_timeout_ms(settings),
        pause_on_minimize: settings.pause_on_minimize,
        quit_on_close: settings.quit_on_close,
        esc_exit_fullscreen: settings.esc_exit_fullscreen,
        board_spotlight_enabled: settings.board_spotlight.enabled,
        board_spotlight_show_catalog_rows: settings.board_spotlight.show_catalog_rows,
        interface_scale: settings.interface_scale,
        player_seek_step_seconds: seek_millis_to_seconds(settings.seek_time_duration),
        player_subtitle_size_percent: f32::from(settings.subtitles_size),
        player_subtitle_offset_percent: f32::from(settings.subtitles_offset),
    }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "the seek interval is an approximate UI value in seconds"
)]
fn seek_millis_to_seconds(milliseconds: u32) -> f32 {
    milliseconds as f32 / 1_000.0
}

/// Emits [`UiEvent::SettingsSynced`] via `ui`.
#[tracing::instrument(skip_all)]
#[expect(
    clippy::too_many_arguments,
    reason = "settings sync projects profile, trakt, server URLs, and streaming server capabilities together"
)]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "Trakt authentication is a binary upstream state projected into the UI view"
)]
pub fn sync(
    ui: &UiHandle,
    settings: &ProfileSettings,
    user_id: &str,
    trakt_authenticated: bool,
    server_urls: &ServerUrlsBucket,
    streaming_server_status: &str,
    streaming_settings: Option<&StreamingServerSettings>,
    network_info: Option<&stremio_core::types::streaming_server::NetworkInfo>,
    device_info: Option<&stremio_core::types::streaming_server::DeviceInfo>,
    streaming_remote_url: Option<&str>,
) {
    let _span = tracing::info_span!("apply_ui_settings").entered();
    let view = build_sync(
        settings,
        user_id,
        trakt_authenticated,
        server_urls,
        streaming_server_status,
        streaming_settings,
        network_info,
        device_info,
        streaming_remote_url,
    );
    ui.emit(UiEvent::SettingsSynced(view));
}

static LAST_BOARD_CATALOGS_SYNC_STATE: std::sync::OnceLock<
    std::sync::Mutex<Option<crate::models::SyncFingerprint>>,
> = std::sync::OnceLock::new();

pub fn clear_board_catalogs_sync_state() {
    crate::models::clear_sync_fingerprint(&LAST_BOARD_CATALOGS_SYNC_STATE);
}

#[must_use]
pub fn build_board_catalogs_sync(
    board_catalogs: &BoardCatalogs,
    profile: &Profile,
    content_settings: &ContentSettingsBucket,
) -> Option<BoardCatalogsSyncView> {
    let view = project_board_catalogs_sync(board_catalogs, profile, content_settings);
    let mut fingerprint = crate::models::Fingerprint::new();
    fingerprint.bool(view.loaded);
    fingerprint.bool(view.loaded_all);
    fingerprint.i64(i64::from(view.max_catalogs));
    fingerprint.bool(view.show_catalog_rows);
    fingerprint.bool(view.has_custom_catalogs);
    fingerprint.str(&view.preview_background_url);
    fingerprint.str(&view.preview_logo_url);
    fingerprint.str(&view.preview_name);
    fingerprint.i64(i64::from(view.preview_count));
    fingerprint.usize(view.catalogs.len());
    for entry in &view.catalogs {
        fingerprint.str(&entry.id);
        fingerprint.str(&entry.name);
        fingerprint.str(&entry.catalog_type);
        fingerprint.str(&entry.addon_name);
        fingerprint.str(&entry.addon_base);
        fingerprint.str(&entry.title);
        fingerprint.bool(entry.selected);
        fingerprint.i64(i64::from(entry.selected_index));
        fingerprint.bool(entry.is_default);
        fingerprint.bool(entry.loading);
        fingerprint.str(&entry.error_message);
        fingerprint.str(&entry.preview_background_url);
        fingerprint.str(&entry.preview_logo_url);
        fingerprint.str(&entry.preview_name);
        fingerprint.i64(i64::from(entry.preview_count));
    }
    if !crate::models::sync_fingerprint_changed(
        &LAST_BOARD_CATALOGS_SYNC_STATE,
        fingerprint.finish(),
    ) {
        return None;
    }
    Some(view)
}

#[must_use]
pub fn project_board_catalogs_sync(
    board_catalogs: &BoardCatalogs,
    profile: &Profile,
    content_settings: &ContentSettingsBucket,
) -> BoardCatalogsSyncView {
    let plan = board_plan(profile, content_settings);
    let spotlight_requests = spotlight_requests_from_plan(profile, &plan);
    let default_requests = default_spotlight_requests(&plan);
    let effective_titles = crate::models::catalog_effective_titles(
        &profile.addons,
        content_settings,
        &ContentSettingsGroup::Board,
    );

    let active_pages = spotlight_requests
        .iter()
        .filter_map(|req| board_catalogs.catalogs.iter().find(|p| p.request == *req));
    let (preview_background_url, preview_logo_url, preview_name, preview_count) =
        summarize_spotlight_preview(active_pages);

    let catalogs = plan
        .into_iter()
        .map(|(addon, catalog, request)| {
            project_board_catalog_entry(
                addon,
                catalog,
                &request,
                board_catalogs,
                &spotlight_requests,
                &default_requests,
                &effective_titles,
            )
        })
        .collect();

    BoardCatalogsSyncView {
        loaded: board_catalogs.selected.is_some(),
        loaded_all: board_catalogs.selected.as_ref().is_some_and(|s| s.all),
        max_catalogs: i32::try_from(SPOTLIGHT_CATALOGS_COUNT).unwrap_or(3),
        show_catalog_rows: profile.settings.board_spotlight.show_catalog_rows,
        has_custom_catalogs: !profile.settings.board_spotlight.catalogs.is_empty(),
        preview_background_url,
        preview_logo_url,
        preview_name,
        preview_count,
        catalogs,
    }
}

fn summarize_spotlight_preview<'a>(
    pages: impl Iterator<
        Item = &'a stremio_core::models::common::CatalogPage<
            stremio_core::types::resource::MetaItemPreview,
        >,
    >,
) -> (String, String, String, i32) {
    let items = spotlight_items(pages);
    items.first().map_or(
        (String::new(), String::new(), String::new(), 0),
        |(_, item)| {
            (
                item.background
                    .as_ref()
                    .map(url::Url::to_string)
                    .unwrap_or_default(),
                item.logo
                    .as_ref()
                    .map(url::Url::to_string)
                    .unwrap_or_default(),
                item.name.clone(),
                i32::try_from(items.len()).unwrap_or(i32::MAX),
            )
        },
    )
}

fn project_board_catalog_entry(
    addon: &stremio_core::types::addon::Descriptor,
    catalog: &stremio_core::types::addon::ManifestCatalog,
    request: &stremio_core::types::addon::ResourceRequest,
    board_catalogs: &BoardCatalogs,
    spotlight_requests: &[stremio_core::types::addon::ResourceRequest],
    default_requests: &[stremio_core::types::addon::ResourceRequest],
    effective_titles: &std::collections::HashMap<(&str, &str, &str), std::borrow::Cow<'_, str>>,
) -> BoardCatalogEntryView {
    let page = board_catalogs
        .catalogs
        .iter()
        .find(|page| page.request == *request);
    let selected_index = spotlight_requests
        .iter()
        .position(|req| *req == *request)
        .map_or(-1, |idx| i32::try_from(idx).unwrap_or(i32::MAX));
    let selected = selected_index >= 0;
    let is_default = default_requests.contains(request);
    let loading = page.is_some_and(|p| matches!(p.content, Some(Loadable::Loading)));
    let error_message = page
        .and_then(|p| match &p.content {
            Some(Loadable::Err(err)) => Some(err.to_string()),
            _ => None,
        })
        .unwrap_or_default();
    let (entry_bg, entry_logo, entry_name, entry_count) = page.map_or_else(
        || (String::new(), String::new(), String::new(), 0),
        |p| summarize_spotlight_preview(std::iter::once(p)),
    );
    let title = effective_titles
        .get(&(
            addon.transport_url.as_str(),
            catalog.id.as_str(),
            catalog.r#type.as_str(),
        ))
        .map_or_else(
            || catalog.name.clone().unwrap_or_else(|| catalog.id.clone()),
            |title| title.as_ref().to_owned(),
        );

    BoardCatalogEntryView {
        id: catalog.id.clone(),
        name: catalog.name.clone().unwrap_or_else(|| catalog.id.clone()),
        catalog_type: catalog.r#type.clone(),
        addon_name: addon.manifest.name.clone(),
        addon_base: request.base.to_string(),
        title,
        selected,
        selected_index,
        is_default,
        loading,
        error_message,
        preview_background_url: entry_bg,
        preview_logo_url: entry_logo,
        preview_name: entry_name,
        preview_count: entry_count,
    }
}

pub fn sync_board_catalogs(
    ui: &UiHandle,
    board_catalogs: &BoardCatalogs,
    profile: &Profile,
    content_settings: &ContentSettingsBucket,
) {
    if let Some(view) = build_board_catalogs_sync(board_catalogs, profile, content_settings) {
        ui.emit(UiEvent::BoardCatalogsSynced(view));
    }
}

/// Builds a [`DataExportSyncView`] and triggers browser export + unload when ready.
#[tracing::instrument(skip_all)]
pub fn build_data_export_sync(
    data_export: &DataExport,
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
) -> DataExportSyncView {
    let _span = tracing::info_span!("apply_data_export_state").entered();
    match data_export.export_url.as_ref().map(|(_, value)| value) {
        None => DataExportSyncView {
            loading: false,
            state: None,
            detail: None,
        },
        Some(Loadable::Loading) => DataExportSyncView {
            loading: true,
            state: Some(2),
            detail: Some(String::new()),
        },
        Some(Loadable::Ready(url)) => {
            let view = match open::that(url.as_str()) {
                Ok(()) => DataExportSyncView {
                    loading: false,
                    state: Some(3),
                    detail: Some(String::new()),
                },
                Err(error) => {
                    tracing::error!(error_kind = ?error.kind(), url = %core_env::sanitized_url_for_log(url.as_str()), "failed to open data export");
                    DataExportSyncView {
                        loading: false,
                        state: Some(4),
                        detail: Some("Could not open the data export link.".to_owned()),
                    }
                }
            };
            runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::DataExport),
                action: Action::Unload,
            });
            view
        }
        Some(Loadable::Err(error)) => DataExportSyncView {
            loading: false,
            state: Some(5),
            // CtxError has no Display; Debug is the only rendering. The
            // EnvError messages inside it are content-redacted upstream.
            detail: Some(format!("{error:?}")),
        },
    }
}

/// Emits [`UiEvent::DataExportSynced`] via `ui`.
pub fn sync_data_export(
    ui: &UiHandle,
    data_export: &DataExport,
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
) {
    ui.emit(UiEvent::DataExportSynced(build_data_export_sync(
        data_export,
        runtime,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_last_lines_keeps_only_the_tail() {
        let dir = std::env::temp_dir().join(format!("stremio-tail-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("stremio.log");
        let mut content = String::new();
        {
            use std::fmt::Write as _;
            for index in 0..250 {
                let _ = writeln!(content, "line {index}");
            }
        }
        content.push_str("final line without newline");
        std::fs::write(&path, &content).expect("write log");

        let lines = read_last_lines(&path, 200).expect("read tail");
        assert_eq!(lines.len(), 200);
        assert_eq!(lines.first().map(String::as_str), Some("line 51"));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("final line without newline")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn color_to_hex_formats_upper_rgba() {
        assert_eq!(
            color_to_hex(RgbaColor {
                r: 0x12,
                g: 0xab,
                b: 0x05,
                a: 0xff,
            }),
            "#12AB05FF"
        );
    }

    #[test]
    fn cache_size_formats_bounds_and_gigabytes() {
        assert_eq!(format_cache_size(None), "Infinite");
        assert_eq!(format_cache_size(Some(0.0)), "No Caching");
        // Finite values stay finite at any size, however large; only
        // `None` (the explicit Infinite selection) formats as such.
        assert_eq!(format_cache_size(Some(1024.0_f64.powi(4))), "1024.0 GB");
        assert_eq!(format_cache_size(Some(2.0 * 1024.0_f64.powi(3))), "2.0 GB");
        // Overflowed JSON numbers (`1e999`) arrive as infinity and
        // must never render as a literal "inf GB"/"NaN GB" label.
        assert_eq!(format_cache_size(Some(f64::INFINITY)), "Infinite");
        assert_eq!(format_cache_size(Some(f64::NAN)), "Infinite");
        assert_eq!(format_cache_size(Some(-5.0)), "No Caching");
    }

    #[test]
    fn language_lookup_maps_legacy_and_locale_codes() {
        assert_eq!(map_interface_language_to_locale("eng"), "en-US");
        assert_eq!(map_interface_language_to_locale("fr"), "fr-FR");
        assert_eq!(map_interface_language_to_locale("fre"), "fr-FR");
        assert_eq!(map_interface_language_to_locale("fra"), "fr-FR");
        assert_eq!(language_display("deu"), "Deutsch");
    }

    #[test]
    fn spatial_audio_mode_parses_known_values() {
        assert_eq!(
            spatial_audio_mode_from_value("7.1 Virtual Surround"),
            Some(SpatialAudioMode::SurroundMatrix)
        );
        assert_eq!(
            spatial_audio_mode_from_value("binaural-hrtf"),
            Some(SpatialAudioMode::BinauralHrtf)
        );
        assert_eq!(spatial_audio_mode_from_value("unknown"), None);
    }

    #[test]
    fn torrent_profile_derivation_requires_exact_preset_match() {
        let mut payload: server_connector::SettingsPayload =
            serde_json::from_str("{}").expect("SettingsPayload deserializes from empty object");
        assert_eq!(derive_torrent_profile(&payload), "Custom");

        for preset in TORRENT_PROFILE_PRESETS {
            payload.bt_download_speed_hard_limit = preset.bt_download_speed_hard_limit;
            payload.bt_download_speed_soft_limit = preset.bt_download_speed_soft_limit;
            payload.bt_handshake_timeout = preset.bt_handshake_timeout;
            payload.bt_max_connections = preset.bt_max_connections;
            payload.bt_min_peers_for_stable = preset.bt_min_peers_for_stable;
            payload.bt_request_timeout = preset.bt_request_timeout;
            assert_eq!(derive_torrent_profile(&payload), preset.label);
        }

        payload.bt_max_connections = 800;
        assert_eq!(derive_torrent_profile(&payload), "Custom");
    }

    #[test]
    fn unknown_bt_labels_preserve_raw_value() {
        assert_eq!(encryption_mode_label("customMode"), "customMode");
        assert_eq!(encryption_mode_label(""), "Allow");
        assert_eq!(proxy_type_label("wireguard"), "wireguard");
        assert_eq!(proxy_type_label(""), "None");
    }

    #[test]
    fn bt_wire_canonical_values_round_trip_through_ui_labels() {
        // UI labels -> wire values the streaming server expects.
        assert_eq!(encryption_mode_canonical("Allow"), "allow");
        assert_eq!(encryption_mode_canonical("Require"), "require");
        assert_eq!(encryption_mode_canonical("Disable"), "disable");
        assert_eq!(encryption_mode_canonical(""), "allow");
        assert_eq!(encryption_mode_canonical("bogus-mode"), "allow");

        assert_eq!(proxy_type_canonical("None"), "none");
        assert_eq!(proxy_type_canonical("SOCKS4"), "socks4");
        assert_eq!(proxy_type_canonical("SOCKS5"), "socks5");
        assert_eq!(proxy_type_canonical("SOCKS5 (Password)"), "socks5Password");
        assert_eq!(proxy_type_canonical("HTTP"), "http");
        assert_eq!(proxy_type_canonical("HTTP (Password)"), "httpPassword");
        assert_eq!(proxy_type_canonical(""), "none");
        assert_eq!(proxy_type_canonical("wireguard"), "none");

        // Wire -> label -> wire is stable for every value a server
        // can send back, so a settings round-trip cannot drift.
        for wire in ["allow", "require", "disable"] {
            assert_eq!(
                encryption_mode_canonical(&encryption_mode_label(wire)),
                wire
            );
        }
        for wire in [
            "none",
            "socks4",
            "socks5",
            "socks5Password",
            "http",
            "httpPassword",
        ] {
            assert_eq!(proxy_type_canonical(&proxy_type_label(wire)), wire);
        }
    }

    // ---- build_sync projection against the upstream profile model ----

    fn empty_server_urls() -> ServerUrlsBucket {
        let uid = stremio_core::types::profile::Profile::default().uid();
        let mut bucket = ServerUrlsBucket::new::<DesktopEnv>(uid);
        bucket.items.clear();
        bucket
    }

    #[test]
    fn build_sync_projects_upstream_profile_defaults() {
        // Expected values are stremio-core's own `Settings::default()`
        // (pinned rev), projected by hand - not derived from build_sync.
        let view = build_sync(
            &ProfileSettings::default(),
            "user-1",
            false,
            &empty_server_urls(),
            "Online",
            None,
            None,
            None,
            None,
        );

        assert_eq!(view.locale, "en-US");
        assert_eq!(view.interface_language, "English");
        assert_eq!(view.subtitles_language, "English");
        assert_eq!(view.audio_language, "English");
        assert!(view.hardware_acceleration);
        assert!(view.binge_watching);
        assert!(!view.discord_rpc_enabled);
        assert!(!view.hide_spoilers);
        assert!(!view.gamepad_support);
        assert!(view.play_in_background);
        assert!(view.subtitles_auto_select);
        assert_eq!(view.subtitles_font, "Roboto");
        assert_eq!(view.subtitles_size, "100");
        assert!(!view.subtitles_bold);
        assert_eq!(view.subtitles_offset, "5");
        assert_eq!(view.seek_duration, "10");
        assert_eq!(view.seek_short_duration, "3");
        assert_eq!(view.next_video_popup_duration, "35");
        assert_eq!(view.external_player, "");
        assert!(!view.ass_subtitles_styling);
        assert_eq!(
            view.subtitles_text_color,
            Some(RgbaColor {
                r: 255,
                g: 255,
                b: 255,
                a: 255
            })
        );
        assert_eq!(
            view.subtitles_background_color,
            Some(RgbaColor {
                r: 0,
                g: 0,
                b: 0,
                a: 0
            })
        );
        assert_eq!(
            view.subtitles_outline_color,
            Some(RgbaColor {
                r: 0,
                g: 0,
                b: 0,
                a: 255
            })
        );
        assert_eq!(view.user_id, "user-1");
        assert!(!view.trakt_authenticated);
        assert_eq!(view.streaming_server_url, "http://127.0.0.1:11470/");
        assert_eq!(view.streaming_server_urls.len(), 0);
        assert_eq!(view.streaming_server_status, "Online");
        assert_eq!(view.streaming_https_endpoint, None);
        assert_eq!(view.streaming_https_endpoint_options, vec!["Disabled"]);
        assert_eq!(view.streaming_transcode_profile, None);
        assert_eq!(view.streaming_transcode_profile_options, vec!["Disabled"]);
        assert_eq!(view.streaming_remote_url, "");
        assert_eq!(view.profile_lock_timeout_ms, 0);
        assert!(!view.pause_on_minimize);
        assert!(view.quit_on_close);
        assert!(view.esc_exit_fullscreen);
        assert!(!view.board_spotlight_enabled);
        assert!(view.board_spotlight_show_catalog_rows);
        assert_eq!(view.interface_scale, 100);
        assert_eq!(view.player_seek_step_seconds, 10.0);
        assert_eq!(view.player_subtitle_size_percent, 100.0);
        assert_eq!(view.player_subtitle_offset_percent, 5.0);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one sentinel per projected field in a single settings value"
    )]
    fn build_sync_maps_every_nondefault_field_without_swapping() {
        // Every field carries a distinctive sentinel so a swapped pair
        // (seek vs seek-short, text vs background color, ...) fails here.
        let settings = ProfileSettings {
            interface_language: "deu".to_owned(),
            interface_scale: 137,
            hide_spoilers: true,
            gamepad_support: true,
            streaming_server_url: url::Url::parse("https://server.example:11470")
                .expect("valid sentinel url"),
            player_type: Some("mpv".to_owned()),
            binge_watching: false,
            play_in_background: false,
            hardware_decoding: false,
            next_video_notification_duration: 9_000,
            audio_language: Some("jpn".to_owned()),
            subtitles_language: Some("spa".to_owned()),
            subtitles_auto_select: false,
            subtitles_size: 133,
            subtitles_font: "Monospace".to_owned(),
            subtitles_bold: true,
            subtitles_offset: 42,
            subtitles_text_color: "#11223344".to_owned(),
            subtitles_background_color: "#55667788".to_owned(),
            subtitles_outline_color: "#99AABBCC".to_owned(),
            ass_subtitles_styling: true,
            esc_exit_fullscreen: false,
            seek_time_duration: 20_000,
            seek_short_time_duration: 7_000,
            pause_on_minimize: true,
            quit_on_close: false,
            discord_rpc_enabled: true,
            profile_lock_timeout: Some(45_000),
            board_spotlight: stremio_core::types::profile::BoardSpotlight {
                enabled: true,
                show_catalog_rows: false,
                ..Default::default()
            },
            ..Default::default()
        };

        let streaming_settings = StreamingServerSettings {
            app_path: "/opt/stremio-server".to_owned(),
            cache_root: "/cache".to_owned(),
            server_version: "9.9.9".to_owned(),
            remote_https: Some("https://gw.example".to_owned()),
            transcode_profile: Some("quicksync".to_owned()),
            cache_size: Some(1_073_741_824.0),
            proxy_streams_enabled: true,
            bt_max_connections: 55,
            bt_handshake_timeout: 20_000,
            bt_request_timeout: 4_000,
            bt_download_speed_soft_limit: 2_621_440.0,
            bt_download_speed_hard_limit: 3_670_016.0,
            bt_min_peers_for_stable: 5,
        };
        let network_info = stremio_core::types::streaming_server::NetworkInfo {
            available_interfaces: vec![
                "192.168.1.10".to_owned(),
                "Disabled".to_owned(),
                String::new(),
                "192.168.1.10".to_owned(),
                "10.0.0.2".to_owned(),
            ],
        };
        let device_info = stremio_core::types::streaming_server::DeviceInfo {
            available_hardware_accelerations: vec![
                "nvidia-cuda".to_owned(),
                "quicksync".to_owned(),
                "Disabled".to_owned(),
            ],
        };

        let view = build_sync(
            &settings,
            "user-9",
            true,
            &empty_server_urls(),
            "Error",
            Some(&streaming_settings),
            Some(&network_info),
            Some(&device_info),
            Some("wss://remote.example"),
        );

        assert_eq!(view.locale, "de-DE");
        assert_eq!(view.interface_language, "Deutsch");
        assert_eq!(view.subtitles_language, "español");
        assert_eq!(view.audio_language, "日本語 (にほんご)");
        assert!(!view.hardware_acceleration);
        assert!(!view.binge_watching);
        assert!(view.discord_rpc_enabled);
        assert!(view.hide_spoilers);
        assert!(view.gamepad_support);
        assert!(!view.play_in_background);
        assert!(!view.subtitles_auto_select);
        assert_eq!(view.subtitles_font, "Monospace");
        assert_eq!(view.subtitles_size, "133");
        assert!(view.subtitles_bold);
        assert_eq!(view.subtitles_offset, "42");
        assert_eq!(view.seek_duration, "20");
        assert_eq!(view.seek_short_duration, "7");
        assert_eq!(view.next_video_popup_duration, "9");
        assert_eq!(view.external_player, "mpv");
        assert!(view.ass_subtitles_styling);
        assert_eq!(
            view.subtitles_text_color,
            Some(RgbaColor {
                r: 0x11,
                g: 0x22,
                b: 0x33,
                a: 0x44
            })
        );
        assert_eq!(
            view.subtitles_background_color,
            Some(RgbaColor {
                r: 0x55,
                g: 0x66,
                b: 0x77,
                a: 0x88
            })
        );
        assert_eq!(
            view.subtitles_outline_color,
            Some(RgbaColor {
                r: 0x99,
                g: 0xaa,
                b: 0xbb,
                a: 0xcc
            })
        );
        assert_eq!(view.user_id, "user-9");
        assert!(view.trakt_authenticated);
        assert_eq!(view.streaming_server_url, "https://server.example:11470/");
        assert_eq!(view.streaming_server_status, "Error");
        // The current endpoint is not among the advertised interfaces;
        // it must still be offered (appended once) or the UI could not
        // show/select the active value. Duplicates, empties and an
        // advertised "Disabled" collapse into the single leading entry.
        assert_eq!(
            view.streaming_https_endpoint,
            Some("https://gw.example".to_owned())
        );
        assert_eq!(
            view.streaming_https_endpoint_options,
            vec!["Disabled", "192.168.1.10", "10.0.0.2", "https://gw.example"]
        );
        assert_eq!(
            view.streaming_transcode_profile,
            Some("quicksync".to_owned())
        );
        assert_eq!(
            view.streaming_transcode_profile_options,
            vec!["Disabled", "nvidia-cuda", "quicksync"]
        );
        assert_eq!(view.streaming_remote_url, "wss://remote.example");
        assert_eq!(view.profile_lock_timeout_ms, 45_000);
        assert!(view.pause_on_minimize);
        assert!(!view.quit_on_close);
        assert!(!view.esc_exit_fullscreen);
        assert!(view.board_spotlight_enabled);
        assert!(!view.board_spotlight_show_catalog_rows);
        assert_eq!(view.interface_scale, 137);
        assert_eq!(view.player_seek_step_seconds, 20.0);
        assert_eq!(view.player_subtitle_size_percent, 133.0);
        assert_eq!(view.player_subtitle_offset_percent, 42.0);
    }

    #[test]
    fn build_sync_sorts_server_urls_by_mtime_desc_then_url() {
        use chrono::TimeZone;

        let mut bucket = empty_server_urls();
        bucket.items.insert(
            url::Url::parse("http://b.example").expect("valid url"),
            chrono::Utc
                .timestamp_opt(300, 0)
                .single()
                .expect("valid timestamp"),
        );
        bucket.items.insert(
            url::Url::parse("http://a.example").expect("valid url"),
            chrono::Utc
                .timestamp_opt(300, 0)
                .single()
                .expect("valid timestamp"),
        );
        bucket.items.insert(
            url::Url::parse("http://c.example").expect("valid url"),
            chrono::Utc
                .timestamp_opt(400, 0)
                .single()
                .expect("valid timestamp"),
        );
        bucket.items.insert(
            url::Url::parse("http://d.example").expect("valid url"),
            chrono::Utc
                .timestamp_opt(100, 0)
                .single()
                .expect("valid timestamp"),
        );

        let view = build_sync(
            &ProfileSettings::default(),
            "",
            false,
            &bucket,
            "Online",
            None,
            None,
            None,
            None,
        );
        assert_eq!(
            view.streaming_server_urls,
            vec![
                "http://c.example/",
                "http://a.example/",
                "http://b.example/",
                "http://d.example/"
            ],
            "newest first; equal mtimes fall back to URL order so the list is deterministic"
        );
    }

    #[test]
    fn build_sync_language_fallbacks_and_seek_truncation() {
        let settings = ProfileSettings {
            interface_language: "tlh".to_owned(),
            subtitles_language: Some("xyz".to_owned()),
            audio_language: None,
            seek_time_duration: 10_999,
            next_video_notification_duration: 999,
            ..Default::default()
        };

        let streaming_settings = StreamingServerSettings {
            app_path: "/opt/stremio-server".to_owned(),
            cache_root: "/cache".to_owned(),
            server_version: "9.9.9".to_owned(),
            remote_https: None,
            transcode_profile: None,
            cache_size: None,
            proxy_streams_enabled: false,
            bt_max_connections: 55,
            bt_handshake_timeout: 20_000,
            bt_request_timeout: 4_000,
            bt_download_speed_soft_limit: 2_621_440.0,
            bt_download_speed_hard_limit: 3_670_016.0,
            bt_min_peers_for_stable: 5,
        };
        let network_info = stremio_core::types::streaming_server::NetworkInfo {
            available_interfaces: vec!["192.168.1.10".to_owned()],
        };

        let view = build_sync(
            &settings,
            "",
            false,
            &empty_server_urls(),
            "Loading",
            Some(&streaming_settings),
            Some(&network_info),
            None,
            None,
        );

        // Unknown codes pass through untouched (never silently rewritten
        // to English), while an absent preference displays as English.
        assert_eq!(view.locale, "en-US");
        assert_eq!(view.interface_language, "tlh");
        assert_eq!(view.subtitles_language, "xyz");
        assert_eq!(view.audio_language, "English");
        // Millisecond durations are shown in whole seconds.
        assert_eq!(view.seek_duration, "10");
        assert!((view.player_seek_step_seconds - 10.999).abs() < 0.001);
        assert_eq!(view.next_video_popup_duration, "0");
        assert_eq!(
            view.streaming_https_endpoint,
            Some("Disabled".to_owned()),
            "loaded streaming settings with no remote endpoint project as Disabled, not absent"
        );
        assert_eq!(
            view.streaming_https_endpoint_options,
            vec!["Disabled", "192.168.1.10"]
        );
    }

    // ---- SettingsController mutators against a real core Runtime ----

    struct RecordingSink(Arc<std::sync::Mutex<Vec<UiEvent>>>);

    impl crate::ui::UiSink for RecordingSink {
        fn send(&self, event: UiEvent) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        }

        fn quit(&self) {}
    }

    #[derive(Clone)]
    struct RecordingPlayback(Arc<std::sync::Mutex<Vec<SpatialAudioMode>>>);

    impl PlaybackSettingsPort for RecordingPlayback {
        fn set_spatial_audio_mode(&self, mode: SpatialAudioMode) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(mode);
        }
    }

    fn recording_ui() -> (UiHandle, Arc<std::sync::Mutex<Vec<UiEvent>>>) {
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        (UiHandle::new(RecordingSink(Arc::clone(&events))), events)
    }

    fn recorded(events: &Arc<std::sync::Mutex<Vec<UiEvent>>>) -> Vec<UiEvent> {
        events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn controller_for(
        runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
        ui: UiHandle,
        playback: Option<Arc<dyn PlaybackSettingsPort>>,
    ) -> SettingsController {
        controller_with_connector(
            runtime,
            ui,
            Arc::new(AppServerConnector::new("http://127.0.0.1:9")),
            playback,
        )
    }

    fn controller_with_connector(
        runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
        ui: UiHandle,
        connector: Arc<dyn ServerConnector>,
        playback: Option<Arc<dyn PlaybackSettingsPort>>,
    ) -> SettingsController {
        // Struct literal, not ::new: construction spawns the startup
        // syncs (DB + server), which these tests do not want.
        SettingsController {
            runtime: Arc::clone(runtime),
            ui,
            config: AppConfig::default(),
            connector: Arc::new(std::sync::RwLock::new(connector)),
            connector_write_lock: Arc::new(tokio::sync::Mutex::new(())),
            playback,
        }
    }

    fn runtime_for_profile(
        profile: stremio_core::types::profile::Profile,
    ) -> Arc<Runtime<DesktopEnv, AppModel>> {
        let uid = profile.uid();
        let bucket = stremio_core::types::content_settings::ContentSettingsBucket::new(uid);
        let model = crate::app_model::test_model(profile, bucket);
        let (runtime, rx) = Runtime::<DesktopEnv, AppModel>::new(model, vec![], 1_000);
        // Keep the receiver open (see event_loop tests): handlers emit
        // events and the runtime panics on a disconnected channel.
        std::mem::forget(rx);
        Arc::new(runtime)
    }

    async fn wait_for_settings(
        runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
        predicate: impl Fn(&ProfileSettings) -> bool,
    ) -> ProfileSettings {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let snapshot = runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .clone();
            if predicate(&snapshot) {
                return snapshot;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for profile settings; last state: {snapshot:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn wait_for_streaming_settings(
        runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
        predicate: impl Fn(&StreamingServerSettings) -> bool,
    ) -> StreamingServerSettings {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let loadable = runtime
                .model()
                .expect("runtime model readable")
                .streaming_server
                .settings
                .clone();
            if let Loadable::Ready(settings) = &loadable
                && predicate(settings)
            {
                return settings.clone();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for streaming settings; last state: {loadable:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn wait_for_events(
        events: &Arc<std::sync::Mutex<Vec<UiEvent>>>,
        predicate: impl Fn(&[UiEvent]) -> bool,
    ) -> Vec<UiEvent> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let snapshot = recorded(events);
            if predicate(&snapshot) {
                return snapshot;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for UI events; recorded: {snapshot:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn settle() {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    #[tokio::test]
    async fn bool_mutators_write_the_upstream_fields_they_name() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_hardware_acceleration(false);
        controller.change_binge_watching(false);
        controller.change_discord_rpc_enabled(true);
        controller.change_hide_spoilers(true);
        controller.change_gamepad_support(true);
        controller.change_play_in_background(false);
        controller.change_subtitles_auto_select(false);
        controller.change_subtitles_bold(true);
        controller.change_ass_subtitles_styling(true);
        controller.change_pause_on_minimize(true);
        controller.change_quit_on_close(false);
        controller.change_esc_exit_fullscreen(false);
        controller.change_board_spotlight_enabled(true);
        controller.change_interface_scale(150);

        let settings = wait_for_settings(&runtime, |s| {
            !s.hardware_decoding
                && !s.binge_watching
                && s.discord_rpc_enabled
                && s.hide_spoilers
                && s.gamepad_support
                && !s.play_in_background
                && !s.subtitles_auto_select
                && s.subtitles_bold
                && s.ass_subtitles_styling
                && s.pause_on_minimize
                && !s.quit_on_close
                && !s.esc_exit_fullscreen
                && s.board_spotlight.enabled
                && s.interface_scale == 150
        })
        .await;
        // Fields none of the calls above named must keep their
        // upstream defaults (a misrouted write would show up here).
        assert_eq!(settings.subtitles_font, "Roboto");
        assert_eq!(settings.subtitles_size, 100);
        assert_eq!(settings.seek_time_duration, 10_000);
        assert!(!settings.surround_sound);

        // Setters are assignments, not toggles: repeating the same
        // value, then flipping back, must land exactly there.
        controller.change_binge_watching(false);
        controller.change_binge_watching(true);
        wait_for_settings(&runtime, |s| s.binge_watching).await;
    }

    #[tokio::test]
    async fn numeric_mutators_clamp_and_ignore_unparsable_input() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_subtitles_size("20");
        wait_for_settings(&runtime, |s| s.subtitles_size == 50).await;
        controller.change_subtitles_size("255");
        wait_for_settings(&runtime, |s| s.subtitles_size == 200).await;
        controller.change_subtitles_size("150");
        wait_for_settings(&runtime, |s| s.subtitles_size == 150).await;
        controller.change_subtitles_size("abc");
        controller.change_subtitles_size("12.5");
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .subtitles_size,
            150,
            "unparsable sizes must not clobber the stored value"
        );

        controller.change_subtitles_offset("250");
        wait_for_settings(&runtime, |s| s.subtitles_offset == 100).await;
        controller.change_subtitles_offset("0");
        wait_for_settings(&runtime, |s| s.subtitles_offset == 0).await;

        controller.change_seek_duration("0");
        wait_for_settings(&runtime, |s| s.seek_time_duration == 1_000).await;
        controller.change_seek_duration("121");
        wait_for_settings(&runtime, |s| s.seek_time_duration == 120_000).await;
        controller.change_seek_duration("12");
        controller.change_seek_short_duration("9");
        let settings = wait_for_settings(&runtime, |s| {
            s.seek_time_duration == 12_000 && s.seek_short_time_duration == 9_000
        })
        .await;
        assert_eq!(
            settings.seek_time_duration, 12_000,
            "long seek must not be overwritten by the short-seek mutator"
        );

        controller.change_next_video_popup_duration("301");
        wait_for_settings(&runtime, |s| s.next_video_notification_duration == 300_000).await;
        controller.change_next_video_popup_duration("0");
        wait_for_settings(&runtime, |s| s.next_video_notification_duration == 0).await;
        controller.change_next_video_popup_duration("bogus");
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .next_video_notification_duration,
            0,
            "unparsable popup duration must not clobber the stored value"
        );

        controller.change_subtitles_font("  Courier New ");
        wait_for_settings(&runtime, |s| s.subtitles_font == "Courier New").await;
        controller.change_subtitles_font("   ");
        controller.change_subtitles_font("");
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .subtitles_font,
            "Courier New",
            "blank font input must not erase the stored font"
        );
    }

    #[tokio::test]
    async fn interface_scale_mutator_normalizes_to_offered_steps() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        // Values outside the offered steps (0 would collapse the
        // interface, 255 is unreadable) fall back to 100 instead of
        // being persisted verbatim. Start from 150 so the fallback
        // to 100 is observable rather than the default passing.
        controller.change_interface_scale(150);
        wait_for_settings(&runtime, |s| s.interface_scale == 150).await;
        controller.change_interface_scale(0);
        wait_for_settings(&runtime, |s| s.interface_scale == 100).await;
        controller.change_interface_scale(137);
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .interface_scale,
            100,
            "an unoffered scale must normalize to 100, not persist verbatim"
        );
        controller.change_interface_scale(200);
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .interface_scale,
            100
        );
        for offered in [75_u8, 125, 150, 175] {
            controller.change_interface_scale(offered);
            wait_for_settings(&runtime, |s| s.interface_scale == offered).await;
        }
    }

    #[tokio::test]
    async fn numeric_mutators_ignore_negative_and_overflow_input() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        // Negative and overflowing inputs do not parse as the
        // unsigned field types; they must be ignored entirely
        // rather than clamped into a storable value.
        controller.change_subtitles_size("-1");
        controller.change_subtitles_size("99999999999999999999");
        controller.change_subtitles_offset("-100");
        controller.change_seek_duration("-5");
        controller.change_seek_short_duration("4294967296");
        controller.change_next_video_popup_duration("-1");
        settle().await;

        let settings = runtime
            .model()
            .expect("runtime model readable")
            .ctx
            .profile
            .settings
            .clone();
        assert_eq!(settings.subtitles_size, 100);
        assert_eq!(settings.subtitles_offset, 5);
        assert_eq!(settings.seek_time_duration, 10_000);
        assert_eq!(settings.seek_short_time_duration, 3_000);
        assert_eq!(settings.next_video_notification_duration, 35_000);
    }

    #[tokio::test]
    async fn add_streaming_server_url_rejects_non_http_schemes_loudly() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        for rejected in [
            "ftp://127.0.0.1:11471",
            "javascript:alert(1)",
            "file:///etc/hosts",
            "not a url",
            "http://",
            "https://",
        ] {
            controller.add_streaming_server_url(rejected);
        }
        wait_for_events(&events, |events| {
            events
                .iter()
                .filter(|event| matches!(event, UiEvent::CoreError(_)))
                .count()
                >= 6
        })
        .await;
        settle().await;
        let keys: Vec<String> = runtime
            .model()
            .expect("runtime model readable")
            .ctx
            .streaming_server_urls
            .items
            .keys()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            keys,
            vec!["http://127.0.0.1:11470/".to_owned()],
            "rejected URLs must not enter the upstream bucket: {keys:?}"
        );

        controller.add_streaming_server_url("https://server.example:11470");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let present = runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .streaming_server_urls
                .items
                .keys()
                .any(|url| url.to_string() == "https://server.example:11470/");
            if present {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "a valid https server URL must enter the bucket"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        controller.delete_streaming_server_url("::not a url::");
        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::CoreError(message) if message == "Invalid streaming server URL")
            })
        })
        .await;
    }

    #[tokio::test]
    async fn cache_root_with_control_characters_is_rejected() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_cache_root("/tmp/bad\nroot");
        controller.change_cache_root("/tmp/bad\troot");
        wait_for_events(&events, |events| {
            events
                .iter()
                .filter(|event| {
                    matches!(event, UiEvent::CoreError(message) if message.contains("control characters"))
                })
                .count()
                >= 2
        })
        .await;
        settle().await;
        assert!(
            runtime
                .model()
                .expect("runtime model readable")
                .streaming_server
                .cache_root_update
                .is_none(),
            "a rejected cache root must not start an update"
        );
    }

    #[tokio::test]
    async fn proxy_and_endpoint_mutators_report_not_ready_instead_of_dropping() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        // The test runtime's streaming-server settings stay Loading,
        // so no dispatch can be accepted; each mutator must say so
        // instead of silently dropping the edit.
        controller.change_proxy_streams_enabled(true);
        controller.change_streaming_https_endpoint("https://gw.example:443");
        controller.change_streaming_transcode_profile("quicksync");
        wait_for_events(&events, |events| {
            events
                .iter()
                .filter(|event| {
                    matches!(event, UiEvent::CoreError(message) if message.contains("not ready"))
                })
                .count()
                >= 3
        })
        .await;
        assert!(
            matches!(
                runtime
                    .model()
                    .expect("runtime model readable")
                    .streaming_server
                    .settings,
                Loadable::Loading
            ),
            "no edit may be dispatched while streaming settings are not Ready"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn connector_mutators_rebind_a_stale_connector_to_the_profile_server() {
        // The profile selects a disposable test server: rebinding
        // replaces the fake connector with a real HTTP connector, so
        // the read-modify-write must target only this server — never
        // the default embedded endpoint a developer may be running.
        let server = start_test_streaming_server();
        let mut profile = stremio_core::types::profile::Profile::default();
        profile.settings.streaming_server_url =
            url::Url::parse(&server.base_url).expect("valid test server url");
        let runtime = runtime_for_profile(profile);
        let (ui, _events) = recording_ui();
        // The fake reports a stale endpoint, so the write must rebind
        // instead of going to the stale destination.
        let (controller, applied) = fake_connector_controller(
            &runtime,
            ui,
            FakeConnector::new(SEEDED_STREAMING_SETTINGS).with_url("http://127.0.0.1:9"),
        );

        controller.change_dht_enabled(false);

        assert_eq!(
            controller.raw_current_connector().server_url().as_deref(),
            Some(server.base_url.as_str()),
            "a stale connector must be replaced by one bound to the profile server"
        );
        // The GET and POST landed on the disposable server.
        wait_for_post_body(&server, |body| {
            body.get("btEnableDht") == Some(&serde_json::json!(false))
        })
        .await;
        assert!(
            recorded_requests(&server.requests)
                .iter()
                .any(|request| request.method == "GET" && request.path == "/settings"),
            "the settings read must target the disposable server"
        );
        settle().await;
        assert!(
            applied
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty(),
            "the write must not be applied through the stale connector"
        );

        // A connector already bound to the selected server (trailing
        // slash difference only) is kept and receives the write.
        let (ui, _events) = recording_ui();
        let selected_url = format!("{}/", server.base_url.trim_end_matches('/'));
        let (controller, applied) = fake_connector_controller(
            &runtime,
            ui,
            FakeConnector::new(SEEDED_STREAMING_SETTINGS).with_url(&selected_url),
        );
        controller.change_dht_enabled(false);
        let payloads = wait_for_applied(&applied, 1).await;
        assert!(!payloads[0].bt_enable_dht);
    }

    #[tokio::test]
    async fn language_and_player_mutators_store_upstream_codes() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_interface_language("Deutsch");
        wait_for_settings(&runtime, |s| s.interface_language == "de-DE").await;
        controller.change_interface_language("ger");
        wait_for_settings(&runtime, |s| s.interface_language == "de-DE").await;
        controller.change_interface_language("en-US");
        wait_for_settings(&runtime, |s| s.interface_language == "en-US").await;

        controller.change_subtitles_language("English");
        wait_for_settings(&runtime, |s| s.subtitles_language.as_deref() == Some("eng")).await;
        controller.change_subtitles_language("Français");
        wait_for_settings(&runtime, |s| s.subtitles_language.as_deref() == Some("fra")).await;
        // Empty clears the preference upstream instead of storing
        // Some("") (the audio-language mutator already did this).
        controller.change_subtitles_language("");
        wait_for_settings(&runtime, |s| s.subtitles_language.is_none()).await;
        controller.change_subtitles_language("English");
        wait_for_settings(&runtime, |s| s.subtitles_language.as_deref() == Some("eng")).await;
        controller.change_interface_language("");
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .interface_language,
            "en-US",
            "an empty interface language must not overwrite the stored locale"
        );

        controller.change_audio_language("de");
        wait_for_settings(&runtime, |s| s.audio_language.as_deref() == Some("deu")).await;
        controller.change_audio_language("");
        wait_for_settings(&runtime, |s| s.audio_language.is_none()).await;
        controller.change_audio_language("  jpn  ");
        wait_for_settings(&runtime, |s| s.audio_language.as_deref() == Some("jpn")).await;

        controller.change_external_player("mpv");
        wait_for_settings(&runtime, |s| s.player_type.as_deref() == Some("mpv")).await;
        controller.change_external_player("Built-in Player");
        wait_for_settings(&runtime, |s| s.player_type.is_none()).await;
        controller.change_external_player("VLC");
        wait_for_settings(&runtime, |s| s.player_type.as_deref() == Some("VLC")).await;
        controller.change_external_player("");
        wait_for_settings(&runtime, |s| s.player_type.is_none()).await;
    }

    #[tokio::test]
    async fn subtitle_color_mutators_round_trip_through_hex_into_sync() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_subtitles_text_color(RgbaColor {
            r: 0x11,
            g: 0x22,
            b: 0x33,
            a: 0x44,
        });
        controller.change_subtitles_background_color(RgbaColor {
            r: 0x55,
            g: 0x66,
            b: 0x77,
            a: 0x88,
        });
        controller.change_subtitles_outline_color(RgbaColor {
            r: 0x99,
            g: 0xaa,
            b: 0xbb,
            a: 0xcc,
        });

        let settings = wait_for_settings(&runtime, |s| {
            s.subtitles_text_color == "#11223344"
                && s.subtitles_background_color == "#55667788"
                && s.subtitles_outline_color == "#99AABBCC"
        })
        .await;
        let view = build_sync(
            &settings,
            "",
            false,
            &empty_server_urls(),
            "Online",
            None,
            None,
            None,
            None,
        );
        assert_eq!(
            view.subtitles_text_color,
            Some(RgbaColor {
                r: 0x11,
                g: 0x22,
                b: 0x33,
                a: 0x44
            })
        );
        assert_eq!(
            view.subtitles_background_color,
            Some(RgbaColor {
                r: 0x55,
                g: 0x66,
                b: 0x77,
                a: 0x88
            })
        );
        assert_eq!(
            view.subtitles_outline_color,
            Some(RgbaColor {
                r: 0x99,
                g: 0xaa,
                b: 0xbb,
                a: 0xcc
            })
        );
    }

    #[tokio::test]
    async fn spatial_audio_mutator_drives_flag_and_playback_port() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let applied = Arc::new(std::sync::Mutex::new(Vec::new()));
        let controller = controller_for(
            &runtime,
            ui,
            Some(Arc::new(RecordingPlayback(Arc::clone(&applied)))),
        );

        controller.change_spatial_audio_mode("dolby-atmos");
        settle().await;
        assert!(
            applied
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty(),
            "an unknown mode must not reach the playback engine"
        );
        assert!(
            recorded(&events).is_empty(),
            "an unknown mode must not announce a status change"
        );

        controller.change_spatial_audio_mode("7.1 Virtual Surround");
        wait_for_settings(&runtime, |s| s.surround_sound).await;
        controller.change_spatial_audio_mode("Binaural HRTF");
        wait_for_settings(&runtime, |s| !s.surround_sound).await;

        assert_eq!(
            *applied
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            vec![
                SpatialAudioMode::SurroundMatrix,
                SpatialAudioMode::BinauralHrtf
            ],
            "only the surround-matrix mode sets the upstream surround flag"
        );
        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::SpatialAudioStatus(status) if status == "Applying spatial audio mode\u{2026}")
            })
        })
        .await;
    }

    #[tokio::test]
    async fn streaming_server_url_mutators_validate_and_sync_bucket() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);
        let default_url = "http://127.0.0.1:11470/";

        controller.select_streaming_server_url("not a url");
        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::CoreError(message) if message == "Invalid streaming server URL")
            })
        })
        .await;
        controller.select_streaming_server_url("ftp://127.0.0.1:11471");
        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::CoreError(message) if message == "Invalid streaming server URL: must use http or https")
            })
        })
        .await;
        settle().await;
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .profile
                .settings
                .streaming_server_url
                .to_string(),
            default_url,
            "rejected URLs must not replace the selected server"
        );

        controller.select_streaming_server_url("http://127.0.0.1:11471");
        wait_for_settings(&runtime, |s| {
            s.streaming_server_url.to_string() == "http://127.0.0.1:11471/"
        })
        .await;

        controller.add_streaming_server_url("http://127.0.0.1:11472");
        controller.add_streaming_server_url("garbage");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let items = runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .streaming_server_urls
                .items
                .clone();
            if items
                .keys()
                .any(|url| url.to_string() == "http://127.0.0.1:11472/")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "added server URL never entered the upstream bucket: {items:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        // Upstream bucket semantics: the default loopback URL can never
        // be deleted, even when explicitly requested.
        controller.delete_streaming_server_url(default_url);
        settle().await;
        assert!(
            runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .streaming_server_urls
                .items
                .keys()
                .any(|url| url.to_string() == default_url),
            "deleting the default server URL must keep it in the bucket"
        );

        controller.delete_streaming_server_url("http://127.0.0.1:11472");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let items = runtime
                .model()
                .expect("runtime model readable")
                .ctx
                .streaming_server_urls
                .items
                .clone();
            if !items
                .keys()
                .any(|url| url.to_string() == "http://127.0.0.1:11472/")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "deleted server URL stayed in the bucket: {items:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        // Deleting the currently selected URL resets the selection to
        // the upstream default instead of leaving a dangling endpoint.
        controller.delete_streaming_server_url("http://127.0.0.1:11471");
        wait_for_settings(&runtime, |s| {
            s.streaming_server_url.to_string() == default_url
        })
        .await;
    }

    #[tokio::test]
    async fn export_data_without_auth_reports_not_authenticated() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.export_data();

        let snapshot = wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::DataExportSynced(view) if !view.loading && view.state == Some(1))
            })
        })
        .await;
        assert!(
            snapshot.iter().any(|event| matches!(
                event,
                UiEvent::DataExportSynced(view)
                    if !view.loading && view.state == Some(1) && view.detail.as_deref() == Some("")
            )),
            "guests get the not-authenticated state, never a loading export: {snapshot:?}"
        );
    }

    #[tokio::test]
    async fn tidb_masked_key_is_ignored_and_show_toggles_emit_their_field() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_tidb_api_key("\u{2022}".repeat(12).as_str());
        settle().await;
        assert!(
            recorded(&events).is_empty(),
            "the masked-placeholder key must be a no-op, not stored as a real key"
        );

        controller.change_tidb_show_intro(false);
        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    UiEvent::TidbSettingsUpdated {
                        show_intro: false,
                        show_recap: true,
                        ..
                    }
                )
            })
        })
        .await;
        controller.change_tidb_show_recap(false);
        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    UiEvent::TidbSettingsUpdated {
                        show_recap: false,
                        show_intro: true,
                        ..
                    }
                )
            })
        })
        .await;
    }

    #[tokio::test]
    async fn video_engine_mutators_normalize_and_emit_updated_state() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.change_video_renderer("GPU");
        controller.change_hwdec_override("invalid-value");
        controller.change_display_resample_sync(true);
        controller.change_interpolation_mode("MOTION");
        controller.change_motion_strength(4.2);
        controller.change_dv_p7_el_fallback(true);
        controller.change_tone_mapping("BT.2390");
        controller.change_target_peak("203");
        controller.change_deband_preset("HIGH");
        controller.change_deinterlace_mode("off");
        controller.change_scaling_profile("fast");
        controller.change_audio_device("  pipewire/dac-1  ");
        controller.change_audio_passthrough_enabled(true);
        controller.change_audio_passthrough_codecs(&[
            "AC3".to_owned(),
            "bad".to_owned(),
            "eac3".to_owned(),
        ]);
        controller.change_audio_channels("5.1");
        controller.change_audio_normalize_downmix(true);
        controller.change_audio_loudness_preset("night");
        controller.change_volume_max(130);
        controller.change_audio_pitch_correction(false);
        controller.change_sub_ass_override("FORCE");
        controller.change_secondary_sub_scale(3.0);
        controller.change_secondary_sub_pos(120);
        controller.change_sub_hdr_peak("150");
        controller.change_sub_fix_timing(true);
        controller.change_cache_preset("large");
        controller.change_seek_precision("keyframe");
        controller.change_screenshot_format("jxl");
        controller.change_custom_shader_paths(&["  /shaders/a.glsl ".to_owned(), String::new()]);
        let rejected =
            controller.change_advanced_mpv_options(&["--vo=gpu".to_owned(), "gamma=3".to_owned()]);
        assert_eq!(rejected.len(), 1);
        assert!(rejected[0].contains("vo"));

        wait_for_events(&events, |events| {
            let views: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    UiEvent::VideoEngineSettingsUpdated(view) => Some(view),
                    _ => None,
                })
                .collect();
            views.len() == 29
        })
        .await;

        let views: Vec<_> = events
            .lock()
            .expect("events lock")
            .iter()
            .filter_map(|event| match event {
                UiEvent::VideoEngineSettingsUpdated(view) => Some(view.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(views[0].video_renderer, "gpu");
        assert_eq!(views[1].hwdec_override, "auto");
        assert!(views[2].display_resample_sync);
        assert_eq!(views[3].interpolation_mode, "motion");
        assert!((views[4].motion_strength - 1.0).abs() < f32::EPSILON);
        assert!(views[5].dv_p7_el_fallback);
        assert_eq!(views[6].tone_mapping, "bt.2390");
        assert_eq!(views[7].target_peak, "standard");
        assert_eq!(views[8].deband_preset, "high");
        assert_eq!(views[9].deinterlace_mode, "off");
        assert_eq!(views[10].scaling_profile, "battery");
        assert_eq!(views[11].audio_device, "pipewire/dac-1");
        assert!(views[12].audio_passthrough_enabled);
        assert_eq!(views[13].audio_passthrough_codecs, vec!["ac3", "eac3"]);
        assert_eq!(views[14].audio_channels, "5.1");
        assert!(views[15].audio_normalize_downmix);
        assert_eq!(views[16].audio_loudness_preset, "night");
        assert_eq!(views[17].volume_max, 150);
        assert!(!views[18].audio_pitch_correction);
        assert_eq!(views[19].sub_ass_override, "force");
        assert!((views[20].secondary_sub_scale - 2.0).abs() < f32::EPSILON);
        assert_eq!(views[21].secondary_sub_pos, 100);
        assert_eq!(views[22].sub_hdr_peak, "150");
        assert!(views[23].sub_fix_timing);
        assert_eq!(views[24].cache_preset, "large");
        assert_eq!(views[25].seek_precision, "keyframe");
        assert_eq!(views[26].screenshot_format, "jxl");
        assert_eq!(views[27].custom_shader_paths, vec!["/shaders/a.glsl"]);
        assert_eq!(views[28].advanced_mpv_options, vec!["gamma=3"]);
    }

    #[tokio::test]
    async fn refresh_logs_reports_engine_failure_instead_of_inventing_logs() {
        // No DB and no streaming server in this harness: the emitted
        // text must say retrieval failed, with no fabricated sections.
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        controller.refresh_logs();

        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::StreamingLogsText(text) if text.contains("Failed to retrieve engine logs."))
            })
        })
        .await;
        settle().await;
        for event in recorded(&events) {
            if let UiEvent::StreamingLogsText(text) = &event {
                assert!(
                    !text.contains("No engine logs available."),
                    "a failed fetch must not be dressed up as an empty-log success: {text}"
                );
            }
        }
    }

    // ---- streaming-server settings against a local HTTP test server ----

    #[derive(Clone)]
    struct CapturedRequest {
        method: String,
        path: String,
        body: String,
    }

    /// Minimal HTTP/1.1 test server speaking just enough of the
    /// upstream streaming-server contract: `GET /settings` answers in
    /// the `SettingsResponse` envelope stremio-core parses, `POST
    /// /settings` answers `{"success":true}` and records the body.
    /// `cacheRoot` is stateful so the cache-root flow (POST then GET)
    /// observes the new root exactly like against a real server.
    struct TestStreamingServer {
        base_url: String,
        requests: Arc<std::sync::Mutex<Vec<CapturedRequest>>>,
    }

    impl TestStreamingServer {
        fn post_settings_bodies(&self) -> Vec<serde_json::Value> {
            recorded_requests(&self.requests)
                .iter()
                .filter(|request| request.method == "POST" && request.path == "/settings")
                .filter_map(|request| serde_json::from_str(&request.body).ok())
                .collect()
        }
    }

    fn recorded_requests(
        requests: &Arc<std::sync::Mutex<Vec<CapturedRequest>>>,
    ) -> Vec<CapturedRequest> {
        requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one self-contained HTTP/1.1 test server in a single helper"
    )]
    fn start_test_streaming_server() -> TestStreamingServer {
        use std::io::{Read, Write};

        // IPv6 loopback on purpose: it can never collide with the
        // embedded server's authority, which the in-process transport
        // intercepts.
        let listener = std::net::TcpListener::bind("[::1]:0").expect("bind test server");
        let port = listener.local_addr().expect("test server addr").port();
        let base_url = format!("http://[::1]:{port}");
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let cache_root = Arc::new(std::sync::Mutex::new("/seeded-cache".to_owned()));
        let cache_size = Arc::new(std::sync::Mutex::new(Some(10_737_418_240.0)));

        let accept_requests = Arc::clone(&requests);
        let accept_cache_root = Arc::clone(&cache_root);
        let accept_cache_size = Arc::clone(&cache_size);
        let accept_base_url = base_url.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let requests = Arc::clone(&accept_requests);
                let cache_root = Arc::clone(&accept_cache_root);
                let cache_size = Arc::clone(&accept_cache_size);
                let base_url = accept_base_url.clone();
                std::thread::spawn(move || {
                    stream
                        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                        .expect("set read timeout");
                    let mut buffer: Vec<u8> = Vec::new();
                    let mut chunk = [0_u8; 4096];
                    let header_end = loop {
                        if let Some(end) =
                            buffer.windows(4).position(|window| window == b"\r\n\r\n")
                        {
                            break end;
                        }
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        }
                    };
                    let headers = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
                    let mut lines = headers.lines();
                    let request_line = lines.next().unwrap_or_default().to_owned();
                    let content_length = lines
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    let body_start = header_end + 4;
                    while buffer.len() < body_start + content_length {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let body = String::from_utf8_lossy(&buffer[body_start..]).into_owned();
                    let mut parts = request_line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_owned();
                    let path = parts.next().unwrap_or_default().to_owned();

                    let (status, payload) = match (method.as_str(), path.as_str()) {
                        ("GET", "/settings") => (
                            200,
                            serde_json::json!({
                                "baseUrl": format!("{base_url}/"),
                                "options": [],
                                "values": {
                                    "appPath": "/opt/stremio-server",
                                    "serverVersion": "9.9.9-test",
                                    "cacheRoot": *cache_root.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                                    "cacheSize": *cache_size.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                                    "proxyStreamsEnabled": true,
                                    "btMaxConnections": 55,
                                    "btHandshakeTimeout": 20000,
                                    "btRequestTimeout": 4000,
                                    "btDownloadSpeedSoftLimit": 2_621_440.0,
                                    "btDownloadSpeedHardLimit": 3_670_016.0,
                                    "btMinPeersForStable": 5,
                                    "remoteHttps": null,
                                    "transcodeProfile": null
                                }
                            })
                            .to_string(),
                        ),
                        ("POST", "/settings") => {
                            if let Ok(value) =
                                serde_json::from_str::<serde_json::Value>(&body)
                            {
                                if let Some(root) =
                                    value.get("cacheRoot").and_then(|root| root.as_str())
                                {
                                    *cache_root
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                        root.to_owned();
                                }
                                if let Some(size) = value.get("cacheSize") {
                                    *cache_size
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                        size.as_f64();
                                }
                            }
                            (200, "{\"success\":true}".to_owned())
                        }
                        _ => (404, "{\"error\":\"not found\"}".to_owned()),
                    };
                    // Record only after the POST side effects above have
                    // been stored, so tests waiting on a captured body
                    // also observe the stored state (concurrent POSTs
                    // from earlier steps cannot land afterwards).
                    requests
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(CapturedRequest { method, path, body });
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                });
            }
        });

        TestStreamingServer { base_url, requests }
    }

    async fn wait_for_post_body(
        server: &TestStreamingServer,
        predicate: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(body) = server
                .post_settings_bodies()
                .iter()
                .find(|body| predicate(body))
            {
                return body.clone();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for a matching POST /settings body; captured: {:?}",
                server.post_settings_bodies()
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[expect(
        clippy::too_many_lines,
        reason = "one server-backed sequence covers preset, endpoint, cache and cache-root updates"
    )]
    async fn streaming_mutators_post_upstream_wire_shape_and_preserve_other_fields() {
        let server = start_test_streaming_server();

        let mut profile = stremio_core::types::profile::Profile::default();
        profile.settings.streaming_server_url =
            url::Url::parse(&server.base_url).expect("valid test server url");
        let uid = profile.uid();
        let bucket = stremio_core::types::content_settings::ContentSettingsBucket::new(uid);
        let (model, effects) = crate::app_model::test_model_with_effects(profile, bucket);
        let (runtime, rx) = Runtime::<DesktopEnv, AppModel>::new(model, effects, 1_000);
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);

        let (ui, events) = recording_ui();
        let controller = controller_with_connector(
            &runtime,
            ui,
            Arc::new(AppServerConnector::new(server.base_url.clone())),
            None,
        );

        let seeded = wait_for_streaming_settings(&runtime, |settings| {
            settings.cache_root == "/seeded-cache" && settings.bt_max_connections == 55
        })
        .await;
        assert_eq!(seeded.cache_size, Some(10_737_418_240.0));
        assert!(seeded.proxy_streams_enabled);

        // Torrent preset: all six upstream preset fields change to the
        // Fast literals, everything else is preserved on the wire.
        controller.change_torrent_profile("Fast");
        let fast =
            wait_for_streaming_settings(&runtime, |settings| settings.bt_max_connections == 200)
                .await;
        assert_eq!(fast.bt_download_speed_hard_limit, 39_321_600.0);
        assert_eq!(fast.bt_download_speed_soft_limit, 4_194_304.0);
        assert_eq!(fast.bt_handshake_timeout, 20_000);
        assert_eq!(fast.bt_min_peers_for_stable, 10);
        assert_eq!(fast.bt_request_timeout, 4_000);
        assert_eq!(fast.cache_root, "/seeded-cache");
        assert_eq!(fast.cache_size, Some(10_737_418_240.0));
        assert!(fast.proxy_streams_enabled);

        let fast_body = wait_for_post_body(&server, |body| {
            body.get("btMaxConnections") == Some(&serde_json::json!(200))
        })
        .await;
        assert_eq!(fast_body["btDownloadSpeedHardLimit"], 39_321_600.0);
        assert_eq!(fast_body["btDownloadSpeedSoftLimit"], 4_194_304.0);
        assert_eq!(fast_body["btHandshakeTimeout"], 20_000);
        assert_eq!(fast_body["btRequestTimeout"], 4_000);
        assert_eq!(fast_body["btMinPeersForStable"], 10);
        assert_eq!(fast_body["cacheSize"], 10_737_418_240.0);
        assert_eq!(fast_body["proxyStreamsEnabled"], true);
        assert!(
            fast_body.get("cacheRoot").is_none(),
            "an unchanged cache root must not be re-sent: {fast_body}"
        );
        // Upstream serializes an absent remote endpoint as "" (its
        // empty-string-as-null convention), not JSON null.
        assert_eq!(fast_body["remoteHttps"], "");
        assert_eq!(fast_body["transcodeProfile"], serde_json::Value::Null);

        // Unknown presets are ignored entirely: no dispatch, no POST.
        let posts_before = server.post_settings_bodies().len();
        controller.change_torrent_profile("Ludicrous Speed");
        settle().await;
        assert_eq!(
            server.post_settings_bodies().len(),
            posts_before,
            "an unknown torrent profile must not reach the server"
        );
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .streaming_server
                .settings
                .ready()
                .expect("settings ready")
                .bt_max_connections,
            200
        );

        controller.change_streaming_https_endpoint("https://gw.example:443");
        wait_for_streaming_settings(&runtime, |settings| {
            settings.remote_https.as_deref() == Some("https://gw.example:443")
        })
        .await;
        let https_body = wait_for_post_body(&server, |body| {
            body.get("remoteHttps") == Some(&serde_json::json!("https://gw.example:443"))
        })
        .await;
        assert_eq!(https_body["btMaxConnections"], 200);

        controller.change_streaming_https_endpoint("Disabled");
        wait_for_streaming_settings(&runtime, |settings| settings.remote_https.is_none()).await;

        controller.change_streaming_transcode_profile("quicksync");
        wait_for_streaming_settings(&runtime, |settings| {
            settings.transcode_profile.as_deref() == Some("quicksync")
        })
        .await;
        controller.change_streaming_transcode_profile("");
        wait_for_streaming_settings(&runtime, |settings| settings.transcode_profile.is_none())
            .await;

        controller.change_proxy_streams_enabled(false);
        let after_proxy =
            wait_for_streaming_settings(&runtime, |settings| !settings.proxy_streams_enabled).await;
        // Let this POST land (and store) before the cache-size sequence:
        // concurrent core POSTs may otherwise arrive out of order.
        wait_for_post_body(&server, |body| {
            body.get("proxyStreamsEnabled") == Some(&serde_json::json!(false))
        })
        .await;
        assert_eq!(after_proxy.bt_max_connections, 200);
        assert_eq!(after_proxy.cache_size, Some(10_737_418_240.0));

        // Cache-size mapping at the boundaries, with the UI label the
        // settings page displays from the same call.
        // Each change is confirmed before the next is issued: the UI
        // label is only published once the server reports the new size.
        // Each expectation only accepts events recorded after the
        // offset captured before its edit, so a repeated label (the
        // second "Infinite") cannot pass on an earlier edit's event.
        let expect_cache_label = |label: &'static str, offset: usize| {
            let events = Arc::clone(&events);
            async move {
                // Matches the production confirmation budget; the shared
                // 10s event wait is too tight under parallel test load.
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                loop {
                    if recorded(&events).iter().skip(offset).any(
                        |event| matches!(event, UiEvent::TorrentCacheSize(text) if text == label),
                    ) {
                        return;
                    }
                    assert!(
                        std::time::Instant::now() < deadline,
                        "timed out waiting for cache size label {label}; recorded: {:?}",
                        recorded(&events)
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            }
        };
        let mut offset = recorded(&events).len();
        controller.apply_cache_settings(-1.0);
        wait_for_streaming_settings(&runtime, |settings| settings.cache_size.is_none()).await;
        expect_cache_label("Infinite", offset).await;
        offset = recorded(&events).len();
        controller.apply_cache_settings(0.0);
        wait_for_streaming_settings(&runtime, |settings| settings.cache_size == Some(0.0)).await;
        expect_cache_label("No Caching", offset).await;
        offset = recorded(&events).len();
        controller.apply_cache_settings(2.5);
        wait_for_streaming_settings(&runtime, |settings| {
            settings.cache_size == Some(2_684_354_560.0)
        })
        .await;
        expect_cache_label("2.5 GB", offset).await;
        // A large positive custom size stays a finite cap; only the
        // negative sentinel above selects Infinite.
        offset = recorded(&events).len();
        controller.apply_cache_settings(50.0);
        wait_for_streaming_settings(&runtime, |settings| {
            settings.cache_size == Some(53_687_091_200.0)
        })
        .await;
        expect_cache_label("50.0 GB", offset).await;
        controller.apply_cache_settings(49.5);
        wait_for_streaming_settings(&runtime, |settings| {
            settings.cache_size == Some(53_150_220_288.0)
        })
        .await;

        // A blank cache root is rejected before dispatch; a real one
        // goes through upstream's dedicated cache-root flow (POST of
        // exactly {"cacheRoot": ...}, then the new root is read back).
        controller.change_cache_root("   ");
        settle().await;
        assert!(
            server
                .post_settings_bodies()
                .iter()
                .all(|body| body.get("cacheRoot").is_none_or(|root| root != "   ")),
            "a blank cache root must never reach the server"
        );
        assert_eq!(
            runtime
                .model()
                .expect("runtime model readable")
                .streaming_server
                .settings
                .ready()
                .expect("settings ready")
                .cache_root,
            "/seeded-cache"
        );
        assert!(
            runtime
                .model()
                .expect("runtime model readable")
                .streaming_server
                .cache_root_update
                .is_none(),
            "a blank cache root must not start an update"
        );

        controller.change_cache_root("/tmp/new-cache");
        let root_body = wait_for_post_body(&server, |body| {
            body.get("cacheRoot") == Some(&serde_json::json!("/tmp/new-cache"))
        })
        .await;
        assert_eq!(
            root_body,
            serde_json::json!({ "cacheRoot": "/tmp/new-cache" }),
            "the cache-root flow posts only the new root"
        );
        let updated = wait_for_streaming_settings(&runtime, |settings| {
            settings.cache_root == "/tmp/new-cache"
        })
        .await;
        assert_eq!(updated.bt_max_connections, 200);
        assert_eq!(updated.cache_size, Some(53_150_220_288.0));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let update = runtime
                .model()
                .expect("runtime model readable")
                .streaming_server
                .cache_root_update
                .clone();
            if matches!(&update, Some(Loadable::Ready(root)) if root == "/tmp/new-cache") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "cache root update never completed; state: {update:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    // ---- connector-backed mutators against a fake ServerConnector ----

    /// Records every applied payload so tests can assert exactly what
    /// a mutator would POST to the streaming server, and serves the
    /// last applied payload back on the next read (like a real
    /// server), which is what makes chained mutators compose.
    struct FakeConnector {
        current: Arc<std::sync::Mutex<server_connector::SettingsPayload>>,
        applied: Arc<std::sync::Mutex<Vec<server_connector::SettingsPayload>>>,
        logs: server_connector::LogsSnapshot,
        fail_apply: bool,
        url: Option<String>,
    }

    impl FakeConnector {
        fn new(wire_json: &str) -> Self {
            Self {
                current: Arc::new(std::sync::Mutex::new(
                    serde_json::from_str(wire_json).expect("seed payload parses"),
                )),
                applied: Arc::new(std::sync::Mutex::new(Vec::new())),
                logs: server_connector::LogsSnapshot {
                    log_dir: String::new(),
                    current_human_log: None,
                    current_json_log: None,
                },
                fail_apply: false,
                url: None,
            }
        }

        fn with_url(mut self, url: &str) -> Self {
            self.url = Some(url.to_owned());
            self
        }

        fn with_apply_failure(mut self) -> Self {
            self.fail_apply = true;
            self
        }

        fn with_logs(mut self, current_human_log: &str) -> Self {
            self.logs.current_human_log = Some(current_human_log.to_owned());
            self
        }
    }

    #[async_trait::async_trait]
    impl ServerConnector for FakeConnector {
        fn server_url(&self) -> Option<String> {
            self.url.clone()
        }

        async fn get_settings_snapshot(
            &self,
        ) -> anyhow::Result<server_connector::SettingsSnapshot> {
            Ok(server_connector::SettingsSnapshot {
                settings: self.get_settings().await?,
                server_version: "9.9.9-test".to_owned(),
            })
        }

        async fn get_settings(&self) -> anyhow::Result<server_connector::SettingsPayload> {
            Ok(self
                .current
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone())
        }

        async fn apply_settings(
            &self,
            settings: server_connector::SettingsPayload,
        ) -> anyhow::Result<()> {
            if self.fail_apply {
                anyhow::bail!("simulated apply failure");
            }
            *self
                .current
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = settings.clone();
            self.applied
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(settings);
            Ok(())
        }

        async fn get_logs(&self) -> anyhow::Result<server_connector::LogsSnapshot> {
            Ok(self.logs.clone())
        }

        async fn get_current_log(&self) -> anyhow::Result<server_connector::CurrentLogTail> {
            Ok(server_connector::CurrentLogTail {
                path: None,
                // `with_logs` seeds the tail content through this field.
                content: self.logs.current_human_log.clone().unwrap_or_default(),
            })
        }

        async fn get_changelog(
            &self,
            _force: bool,
        ) -> anyhow::Result<server_connector::ChangelogPayload> {
            anyhow::bail!("changelog not served by the fake connector")
        }

        async fn export_diagnostics(&self) -> anyhow::Result<Vec<u8>> {
            anyhow::bail!("diagnostics not served by the fake connector")
        }
    }

    fn fake_connector_controller(
        runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
        ui: UiHandle,
        fake: FakeConnector,
    ) -> (
        SettingsController,
        Arc<std::sync::Mutex<Vec<server_connector::SettingsPayload>>>,
    ) {
        let applied = Arc::clone(&fake.applied);
        let connector: Arc<dyn ServerConnector> = Arc::new(fake);
        (
            controller_with_connector(runtime, ui, connector, None),
            applied,
        )
    }

    async fn wait_for_applied(
        applied: &Arc<std::sync::Mutex<Vec<server_connector::SettingsPayload>>>,
        count: usize,
    ) -> Vec<server_connector::SettingsPayload> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let snapshot = applied
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if snapshot.len() >= count {
                return snapshot;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {count} applied payloads; got {}",
                snapshot.len()
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    const SEEDED_STREAMING_SETTINGS: &str = r#"{
        "cacheRoot": "/data/cache",
        "cacheSize": 5368709120.0,
        "proxyStreamsEnabled": true,
        "btMaxConnections": 123,
        "btHandshakeTimeout": 20000,
        "btRequestTimeout": 4000,
        "btDownloadSpeedSoftLimit": 2621440.0,
        "btDownloadSpeedHardLimit": 3670016.0,
        "btMinPeersForStable": 5,
        "btEnableDht": true,
        "btEnablePex": false,
        "btEnableLsd": false,
        "btEncryptionMode": "allow",
        "btAnonymousMode": false,
        "btAllowMultipleConnectionsPerIp": false,
        "btListenInterfaces": "192.168.1.10",
        "btOutgoingInterfaces": "",
        "btOutgoingPort": 0,
        "btNumOutgoingPorts": 0,
        "btProxyType": "none",
        "btProxyHost": "proxy.example",
        "btProxyPort": 1080,
        "btProxyUsername": "alice",
        "btProxyPassword": "s3cret",
        "btProxyHostnames": true,
        "btProxyPeerConnections": false,
        "btProxyTrackerConnections": true,
        "btProxySendHostInConnect": false,
        "btValidateHttpsTrackers": true,
        "btSsrfMitigation": true,
        "autoUpdateEnabled": true,
        "updateChannel": "stable",
        "updateCheckIntervalHours": 6,
        "seedingEnabled": true
    }"#;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn connector_mutators_post_only_their_field_and_preserve_the_rest() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let (controller, applied) =
            fake_connector_controller(&runtime, ui, FakeConnector::new(SEEDED_STREAMING_SETTINGS));

        controller.change_seeding_enabled(false);
        wait_for_applied(&applied, 1).await;
        controller.change_dht_enabled(false);
        wait_for_applied(&applied, 2).await;
        controller.change_pex_enabled(true);
        wait_for_applied(&applied, 3).await;
        controller.change_lsd_enabled(true);
        wait_for_applied(&applied, 4).await;
        controller.change_bt_encryption_mode("Require");
        wait_for_applied(&applied, 5).await;
        controller.change_bt_proxy_type("SOCKS5 (Password)");
        wait_for_applied(&applied, 6).await;
        controller.change_bt_proxy_host(" new.example ");
        wait_for_applied(&applied, 7).await;
        controller.change_bt_proxy_port(9090);
        wait_for_applied(&applied, 8).await;
        controller.change_bt_proxy_username(" bob ");
        wait_for_applied(&applied, 9).await;
        controller.change_bt_proxy_password("n3w pass");
        wait_for_applied(&applied, 10).await;
        controller.change_bt_anonymous_mode(true);
        wait_for_applied(&applied, 11).await;
        controller.change_bt_allow_multiple_connections_per_ip(true);
        wait_for_applied(&applied, 12).await;
        controller.change_bt_validate_https_trackers(false);
        wait_for_applied(&applied, 13).await;
        controller.change_bt_ssrf_mitigation(false);
        wait_for_applied(&applied, 14).await;
        controller.change_bt_proxy_hostnames(false);
        wait_for_applied(&applied, 15).await;
        controller.change_bt_proxy_peer_connections(true);
        wait_for_applied(&applied, 16).await;
        controller.change_bt_proxy_tracker_connections(false);
        wait_for_applied(&applied, 17).await;
        controller.change_bt_proxy_send_host_in_connect(true);
        let payloads = wait_for_applied(&applied, 18).await;

        // The final payload must equal the seed with exactly the
        // fields above changed (canonical wire values included) and
        // nothing else - a mutator writing the wrong field, or a
        // read-modify-write dropping a field, breaks this equality.
        let expected: serde_json::Value = serde_json::from_str(
            r#"{
                "cacheRoot": "/data/cache",
                "cacheSize": 5368709120.0,
                "proxyStreamsEnabled": true,
                "btMaxConnections": 123,
                "btHandshakeTimeout": 20000,
                "btRequestTimeout": 4000,
                "btDownloadSpeedSoftLimit": 2621440.0,
                "btDownloadSpeedHardLimit": 3670016.0,
                "btMinPeersForStable": 5,
                "btEnableDht": false,
                "btEnablePex": true,
                "btEnableLsd": true,
                "btEncryptionMode": "require",
                "btAnonymousMode": true,
                "btAllowMultipleConnectionsPerIp": true,
                "btListenInterfaces": "192.168.1.10",
                "btOutgoingInterfaces": "",
                "btOutgoingPort": 0,
                "btNumOutgoingPorts": 0,
                "btProxyType": "socks5Password",
                "btProxyHost": "new.example",
                "btProxyPort": 9090,
                "btProxyUsername": "bob",
                "btProxyPassword": "n3w pass",
                "btProxyHostnames": false,
                "btProxyPeerConnections": true,
                "btProxyTrackerConnections": false,
                "btProxySendHostInConnect": true,
                "btValidateHttpsTrackers": false,
                "btSsrfMitigation": false,
                "autoUpdateEnabled": true,
                "updateChannel": "stable",
                "updateCheckIntervalHours": 6,
                "seedingEnabled": false
            }"#,
        )
        .expect("expected payload literal parses");
        assert_eq!(
            serde_json::to_value(&payloads[17]).expect("applied payload serializes"),
            expected
        );

        // Unknown labels fall back to the canonical defaults rather
        // than leaking UI strings onto the wire.
        controller.change_bt_encryption_mode("bogus-mode");
        let payloads = wait_for_applied(&applied, 19).await;
        assert_eq!(payloads[18].bt_encryption_mode, "allow");
        controller.change_bt_proxy_type("wireguard");
        let payloads = wait_for_applied(&applied, 20).await;
        assert_eq!(payloads[19].bt_proxy_type, "none");
        assert_eq!(payloads[19].bt_proxy_host, "new.example");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn combined_proxy_mutators_write_both_fields_in_one_payload() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, _events) = recording_ui();
        let (controller, applied) =
            fake_connector_controller(&runtime, ui, FakeConnector::new(SEEDED_STREAMING_SETTINGS));

        controller.change_bt_proxy_host_port(" new.example ", 9090);
        let payloads = wait_for_applied(&applied, 1).await;
        assert_eq!(payloads[0].bt_proxy_host, "new.example");
        assert_eq!(payloads[0].bt_proxy_port, 9090);
        assert_eq!(
            payloads[0].bt_proxy_username, "alice",
            "untouched fields preserved"
        );

        controller.change_bt_proxy_credentials(" bob ", "n3w pass");
        let payloads = wait_for_applied(&applied, 2).await;
        assert_eq!(payloads[1].bt_proxy_username, "bob");
        assert_eq!(payloads[1].bt_proxy_password, "n3w pass");
        assert_eq!(
            payloads[1].bt_proxy_host, "new.example",
            "previous save preserved"
        );
        assert_eq!(payloads[1].bt_proxy_port, 9090);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_connector_write_reports_error_and_resyncs_saved_values() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let (controller, applied) = fake_connector_controller(
            &runtime,
            ui,
            FakeConnector::new(SEEDED_STREAMING_SETTINGS).with_apply_failure(),
        );

        controller.change_bt_encryption_mode("Require");

        let snapshot = wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::CoreError(message) if message.contains("could not be saved"))
            }) && events.iter().any(|event| {
                matches!(event, UiEvent::StreamingServerConfigUpdated { bt_encryption_mode, .. } if bt_encryption_mode == "Allow")
            })
        })
        .await;
        let _ = snapshot;
        assert!(
            applied
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty(),
            "failed write must not be recorded as applied"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cache_size_change_reports_not_ready_without_publishing_new_size() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let controller = controller_for(&runtime, ui, None);

        // The test runtime's streaming-server settings stay Loading, so
        // dispatch is refused and no optimistic size may be published.
        controller.apply_cache_settings(2.0);

        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::CoreError(message) if message.contains("not ready"))
            })
        })
        .await;
        settle().await;
        assert!(
            !recorded(&events)
                .iter()
                .any(|event| matches!(event, UiEvent::TorrentCacheSize(_))),
            "no unconfirmed cache size may be displayed"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn connector_config_sync_projects_labels_and_derived_profile() {
        let (ui, events) = recording_ui();
        let fake = FakeConnector::new(
            r#"{
                "cacheRoot": "/data/cache",
                "cacheSize": 10737418240.0,
                "proxyStreamsEnabled": true,
                "btMaxConnections": 55,
                "btHandshakeTimeout": 20000,
                "btRequestTimeout": 4000,
                "btDownloadSpeedSoftLimit": 2621440.0,
                "btDownloadSpeedHardLimit": 3670016.0,
                "btMinPeersForStable": 5,
                "btEnableDht": true,
                "btEnablePex": false,
                "btEnableLsd": true,
                "btEncryptionMode": "require",
                "btAnonymousMode": true,
                "btAllowMultipleConnectionsPerIp": false,
                "btProxyType": "socks5Password",
                "btProxyHost": "proxy.example",
                "btProxyPort": 1080,
                "btProxyUsername": "alice",
                "btProxyPassword": "s3cret",
                "btProxyHostnames": true,
                "btProxyPeerConnections": false,
                "btProxyTrackerConnections": true,
                "btProxySendHostInConnect": false,
                "btValidateHttpsTrackers": false,
                "btSsrfMitigation": true,
                "seedingEnabled": true
            }"#,
        );
        let connector: Arc<dyn ServerConnector> = Arc::new(fake);
        spawn_streaming_server_config_sync_guarded(
            &Arc::new(std::sync::RwLock::new(connector)),
            ui,
        );

        let snapshot = wait_for_events(&events, |events| {
            events
                .iter()
                .any(|event| matches!(event, UiEvent::StreamingServerConfigUpdated { .. }))
        })
        .await;
        let Some(UiEvent::StreamingServerConfigUpdated {
            cache_size,
            cache_root,
            seeding,
            dht,
            pex,
            lsd,
            server_version,
            torrent_profile,
            proxy_streams_enabled,
            bt_encryption_mode,
            bt_anonymous_mode,
            bt_allow_multiple_connections_per_ip,
            bt_validate_https_trackers,
            bt_ssrf_mitigation,
            bt_proxy_type,
            bt_proxy_host,
            bt_proxy_port,
            bt_proxy_username,
            bt_proxy_password,
            bt_proxy_hostnames,
            bt_proxy_peer_connections,
            bt_proxy_tracker_connections,
            bt_proxy_send_host_in_connect,
        }) = snapshot
            .iter()
            .find(|event| matches!(event, UiEvent::StreamingServerConfigUpdated { .. }))
        else {
            panic!("expected a streaming config event in {snapshot:?}");
        };

        assert_eq!(cache_size, "10.0 GB");
        assert_eq!(cache_root, "/data/cache");
        assert!(*seeding);
        assert!(*dht);
        assert!(!*pex);
        assert!(*lsd);
        assert_eq!(server_version, "9.9.9-test");
        assert_eq!(torrent_profile, "Default");
        assert!(*proxy_streams_enabled);
        assert_eq!(bt_encryption_mode, "Require");
        assert!(*bt_anonymous_mode);
        assert!(!*bt_allow_multiple_connections_per_ip);
        assert!(!*bt_validate_https_trackers);
        assert!(*bt_ssrf_mitigation);
        assert_eq!(bt_proxy_type, "SOCKS5 (Password)");
        assert_eq!(bt_proxy_host, "proxy.example");
        assert_eq!(*bt_proxy_port, 1080);
        assert_eq!(bt_proxy_username, "alice");
        assert_eq!(bt_proxy_password, "s3cret");
        assert!(*bt_proxy_hostnames);
        assert!(!*bt_proxy_peer_connections);
        assert!(*bt_proxy_tracker_connections);
        assert!(!*bt_proxy_send_host_in_connect);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refresh_logs_surfaces_fake_engine_logs_on_success() {
        let runtime = runtime_for_profile(stremio_core::types::profile::Profile::default());
        let (ui, events) = recording_ui();
        let (controller, _applied) = fake_connector_controller(
            &runtime,
            ui,
            FakeConnector::new("{}").with_logs("engine exploded\nsecond line"),
        );

        controller.refresh_logs();

        wait_for_events(&events, |events| {
            events.iter().any(|event| {
                matches!(event, UiEvent::StreamingLogsText(text) if text.contains("engine exploded"))
            })
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn board_spotlight_catalog_toggle_caps_at_three_and_reset_clears() {
        let mut profile = stremio_core::types::profile::Profile::default();
        profile.addons.clear();
        profile.addons.push(crate::models::fixture_addon(
            "https://addon-a.example/manifest.json",
            "Addon A",
            serde_json::json!([
                {"id": "top", "type": "movie", "name": "Top Movies"},
                {"id": "top", "type": "series", "name": "Top Series"},
                {"id": "anime", "type": "anime", "name": "Top Anime"},
                {"id": "indie", "type": "movie", "name": "Indie Movies"}
            ]),
        ));
        let runtime = runtime_for_profile(profile);
        let (ui, _events) = recording_ui();
        let (controller, _applied) =
            fake_connector_controller(&runtime, ui, FakeConnector::new("{}"));

        // Starting from empty (defaults: movie/top + series/top), toggling anime adds it as the 3rd pick.
        controller.toggle_board_spotlight_catalog(
            "https://addon-a.example/manifest.json",
            "anime",
            "anime",
        );
        let settings = wait_for_settings(&runtime, |s| s.board_spotlight.catalogs.len() == 3).await;
        assert_eq!(settings.board_spotlight.catalogs[0].path.r#type, "movie");
        assert_eq!(settings.board_spotlight.catalogs[1].path.r#type, "series");
        assert_eq!(settings.board_spotlight.catalogs[2].path.id, "anime");

        // Attempting to add a 4th pick is rejected (max 3).
        controller.toggle_board_spotlight_catalog(
            "https://addon-a.example/manifest.json",
            "movie",
            "indie",
        );
        settle().await;
        {
            let model = runtime.model().expect("model");
            assert_eq!(model.ctx.profile.settings.board_spotlight.catalogs.len(), 3);
        }

        // Toggling an existing pick removes it.
        controller.toggle_board_spotlight_catalog(
            "https://addon-a.example/manifest.json",
            "series",
            "top",
        );
        let settings = wait_for_settings(&runtime, |s| s.board_spotlight.catalogs.len() == 2).await;
        assert!(
            settings
                .board_spotlight
                .catalogs
                .iter()
                .all(|req| req.path.r#type != "series")
        );

        // Removing down to a single pick works, but the final pick
        // cannot be toggled off (an empty list would mean defaults).
        controller.toggle_board_spotlight_catalog(
            "https://addon-a.example/manifest.json",
            "anime",
            "anime",
        );
        wait_for_settings(&runtime, |s| s.board_spotlight.catalogs.len() == 1).await;
        controller.toggle_board_spotlight_catalog(
            "https://addon-a.example/manifest.json",
            "movie",
            "top",
        );
        settle().await;
        {
            let model = runtime.model().expect("model");
            assert_eq!(
                model.ctx.profile.settings.board_spotlight.catalogs.len(),
                1,
                "the final selected catalog must survive a toggle-off attempt"
            );
        }

        // Reset clears custom picks back to empty.
        controller.reset_board_spotlight_catalogs();
        wait_for_settings(&runtime, |s| s.board_spotlight.catalogs.is_empty()).await;

        // Show catalog rows setter updates profile settings.
        controller.change_board_spotlight_show_catalog_rows(false);
        wait_for_settings(&runtime, |s| !s.board_spotlight.show_catalog_rows).await;
    }

    #[test]
    fn board_catalogs_projection_marks_defaults_previews_and_dedupes() {
        use stremio_core::{
            models::{
                board_catalogs::{BoardCatalogs, Selected},
                common::{Loadable, ResourceLoadable},
            },
            types::{
                addon::{ResourcePath, ResourceRequest},
                content_settings::ContentSettingsBucket,
                profile::Profile,
                resource::MetaItemPreview,
            },
        };

        let mut profile = Profile::default();
        profile.addons.clear();
        let addon = crate::models::fixture_addon(
            "https://addon-bc.example/manifest.json",
            "Addon BC",
            serde_json::json!([
                {"id": "top", "type": "movie", "name": "Top Movies"},
                {"id": "top", "type": "series", "name": "Top Series"}
            ]),
        );
        profile.addons.push(addon.clone());
        let movie_req = ResourceRequest {
            base: addon.transport_url,
            path: ResourcePath {
                resource: "catalog".to_owned(),
                r#type: "movie".to_owned(),
                id: "top".to_owned(),
                extra: vec![],
            },
        };
        let item: MetaItemPreview = serde_json::from_value(serde_json::json!({
            "id": "tt99",
            "type": "movie",
            "name": "Hero Title",
            "background": "https://img.example/hero-bg.jpg",
            "logo": "https://img.example/hero-logo.png"
        }))
        .expect("meta");
        let board_catalogs = BoardCatalogs {
            selected: Some(Selected { all: false }),
            catalogs: vec![ResourceLoadable {
                request: movie_req,
                content: Some(Loadable::Ready(vec![item])),
            }],
        };
        let content_settings = ContentSettingsBucket::new(None);

        clear_board_catalogs_sync_state();
        let view = build_board_catalogs_sync(&board_catalogs, &profile, &content_settings)
            .expect("first projection emits");
        assert!(view.loaded);
        assert!(!view.loaded_all);
        assert_eq!(view.max_catalogs, 3);
        assert!(!view.has_custom_catalogs);
        assert_eq!(
            view.preview_background_url,
            "https://img.example/hero-bg.jpg"
        );
        assert_eq!(view.preview_logo_url, "https://img.example/hero-logo.png");
        assert_eq!(view.preview_name, "Hero Title");
        assert_eq!(view.preview_count, 1);

        let movie_entry = view
            .catalogs
            .iter()
            .find(|c| c.catalog_type == "movie")
            .expect("movie entry");
        assert!(movie_entry.selected);
        assert_eq!(movie_entry.selected_index, 0);
        assert!(movie_entry.is_default);
        assert_eq!(movie_entry.preview_count, 1);

        assert!(
            build_board_catalogs_sync(&board_catalogs, &profile, &content_settings).is_none(),
            "identical projection is deduplicated"
        );
    }

    fn settings_test_runtime(
        profile: stremio_core::types::profile::Profile,
    ) -> Arc<Runtime<DesktopEnv, AppModel>> {
        let bucket =
            stremio_core::types::content_settings::ContentSettingsBucket::new(profile.uid());
        let model = crate::app_model::test_model(profile, bucket);
        let (runtime, rx) = Runtime::<DesktopEnv, _>::new(model, vec![], 16);
        std::mem::forget(rx);
        Arc::new(runtime)
    }

    fn signed_in_settings_profile() -> stremio_core::types::profile::Profile {
        use stremio_core::types::profile::{Auth, AuthKey, User};
        let user: User = serde_json::from_value(serde_json::json!({
            "_id": "user-1",
            "email": "viewer@example.com",
            "lastModified": "2024-01-01T00:00:00Z",
            "dateRegistered": "2024-01-01T00:00:00Z",
            "gdpr_consent": {"tos": true, "privacy": true, "marketing": false}
        }))
        .expect("user fixture");
        let mut profile = stremio_core::types::profile::Profile {
            auth: Some(Auth {
                key: AuthKey("key".to_owned()),
                user,
            }),
            ..stremio_core::types::profile::Profile::default()
        };
        profile.settings.binge_watching = false;
        profile.settings.hide_spoilers = false;
        profile.settings.hardware_decoding = true;
        profile
    }

    #[test]
    fn settings_write_after_identity_change_applies_to_the_new_profile() {
        use std::sync::atomic::{AtomicBool, Ordering};

        use stremio_core::runtime::msg::Action;

        let runtime = settings_test_runtime(signed_in_settings_profile());
        let interleaved = Arc::new(AtomicBool::new(false));
        let competing_done = Arc::clone(&interleaved);
        let runtime_in_write = Arc::clone(&runtime);

        // The closure runs between the helper's clone of the outgoing
        // profile's settings and its dispatch — exactly where a profile
        // switch completing on another thread would land. The competing
        // writer installs the guest profile with hardware decoding off.
        update_profile_settings(&runtime, move |settings| {
            settings.binge_watching = true;
            if !competing_done.swap(true, Ordering::SeqCst) {
                runtime_in_write.dispatch(RuntimeAction {
                    field: Some(AppModelField::Ctx),
                    action: Action::Ctx(stremio_core::runtime::msg::ActionCtx::Logout),
                });
                let mut guest_settings = runtime_in_write
                    .model()
                    .expect("model readable")
                    .ctx
                    .profile
                    .settings
                    .clone();
                guest_settings.hardware_decoding = false;
                runtime_in_write.dispatch(RuntimeAction {
                    field: Some(AppModelField::Ctx),
                    action: Action::Ctx(stremio_core::runtime::msg::ActionCtx::UpdateSettings(
                        guest_settings,
                    )),
                });
            }
        });

        let settings = runtime
            .model()
            .expect("model readable")
            .ctx
            .profile
            .settings
            .clone();
        assert!(
            !settings.hardware_decoding,
            "the competing post-switch write must survive, not be overwritten by the stale clone"
        );
        assert!(
            settings.binge_watching,
            "the user's toggle is re-applied onto the now-live settings"
        );
        assert!(interleaved.load(Ordering::SeqCst));
    }

    #[test]
    fn overlapping_settings_writers_do_not_lose_each_others_fields() {
        use std::sync::mpsc;

        let runtime = settings_test_runtime(signed_in_settings_profile());
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();

        let runtime_first = Arc::clone(&runtime);
        let first = std::thread::spawn(move || {
            update_profile_settings(&runtime_first, move |settings| {
                settings.binge_watching = true;
                let _ = started_tx.send(());
                // Hold the write open while the second writer runs: its
                // clone must not be taken from the pre-first-write settings.
                let _ = release_rx.recv();
            });
        });
        started_rx.recv().expect("first writer started");

        let runtime_second = Arc::clone(&runtime);
        let second = std::thread::spawn(move || {
            update_profile_settings(&runtime_second, move |settings| {
                settings.hide_spoilers = true;
            });
        });
        // Give the second writer its chance to clone/dispatch, then let
        // the first writer finish.
        std::thread::sleep(std::time::Duration::from_millis(100));
        let _ = release_tx.send(());
        first.join().expect("first writer finished");
        second.join().expect("second writer finished");

        let settings = runtime
            .model()
            .expect("model readable")
            .ctx
            .profile
            .settings
            .clone();
        assert!(settings.binge_watching, "first writer's field survives");
        assert!(
            settings.hide_spoilers,
            "second writer's field survives the overlapping first write"
        );
    }

    #[tokio::test]
    async fn interface_language_write_skipped_when_profile_changes_before_it_lands() {
        use stremio_core::runtime::msg::{Action, ActionCtx};

        let runtime = settings_test_runtime(signed_in_settings_profile());
        let (controller, _bootstrap) = SettingsController::new(
            Arc::clone(&runtime),
            crate::config::AppConfig::default(),
            crate::ui::UiHandle::noop(),
            None,
        );

        controller.change_interface_language("Deutsch");
        // The identity changes before the spawned write is scheduled
        // (current-thread runtime: queued until the test awaits).
        runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Ctx),
            action: Action::Ctx(ActionCtx::Logout),
        });
        // Capture the guest locale before the spawned write can land,
        // so the post-sleep equality check proves the write never
        // touched the guest (not merely that it is not Deutsch).
        let guest_language = runtime
            .model()
            .expect("model readable")
            .ctx
            .profile
            .settings
            .interface_language
            .clone();
        assert_ne!(
            guest_language, "de-DE",
            "the guest locale must not already be the previous profile's target language"
        );
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;

        let language = runtime
            .model()
            .expect("model readable")
            .ctx
            .profile
            .settings
            .interface_language
            .clone();
        assert_eq!(
            language, guest_language,
            "a language change made under the previous profile must not land on the guest profile"
        );
    }
}
