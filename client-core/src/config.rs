use serde::{Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};

static APP_CONFIG: OnceLock<RwLock<AppConfig>> = OnceLock::new();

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
}

impl std::fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppConfig").finish_non_exhaustive()
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 3,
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
        }
    }
}

impl AppConfig {
    fn migrate(&mut self) -> bool {
        let original_version = self.config_version;

        if self.config_version < 1 {
            self.config_version = 1;
        }
        if self.config_version < 2 {
            self.config_version = 2;
        }
        if self.config_version < 3 {
            self.config_version = 3;
        }
        self.config_version != original_version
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
    // Slicing by byte offsets below panics on multibyte characters whose
    // bytes straddle a channel boundary; hex digits are ASCII-only anyway.
    if !hex.is_ascii() {
        return None;
    }
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(RgbaColor { r, g, b, a: 255 })
    } else if hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
        Some(RgbaColor { r, g, b, a })
    } else {
        None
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
        assert_eq!(config.config_version, 3);
    }
}
