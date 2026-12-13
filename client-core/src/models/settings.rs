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
    models::{common::Loadable, data_export::DataExport},
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionCtx, ActionLoad, ActionStreamingServer},
    },
    types::{
        profile::Settings as ProfileSettings, server_urls::ServerUrlsBucket,
        streaming_server::Settings as StreamingServerSettings,
    },
};

use crate::{
    app_model::{AppModel, AppModelField},
    config::{AppConfig, RgbaColor, parse_rgba_hex},
    ui::{DataExportSyncView, SettingsSyncView, UiEvent, UiHandle},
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

pub fn update_profile_settings(
    runtime: &Arc<Runtime<DesktopEnv, AppModel>>,
    update: impl FnOnce(&mut ProfileSettings),
) {
    let Ok(model) = runtime.model() else {
        return;
    };
    let mut settings = model.ctx.profile.settings.clone();
    drop(model);
    update(&mut settings);
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::Ctx),
        action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
    });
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
        None => "Infinite".to_owned(),
        Some(bytes) if bytes <= 0.0 => "No Caching".to_owned(),
        Some(bytes) if bytes >= 1024.0 * 1024.0 * 1024.0 * 1024.0 => "Infinite".to_owned(),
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
) {
    let Ok(model) = runtime.model() else {
        return;
    };
    let Loadable::Ready(mut settings) = model.streaming_server.settings.clone() else {
        return;
    };
    drop(model);
    update(&mut settings);
    runtime.dispatch(RuntimeAction {
        field: Some(AppModelField::StreamingServer),
        action: Action::StreamingServer(ActionStreamingServer::UpdateSettings(settings)),
    });
}

/// Controller managing user profile settings, streaming server settings, and spatial audio configuration.
#[derive(Clone)]
pub struct SettingsController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    ui: UiHandle,
    config: AppConfig,
    connector: Arc<std::sync::RwLock<Arc<AppServerConnector>>>,
    playback: Option<Arc<dyn PlaybackSettingsPort>>,
}

impl_opaque_debug!(SettingsController);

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
        let connector = Arc::new(std::sync::RwLock::new(Arc::new(AppServerConnector::new(
            server_url,
        ))));

        let bootstrap = SettingsBootstrapView {
            interface_language_options: interface_language_options(),
            spatial_audio_mode_label: spatial_audio_mode_label(initial_spatial_audio_mode)
                .to_owned(),
            spatial_audio_status: "Checking spatial audio support…".to_owned(),
            tidb_show_intro: config.tidb_show_intro,
            tidb_show_recap: config.tidb_show_recap,
            tidb_show_credits: config.tidb_show_credits,
            tidb_show_preview: config.tidb_show_preview,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            build_version: env!("STREMIO_BUILD_VERSION").to_owned(),
        };

        let controller = Self {
            runtime,
            ui,
            config,
            connector,
            playback,
        };
        controller
            .ui
            .emit(UiEvent::SettingsBootstrapped(bootstrap.clone()));
        controller.spawn_initial_sync(initial_spatial_audio_mode);

        (controller, bootstrap)
    }

    fn current_connector(&self) -> Arc<AppServerConnector> {
        Arc::clone(
            &self
                .connector
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    fn set_connector_url(&self, url: String) {
        let mut guard = self
            .connector
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Arc::new(AppServerConnector::new(url));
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
            let conn = self.current_connector();
            let ui = self.ui.clone();
            spawn_streaming_server_config_sync(conn, ui);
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
        }
    }

    pub fn apply_cache_settings(&self, val_gb: f32) {
        let bytes = if val_gb < 0.0 || val_gb >= 50.0 {
            None
        } else if val_gb == 0.0 {
            Some(0.0)
        } else {
            Some(f64::from(val_gb) * 1024.0 * 1024.0 * 1024.0)
        };
        update_streaming_server_settings(&self.runtime, move |settings| {
            settings.cache_size = bytes;
        });
        let cache_size_str = format_cache_size(bytes);
        self.ui
            .emit(UiEvent::TorrentCacheSize(cache_size_str.clone()));
        tokio::spawn(async move {
            let _ =
                crate::db::insert_log("INFO", &format!("Cache size adjusted to: {cache_size_str}"))
                    .await;
        });
    }

    pub fn change_interface_language(&self, lang: &str) {
        let rt = Arc::clone(&self.runtime);
        let lang = interface_language_code(lang);
        tokio::spawn(async move {
            let _ = crate::db::set_setting("interface_language", &lang).await;
            let _ =
                crate::db::insert_log("INFO", &format!("Interface language changed to: {lang}"))
                    .await;
            if let Ok(model) = rt.model() {
                let mut settings = model.ctx.profile.settings.clone();
                settings.interface_language = lang;
                drop(model);
                rt.dispatch(RuntimeAction {
                    field: None,
                    action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
                });
            }
        });
    }

    pub fn change_subtitles_language(&self, lang: &str) {
        let rt = Arc::clone(&self.runtime);
        let lang = language_code(lang);
        tokio::spawn(async move {
            let _ = crate::db::set_setting("subtitles_language", &lang).await;
            let _ =
                crate::db::insert_log("INFO", &format!("Subtitles language changed to: {lang}"))
                    .await;
            if let Ok(model) = rt.model() {
                let mut settings = model.ctx.profile.settings.clone();
                settings.subtitles_language = Some(lang);
                drop(model);
                rt.dispatch(RuntimeAction {
                    field: None,
                    action: Action::Ctx(ActionCtx::UpdateSettings(settings)),
                });
            }
        });
    }

    pub fn change_torrent_profile(&self, profile: &str) {
        let Some(preset) = find_torrent_profile_preset(profile) else {
            return;
        };
        update_streaming_server_settings(&self.runtime, move |settings| {
            settings.bt_download_speed_hard_limit = preset.bt_download_speed_hard_limit;
            settings.bt_download_speed_soft_limit = preset.bt_download_speed_soft_limit;
            settings.bt_handshake_timeout = preset.bt_handshake_timeout;
            settings.bt_max_connections = preset.bt_max_connections;
            settings.bt_min_peers_for_stable = preset.bt_min_peers_for_stable;
            settings.bt_request_timeout = preset.bt_request_timeout;
        });
        tokio::spawn(async move {
            let _ = crate::db::insert_log(
                "INFO",
                &format!("Torrent connections profile set to: {}", preset.label),
            )
            .await;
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
            update_profile_settings(&self.runtime, |settings| settings.subtitles_font = value);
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
            .then_some(value);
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
        if let Ok(url) = url::Url::parse(value.trim()) {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::AddServerUrl(url)),
            });
        }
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
        update_profile_settings(&self.runtime, move |settings| {
            settings.streaming_server_url = url;
        });
        self.set_connector_url(url_str);
        spawn_streaming_server_config_sync(self.current_connector(), self.ui.clone());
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
        spawn_streaming_server_config_sync(self.current_connector(), self.ui.clone());
    }

    pub fn delete_streaming_server_url(&self, value: &str) {
        if let Ok(url) = url::Url::parse(value.trim()) {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Ctx),
                action: Action::Ctx(ActionCtx::DeleteServerUrl(url)),
            });
        }
    }

    pub fn change_cache_root(&self, value: &str) {
        let trimmed = value.trim().to_owned();
        if trimmed.is_empty() {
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
        let conn = self.current_connector();
        let ui = self.ui.clone();
        tokio::spawn(async move {
            let _ = crate::db::insert_log(
                "INFO",
                &format!("Streaming cache directory changed to: {trimmed}"),
            )
            .await;
            spawn_streaming_server_config_sync(conn, ui);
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

    pub fn change_interface_scale(&self, value: u8) {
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
        update_streaming_server_settings(&self.runtime, |settings| {
            settings.remote_https =
                (!value.is_empty() && !value.eq_ignore_ascii_case("disabled")).then_some(value);
        });
    }

    pub fn change_streaming_transcode_profile(&self, value: &str) {
        let value = value.trim().to_owned();
        update_streaming_server_settings(&self.runtime, |settings| {
            settings.transcode_profile =
                (!value.is_empty() && !value.eq_ignore_ascii_case("disabled")).then_some(value);
        });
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
        let conn = self.current_connector();
        tokio::spawn(async move {
            let _ =
                crate::db::insert_log("INFO", &format!("Torrent seeding changed to: {enabled}"))
                    .await;
            if let Ok(mut settings) = conn.get_settings().await {
                settings.seeding_enabled = enabled;
                let _ = conn.apply_settings(settings).await;
            }
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_dht_enabled(&self, enabled: bool) {
        let conn = self.current_connector();
        tokio::spawn(async move {
            let _ =
                crate::db::insert_log("INFO", &format!("DHT network changed to: {enabled}")).await;
            if let Ok(mut settings) = conn.get_settings().await {
                settings.bt_enable_dht = enabled;
                let _ = conn.apply_settings(settings).await;
            }
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_pex_enabled(&self, enabled: bool) {
        let conn = self.current_connector();
        tokio::spawn(async move {
            let _ =
                crate::db::insert_log("INFO", &format!("PEX network changed to: {enabled}")).await;
            if let Ok(mut settings) = conn.get_settings().await {
                settings.bt_enable_pex = enabled;
                let _ = conn.apply_settings(settings).await;
            }
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_lsd_enabled(&self, enabled: bool) {
        let conn = self.current_connector();
        tokio::spawn(async move {
            let _ =
                crate::db::insert_log("INFO", &format!("LSD network changed to: {enabled}")).await;
            if let Ok(mut settings) = conn.get_settings().await {
                settings.bt_enable_lsd = enabled;
                let _ = conn.apply_settings(settings).await;
            }
        });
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

            if let Ok(logs) = conn.get_logs().await {
                let content = logs
                    .current_human_log
                    .unwrap_or_else(|| "No engine logs available.".to_owned());
                logs_combined.push_str("--- Streaming Server Engine Logs ---\n");
                logs_combined.push_str(&content);
            } else {
                logs_combined.push_str(
                    "--- Streaming Server Engine Logs ---\nFailed to retrieve engine logs.",
                );
            }

            ui.emit(UiEvent::StreamingLogsText(logs_combined));
        });
    }

    pub fn open_logs_folder(&self) {
        let conn = self.current_connector();
        tokio::spawn(async move {
            if let Ok(logs) = conn.get_logs().await {
                let path = logs.log_dir;
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("explorer").arg(&path).spawn();
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
                }
            }
        });
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_proxy_streams_enabled(&self, enabled: bool) {
        update_streaming_server_settings(&self.runtime, move |settings| {
            settings.proxy_streams_enabled = enabled;
        });
        tokio::spawn(async move {
            let _ = crate::db::insert_log("INFO", &format!("Proxy streams changed to: {enabled}"))
                .await;
        });
    }

    pub fn change_bt_encryption_mode(&self, mode: &str) {
        let canonical = encryption_mode_canonical(mode).to_owned();
        update_connector_settings(
            &self.connector,
            format!("BitTorrent encryption mode changed to: {canonical}"),
            move |settings| settings.bt_encryption_mode = canonical,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_anonymous_mode(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent anonymous mode changed to: {enabled}"),
            move |settings| settings.bt_anonymous_mode = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_allow_multiple_connections_per_ip(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent multiple connections per IP changed to: {enabled}"),
            move |settings| settings.bt_allow_multiple_connections_per_ip = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_validate_https_trackers(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent validate HTTPS trackers changed to: {enabled}"),
            move |settings| settings.bt_validate_https_trackers = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_ssrf_mitigation(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent SSRF mitigation changed to: {enabled}"),
            move |settings| settings.bt_ssrf_mitigation = enabled,
        );
    }

    pub fn change_bt_proxy_type(&self, proxy_type: &str) {
        let canonical = proxy_type_canonical(proxy_type).to_owned();
        update_connector_settings(
            &self.connector,
            format!("BitTorrent proxy type changed to: {canonical}"),
            move |settings| settings.bt_proxy_type = canonical,
        );
    }

    pub fn change_bt_proxy_host(&self, host: &str) {
        let host = host.trim().to_owned();
        update_connector_settings(
            &self.connector,
            "BitTorrent proxy host updated".to_owned(),
            move |settings| settings.bt_proxy_host = host,
        );
    }

    pub fn change_bt_proxy_port(&self, port: u16) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent proxy port changed to: {port}"),
            move |settings| settings.bt_proxy_port = port,
        );
    }

    pub fn change_bt_proxy_username(&self, username: &str) {
        let username = username.trim().to_owned();
        update_connector_settings(
            &self.connector,
            "BitTorrent proxy username updated".to_owned(),
            move |settings| settings.bt_proxy_username = username,
        );
    }

    pub fn change_bt_proxy_password(&self, password: &str) {
        let password = password.to_owned();
        update_connector_settings(
            &self.connector,
            "BitTorrent proxy password updated".to_owned(),
            move |settings| settings.bt_proxy_password = password,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_hostnames(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent proxy hostnames changed to: {enabled}"),
            move |settings| settings.bt_proxy_hostnames = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_peer_connections(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent proxy peer connections changed to: {enabled}"),
            move |settings| settings.bt_proxy_peer_connections = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_tracker_connections(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
            format!("BitTorrent proxy tracker connections changed to: {enabled}"),
            move |settings| settings.bt_proxy_tracker_connections = enabled,
        );
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "the native settings API exposes this preference as a binary setting"
    )]
    pub fn change_bt_proxy_send_host_in_connect(&self, enabled: bool) {
        update_connector_settings(
            &self.connector,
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

fn spawn_streaming_server_config_sync(conn: Arc<AppServerConnector>, ui: UiHandle) {
    tokio::spawn(async move {
        if let Ok(snapshot) = conn.get_settings_snapshot().await {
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
    });
}

fn update_connector_settings(
    connector: &Arc<std::sync::RwLock<Arc<AppServerConnector>>>,
    log_msg: String,
    mutate: impl FnOnce(&mut server_connector::SettingsPayload) + Send + 'static,
) {
    let conn = Arc::clone(
        &connector
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    tokio::spawn(async move {
        let _ = crate::db::insert_log("INFO", &log_msg).await;
        if let Ok(mut settings) = conn.get_settings().await {
            mutate(&mut settings);
            let _ = conn.apply_settings(settings).await;
        }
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
                    tracing::error!(%error, %url, "failed to open data export");
                    DataExportSyncView {
                        loading: false,
                        state: Some(4),
                        detail: Some(url.as_str().to_owned()),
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
        assert_eq!(format_cache_size(Some(1024.0_f64.powi(4))), "Infinite");
        assert_eq!(format_cache_size(Some(2.0 * 1024.0_f64.powi(3))), "2.0 GB");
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
}
