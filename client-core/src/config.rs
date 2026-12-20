use serde::{Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};

static APP_CONFIG: OnceLock<RwLock<AppConfig>> = OnceLock::new();

pub const DEFAULT_VIDEO_RENDERER: &str = "gpu-next";
pub const DEFAULT_HWDEC_OVERRIDE: &str = "auto";

/// Normalizes a persisted or user-supplied video renderer name to a supported value.
#[must_use]
pub fn normalize_video_renderer(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "gpu" => "gpu",
        _ => DEFAULT_VIDEO_RENDERER,
    }
}

/// Normalizes a persisted or user-supplied hardware decoder override to a supported value.
#[must_use]
pub fn normalize_hwdec_override(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "vaapi" => "vaapi",
        "vaapi-copy" => "vaapi-copy",
        "nvdec" => "nvdec",
        "nvdec-copy" => "nvdec-copy",
        "d3d11va" => "d3d11va",
        "d3d11va-copy" => "d3d11va-copy",
        "no" | "off" | "software" | "none" => "no",
        _ => DEFAULT_HWDEC_OVERRIDE,
    }
}

/// `Debug` is hand-written below: `tidb_api_key` must never render.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "configuration persists independent user-facing binary preferences"
)]
pub struct AppConfig {
    pub config_version: u32,
    pub server_url: String,
    pub active_tab: i32,
    pub auto_launch_player: bool,
    pub torrent_port: u16,
    pub hardware_acceleration: bool,
    pub tidb_api_key: String,
    pub tidb_show_intro: bool,
    pub tidb_show_recap: bool,
    pub tidb_show_credits: bool,
    pub tidb_show_preview: bool,
    pub shaders_enabled: bool,
    pub active_shader_preset: u8,
    pub home_row_order: Vec<String>,
    pub custom_titlebar: bool,
    pub video_renderer: String,
    pub hwdec_override: String,
    pub display_resample_sync: bool,
    pub motion_interpolation: bool,
    pub dv_p7_el_fallback: bool,
    pub battery_scaling_profile: bool,
}

impl std::fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppConfig").finish_non_exhaustive()
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 4,
            server_url: "http://127.0.0.1:11470".to_string(),
            active_tab: 0,
            auto_launch_player: true,
            torrent_port: 11470,
            hardware_acceleration: true,
            tidb_api_key: String::new(),
            tidb_show_intro: true,
            tidb_show_recap: true,
            tidb_show_credits: true,
            tidb_show_preview: true,
            shaders_enabled: true,
            active_shader_preset: 0,
            home_row_order: Vec::new(),
            custom_titlebar: true,
            video_renderer: DEFAULT_VIDEO_RENDERER.to_string(),
            hwdec_override: DEFAULT_HWDEC_OVERRIDE.to_string(),
            display_resample_sync: false,
            motion_interpolation: false,
            dv_p7_el_fallback: false,
            battery_scaling_profile: false,
        }
    }
}

impl AppConfig {
    fn migrate(&mut self) -> bool {
        let original_version = self.config_version;
        let mut changed = false;

        if self.config_version < 1 {
            self.config_version = 1;
        }
        if self.config_version < 2 {
            self.config_version = 2;
        }
        if self.config_version < 3 {
            self.config_version = 3;
        }
        if self.config_version < 4 {
            self.config_version = 4;
        }

        let normalized_renderer = normalize_video_renderer(&self.video_renderer);
        if self.video_renderer != normalized_renderer {
            self.video_renderer = normalized_renderer.to_owned();
            changed = true;
        }
        let normalized_hwdec = normalize_hwdec_override(&self.hwdec_override);
        if self.hwdec_override != normalized_hwdec {
            self.hwdec_override = normalized_hwdec.to_owned();
            changed = true;
        }

        changed || self.config_version != original_version
    }
}

/// Corrupt-config backup with the API key removed (the raw row may carry
/// a legacy `tidb_api_key`).
fn redacted_config_backup(raw: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(mut value) => {
            if let Some(obj) = value.as_object_mut() {
                obj.remove("tidb_api_key");
            }
            serde_json::to_string(&value).unwrap_or_else(|_| "<unparsable config>".to_owned())
        }
        Err(_) => "<unparsable config>".to_owned(),
    }
}

pub async fn init_config() {
    let mut config = AppConfig::default();

    // 1. Try to load from database settings table. Each failure stage is
    // logged distinctly: a corrupt row must not silently overwrite the
    // user's saved config with defaults (the backup below preserves a
    // redacted copy first).
    let mut loaded_from_db = false;
    match crate::db::get_conn().await {
        Ok(conn) => {
            match conn
                .query("SELECT value FROM settings WHERE key = 'app_config'", ())
                .await
            {
                Ok(mut rows) => match rows.next().await {
                    Ok(Some(row)) => match row.get::<String>(0) {
                        Ok(val_str) => match serde_json::from_str::<AppConfig>(&val_str) {
                            Ok(parsed) => {
                                config = parsed;
                                loaded_from_db = true;
                            }
                            Err(error) => {
                                tracing::warn!(error = %error, "stored app_config is corrupt; backing up a redacted copy and using defaults");
                                let backup = redacted_config_backup(&val_str);
                                if let Err(error) = conn
                                    .execute(
                                        "INSERT OR REPLACE INTO settings (key, value) VALUES ('app_config_corrupt_backup', ?)",
                                        [backup],
                                    )
                                    .await
                                {
                                    tracing::warn!(error = %error, "failed to back up corrupt app_config");
                                }
                            }
                        },
                        Err(error) => {
                            tracing::warn!(error = %error, "failed to read stored app_config value; using defaults");
                        }
                    },
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(error = %error, "failed to read stored app_config row; using defaults");
                    }
                },
                Err(error) => {
                    tracing::warn!(error = %error, "app_config query failed; using defaults");
                }
            }
        }
        Err(error) => {
            tracing::warn!(error = %error, "database unavailable while loading app_config; using defaults");
        }
    }

    // A clean install starts from database-backed defaults. Legacy working-
    // directory files are intentionally left untouched for manual recovery.
    if !loaded_from_db
        && let Ok(conn) = crate::db::get_conn().await
        && let Ok(serialized) = serde_json::to_string(&config)
    {
        let persist_result = conn
            .execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('app_config', ?)",
                [serialized],
            )
            .await;
        if let Err(error) = persist_result {
            tracing::warn!(error = %error, "failed to persist app_config");
        }
    }

    let migrated = config.migrate();
    if migrated
        && loaded_from_db
        && let Ok(conn) = crate::db::get_conn().await
        && let Ok(serialized) = serde_json::to_string(&config)
    {
        let persist_result = conn
            .execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('app_config', ?)",
                [serialized],
            )
            .await;
        if let Err(error) = persist_result {
            tracing::warn!(error = %error, "failed to persist app_config");
        }
    }

    let _ = APP_CONFIG.set(RwLock::new(config));
}

pub fn load_config() -> AppConfig {
    if let Some(lock) = APP_CONFIG.get()
        && let Ok(guard) = lock.read()
    {
        return guard.clone();
    }
    AppConfig::default()
}

pub fn with_config<R>(read: impl FnOnce(&AppConfig) -> R) -> R {
    if let Some(lock) = APP_CONFIG.get()
        && let Ok(config) = lock.read()
    {
        return read(&config);
    }
    read(&AppConfig::default())
}

pub fn save_config(config: &AppConfig) {
    if let Some(lock) = APP_CONFIG.get()
        && let Ok(mut guard) = lock.write()
    {
        *guard = config.clone();
    }

    let config_cloned = config.clone();
    tokio::spawn(async move {
        let persist = async {
            let conn = crate::db::get_conn().await?;
            let serialized = serde_json::to_string(&config_cloned)?;
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('app_config', ?)",
                [serialized],
            )
            .await?;
            Ok::<(), anyhow::Error>(())
        };
        if let Err(error) = persist.await {
            tracing::warn!(error = %error, "failed to persist app_config");
        }
    });
}

pub async fn save_config_async(config: &AppConfig) -> anyhow::Result<()> {
    if let Some(lock) = APP_CONFIG.get()
        && let Ok(mut guard) = lock.write()
    {
        *guard = config.clone();
    }
    let serialized = serde_json::to_string(config)?;
    let conn = crate::db::get_conn().await?;
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('app_config', ?)",
        [serialized],
    )
    .await?;
    Ok(())
}

/// UI-agnostic 8-bit sRGBA color parsed from a hex string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Parses `#RRGGBB` or `#RRGGBBAA` into an [`RgbaColor`].
#[must_use]
pub fn parse_rgba_hex(hex: &str) -> Option<RgbaColor> {
    let hex = hex.trim_start_matches('#');
    // Length gate first so a decode is allocated only for plausible
    // `#RRGGBB` / `#RRGGBBAA` inputs. `hex::decode` rejects non-ASCII
    // and non-hex-digit bytes, so multibyte input returns `None`
    // instead of panicking on slicing boundaries.
    if hex.len() != 6 && hex.len() != 8 {
        return None;
    }
    let bytes = hex::decode(hex).ok()?;
    match bytes.len() {
        3 => Some(RgbaColor {
            r: bytes[0],
            g: bytes[1],
            b: bytes[2],
            a: 255,
        }),
        4 => Some(RgbaColor {
            r: bytes[0],
            g: bytes[1],
            b: bytes[2],
            a: bytes[3],
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_backup_redacts_the_api_key_and_debug_never_renders_it() {
        let raw = r#"{"tidb_api_key":"sekrit","server_url":"http://127.0.0.1:11470"}"#;
        let backup = redacted_config_backup(raw);
        assert!(!backup.contains("sekrit"), "{backup}");
        assert!(backup.contains("server_url"), "{backup}");

        let config = AppConfig {
            tidb_api_key: "sekrit".to_owned(),
            ..Default::default()
        };
        assert!(!format!("{config:?}").contains("sekrit"));
    }

    #[test]
    fn parse_rgba_hex_accepts_six_and_eight_digit_forms() {
        assert_eq!(
            parse_rgba_hex("#FF8000"),
            Some(RgbaColor {
                r: 255,
                g: 128,
                b: 0,
                a: 255
            })
        );
        assert_eq!(
            parse_rgba_hex("00ff8040"),
            Some(RgbaColor {
                r: 0,
                g: 255,
                b: 128,
                a: 64
            })
        );
        assert_eq!(parse_rgba_hex("#FFF"), None);
        assert_eq!(parse_rgba_hex("#GGGGGG"), None);
        assert_eq!(parse_rgba_hex(""), None);
    }

    #[test]
    fn parse_rgba_hex_rejects_multibyte_input_without_panicking() {
        // 6-byte strings whose characters straddle the 2-byte channel
        // boundaries used for slicing (e.g. U+20AC is three bytes).
        assert_eq!(parse_rgba_hex("€abc"), None);
        assert_eq!(parse_rgba_hex("#€abc"), None);
        assert_eq!(parse_rgba_hex("ééé"), None);
        assert_eq!(parse_rgba_hex("ab€a"), None);
    }

    #[test]
    fn legacy_config_with_removed_settings_deserializes_and_migrates() {
        // Unknown keys from removed settings are ignored on load, and the
        // version bump still runs so the config is re-persisted without them.
        let mut config: AppConfig = serde_json::from_str(
            r#"{"config_version":2,"thumbfast_enabled":false,"hover_trailer_preview_delay_ms":500}"#,
        )
        .expect("legacy config should deserialize");

        assert!(config.migrate());
        assert_eq!(config.config_version, 4);
        assert_eq!(config.video_renderer, "gpu-next");
        assert_eq!(config.hwdec_override, "auto");
        assert!(!config.display_resample_sync);
        assert!(!config.motion_interpolation);
        assert!(!config.dv_p7_el_fallback);
        assert!(!config.battery_scaling_profile);
    }

    #[test]
    fn migrate_normalizes_invalid_video_settings() {
        let mut config: AppConfig = serde_json::from_str(
            r#"{"config_version":4,"video_renderer":"vulkan","hwdec_override":"bogus"}"#,
        )
        .expect("config should deserialize");

        assert!(config.migrate());
        assert_eq!(config.video_renderer, "gpu-next");
        assert_eq!(config.hwdec_override, "auto");
        assert!(!config.migrate());

        assert_eq!(normalize_video_renderer("GPU"), "gpu");
        assert_eq!(normalize_video_renderer("gpu-next"), "gpu-next");
        assert_eq!(normalize_hwdec_override("VAAPI-COPY"), "vaapi-copy");
        assert_eq!(normalize_hwdec_override("D3D11VA"), "d3d11va");
        assert_eq!(normalize_hwdec_override("d3d11va-copy"), "d3d11va-copy");
        assert_eq!(normalize_hwdec_override("off"), "no");
        assert_eq!(normalize_hwdec_override("nvdec"), "nvdec");
    }
}
