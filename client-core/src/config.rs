use serde::{Deserialize, Serialize};
use std::sync::{
    OnceLock, RwLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

static APP_CONFIG: OnceLock<RwLock<AppConfig>> = OnceLock::new();

pub const DEFAULT_VIDEO_RENDERER: &str = "gpu-next";
pub const DEFAULT_HWDEC_OVERRIDE: &str = "auto";
pub const DEFAULT_AUDIO_DEVICE: &str = "auto";
pub const DEFAULT_AUDIO_CHANNELS: &str = "auto-safe";
pub const DEFAULT_AUDIO_LOUDNESS_PRESET: &str = "off";
pub const DEFAULT_VOLUME_MAX: u16 = 150;
pub const DEFAULT_INTERPOLATION_MODE: &str = "off";
pub const DEFAULT_TONE_MAPPING: &str = "auto";
pub const DEFAULT_TARGET_PEAK: &str = "auto";
pub const DEFAULT_DEBAND_PRESET: &str = "off";
pub const DEFAULT_DEINTERLACE_MODE: &str = "auto";
pub const DEFAULT_SCALING_PROFILE: &str = "balanced";
pub const DEFAULT_SUB_ASS_OVERRIDE: &str = "auto";
pub const DEFAULT_SUB_HDR_PEAK: &str = "auto";
pub const DEFAULT_CACHE_PRESET: &str = "balanced";
pub const DEFAULT_SEEK_PRECISION: &str = "exact";
pub const DEFAULT_SCREENSHOT_FORMAT: &str = "png";

pub const SUPPORTED_PASSTHROUGH_CODECS: &[&str] = &["ac3", "eac3", "dts", "dts-hd", "truehd"];

const BLOCKLISTED_MPV_OPTIONS: &[&str] = &[
    // Renderer, window, swapchain, and timing internals owned by VideoRenderBackend.
    "vo",
    "gpu-api",
    "gpu-context",
    "gpu-sw",
    "gpu-debug",
    "gpu-dumb-mode",
    "wid",
    "swapchain-depth",
    "video-timing-offset",
    "target-prim",
    "target-trc",
    "target-colorspace-hint",
    "opengl-early-flush",
    "wayland-edge-pixels-pointer",
    "wayland-edge-pixels-resize",
    "x11-bypass-compositor",
    "win32-raw-pointer",
    // Explicitly disallowed ICC, video timing, & motion-debug options.
    "icc-profile",
    "icc-profile-auto",
    "icc-force-contrast",
    "video-sync",
    "motion-visualize",
    "motion-algo",
    // Micro-tuning filter and tone-mapping knee knobs.
    "scale",
    "cscale",
    "dscale",
    "tscale",
    "scale-param1",
    "scale-param2",
    "cscale-param1",
    "cscale-param2",
    "dscale-param1",
    "dscale-param2",
    "tscale-param1",
    "tscale-param2",
    "tone-mapping-param",
    "tone-mapping-mode",
    "tone-mapping-max-boost",
    "tone-mapping-visualize",
    // Network/security/host-control/script options owned by the app.
    "stream-lavf-o",
    "demuxer-lavf-o",
    "http-header-fields",
    "http-proxy",
    "tls-verify",
    "tls-ca-file",
    "tls-cert-file",
    "tls-key-file",
    "cookies",
    "cookies-file",
    "script",
    "scripts",
    "script-opts",
    "load-scripts",
    "include",
    "config",
    "config-dir",
    "log-file",
    "input-ipc-server",
    "input-ipc-client",
    "screenshot-dir",
    "screenshot-template",
    "ao-pcm-file",
    "o",
    "oc",
    "of",
    "ovc",
    "oac",
    "terminal",
    "osc",
    "osd-level",
    "input-default-bindings",
    "input-vo-keyboard",
];

const BLOCKLISTED_MPV_PREFIXES: &[&str] = &["curl-", "tone-mapping-knee-"];

// mpv list-valued options accept action suffixes such as `-append`, `-set`,
// `-add`, `-pre`, `-clr`, `-del`, `-remove`, and `-toggle`.
const MPV_LIST_ACTION_SUFFIXES: [&str; 8] = [
    "-append", "-set", "-add", "-pre", "-clr", "-del", "-remove", "-toggle",
];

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

/// Normalizes a persisted or user-supplied audio device ID (`auto` when blank).
#[must_use]
pub fn normalize_audio_device(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.contains(['\0', '\r', '\n'])
    {
        return DEFAULT_AUDIO_DEVICE.to_owned();
    }
    trimmed.to_owned()
}

/// Filters and deduplicates passthrough codec names to the supported subset in canonical order.
#[must_use]
pub fn normalize_audio_passthrough_codecs(raw: &[String]) -> Vec<String> {
    let lowered: Vec<String> = raw.iter().map(|s| s.trim().to_ascii_lowercase()).collect();
    SUPPORTED_PASSTHROUGH_CODECS
        .iter()
        .filter(|codec| lowered.iter().any(|item| item == *codec))
        .map(|codec| (*codec).to_owned())
        .collect()
}

/// Returns the default list of HDMI/SPDIF passthrough codecs.
#[must_use]
pub fn default_audio_passthrough_codecs() -> Vec<String> {
    SUPPORTED_PASSTHROUGH_CODECS
        .iter()
        .map(|codec| (*codec).to_owned())
        .collect()
}

/// Normalizes audio channel layout / downmix preset.
#[must_use]
pub fn normalize_audio_channels(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "stereo" | "2.0" => "stereo",
        "mono" | "1.0" => "mono",
        "5.1" => "5.1",
        "7.1" => "7.1",
        _ => DEFAULT_AUDIO_CHANNELS,
    }
}

/// Normalizes loudness / dynamic range preset.
#[must_use]
pub fn normalize_audio_loudness_preset(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "night" | "dynamic" => "night",
        "broadcast" | "ebu-r128" | "loudnorm" => "broadcast",
        _ => DEFAULT_AUDIO_LOUDNESS_PRESET,
    }
}

/// Normalizes maximum allowed volume percentage to one of `100`, `150`, or `200`.
#[must_use]
pub fn normalize_volume_max(raw: u16) -> u16 {
    match raw {
        100 => 100,
        200 => 200,
        _ => DEFAULT_VOLUME_MAX,
    }
}

/// Normalizes frame interpolation mode (`off`, `blend`, or `motion`).
#[must_use]
pub fn normalize_interpolation_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "blend" | "oversample" | "yes" => "blend",
        "motion" => "motion",
        _ => DEFAULT_INTERPOLATION_MODE,
    }
}

/// Clamps motion interpolation strength to `[-1.0, 1.0]`, replacing non-finite values with `0.0`.
#[must_use]
pub fn normalize_motion_strength(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// Normalizes HDR-to-SDR tone-mapping algorithm.
#[must_use]
pub fn normalize_tone_mapping(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "bt.2446a" => "bt.2446a",
        "st2094-40" => "st2094-40",
        "bt.2390" => "bt.2390",
        _ => DEFAULT_TONE_MAPPING,
    }
}

/// Normalizes HDR-to-SDR target peak preset (`auto`, `bright`, `standard`, `dark`).
#[must_use]
pub fn normalize_target_peak(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "bright" | "400" => "bright",
        "standard" | "203" | "sdr" => "standard",
        "dark" | "100" => "dark",
        _ => DEFAULT_TARGET_PEAK,
    }
}

/// Normalizes debanding strength preset (`off`, `low`, `medium`, `high`).
#[must_use]
pub fn normalize_deband_preset(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        _ => DEFAULT_DEBAND_PRESET,
    }
}

/// Normalizes deinterlacing mode (`auto` or `off`).
#[must_use]
pub fn normalize_deinterlace_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "no" => "off",
        _ => DEFAULT_DEINTERLACE_MODE,
    }
}

/// Normalizes video scaling quality profile (`battery`, `balanced`, or `high-quality`).
#[must_use]
pub fn normalize_scaling_profile(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "battery" | "fast" => "battery",
        "high-quality" | "high" | "hq" => "high-quality",
        _ => DEFAULT_SCALING_PROFILE,
    }
}

/// Normalizes libass override mode (`auto`, `no`, `scale`, `force`, or `strip`).
///
/// `auto` defers to the synced Stremio profile `ass_styling` preference.
#[must_use]
pub fn normalize_sub_ass_override(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "no" => "no",
        "scale" => "scale",
        "force" | "yes" => "force",
        "strip" => "strip",
        _ => DEFAULT_SUB_ASS_OVERRIDE,
    }
}

/// Clamps secondary subtitle scale factor to `[0.5, 2.0]`, replacing non-finite values with `1.0`.
#[must_use]
pub fn normalize_secondary_sub_scale(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(0.5, 2.0)
    } else {
        1.0
    }
}

/// Clamps secondary subtitle vertical position to `[0, 100]`.
#[must_use]
pub fn normalize_secondary_sub_pos(raw: u8) -> u8 {
    raw.min(100)
}

/// Normalizes image subtitle (PGS/VobSub) HDR peak brightness cap.
#[must_use]
pub fn normalize_sub_hdr_peak(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "100" => "100",
        "150" => "150",
        "203" | "sdr" => "203",
        _ => DEFAULT_SUB_HDR_PEAK,
    }
}

/// Normalizes demuxer cache preset (`low`, `balanced`, or `large`).
#[must_use]
pub fn normalize_cache_preset(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low" => "low",
        "large" => "large",
        _ => DEFAULT_CACHE_PRESET,
    }
}

/// Normalizes seek precision mode (`exact` or `keyframe`).
#[must_use]
pub fn normalize_seek_precision(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "keyframe" | "fast" | "no" => "keyframe",
        _ => DEFAULT_SEEK_PRECISION,
    }
}

/// Normalizes screenshot file format (`png`, `webp`, or `jxl`).
#[must_use]
pub fn normalize_screenshot_format(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "webp" => "webp",
        "jxl" => "jxl",
        _ => DEFAULT_SCREENSHOT_FORMAT,
    }
}

/// Trims, deduplicates, and drops empty or control-character-bearing shader paths.
#[must_use]
pub fn normalize_custom_shader_paths(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() || trimmed.contains(['\0', '\r', '\n']) {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

/// Normalizes an mpv option key by trimming, lowercasing, and stripping leading `--` and `no-` prefixes.
#[must_use]
pub fn normalize_mpv_option_key(raw: &str) -> String {
    let mut key = raw.trim().to_ascii_lowercase();
    loop {
        if let Some(rest) = key.strip_prefix("--") {
            key = rest.to_owned();
        } else if let Some(rest) = key.strip_prefix("no-") {
            key = rest.to_owned();
        } else {
            break;
        }
    }
    key
}

/// Returns `true` if `raw_key` targets a renderer, window, timing, ICC, debug, filter-knee, libcurl, or host-control option.
#[must_use]
pub fn is_blocklisted_mpv_option(raw_key: &str) -> bool {
    let key = normalize_mpv_option_key(raw_key);
    if key.is_empty() {
        return true;
    }
    // Apply the app-owned option policy to the underlying option as well.
    let base_key = MPV_LIST_ACTION_SUFFIXES
        .iter()
        .find_map(|suffix| key.strip_suffix(suffix))
        .unwrap_or(&key);
    if BLOCKLISTED_MPV_OPTIONS.contains(&base_key) {
        return true;
    }
    BLOCKLISTED_MPV_PREFIXES
        .iter()
        .any(|prefix| base_key.starts_with(prefix))
}

/// Parses and validates a single `key=value` mpv option line against syntax and blocklist rules.
///
/// # Errors
///
/// Returns a static error reason if the line is malformed, contains control characters, or names a blocked option.
pub fn parse_and_validate_mpv_option(line: &str) -> Result<String, &'static str> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty option line");
    }
    if trimmed.contains(['\0', '\r', '\n']) {
        return Err("option contains control characters");
    }
    let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
        return Err("expected key=value format");
    };
    let key = raw_key.trim();
    let canonical_key = key.trim_start_matches('-').to_ascii_lowercase();
    if canonical_key.is_empty()
        || !canonical_key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("option key contains invalid characters");
    }
    if is_blocklisted_mpv_option(&canonical_key) {
        return Err("option is blocked by renderer/security policy");
    }
    let value = raw_value.trim();
    Ok(format!("{canonical_key}={value}"))
}

/// Drops malformed or blocklisted entries from a persisted advanced mpv option list.
#[must_use]
pub fn sanitize_advanced_mpv_options(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in raw {
        if let Ok(validated) = parse_and_validate_mpv_option(entry) {
            out.push(validated);
        }
    }
    out
}

/// Splits user-supplied newline-separated options into accepted `key=value` strings and redacted rejection summaries.
#[must_use]
pub fn validate_advanced_mpv_options_text(raw: &[String]) -> (Vec<String>, Vec<String>) {
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        match parse_and_validate_mpv_option(trimmed) {
            Ok(valid) => accepted.push(valid),
            Err(reason) => {
                let label = trimmed
                    .split_once('=')
                    .map_or("line", |(key, _)| key.trim())
                    .trim_start_matches('-');
                rejected.push(format!("{label}: {reason}"));
            }
        }
    }
    (accepted, rejected)
}

/// `Debug` is hand-written below: `tidb_api_key`, shader paths, device IDs, and advanced options must never render.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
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
    pub interpolation_mode: String,
    pub motion_strength: f32,
    pub dv_p7_el_fallback: bool,
    pub tone_mapping: String,
    pub target_peak: String,
    pub deband_preset: String,
    pub deinterlace_mode: String,
    pub scaling_profile: String,
    pub audio_device: String,
    pub audio_passthrough_enabled: bool,
    pub audio_passthrough_codecs: Vec<String>,
    pub audio_channels: String,
    pub audio_normalize_downmix: bool,
    pub audio_loudness_preset: String,
    pub volume_max: u16,
    pub audio_pitch_correction: bool,
    pub sub_ass_override: String,
    pub secondary_sub_scale: f32,
    pub secondary_sub_pos: u8,
    pub sub_hdr_peak: String,
    pub sub_fix_timing: bool,
    pub cache_preset: String,
    pub seek_precision: String,
    pub screenshot_format: String,
    pub custom_shader_paths: Vec<String>,
    pub advanced_mpv_options: Vec<String>,
    // Legacy v4 fields accepted on deserialize so migrate() preserves user intent.
    #[doc(hidden)]
    #[serde(rename = "motion_interpolation", skip_serializing, default)]
    pub(crate) legacy_motion_interpolation: Option<bool>,
    #[doc(hidden)]
    #[serde(rename = "battery_scaling_profile", skip_serializing, default)]
    pub(crate) legacy_battery_scaling_profile: Option<bool>,
}

impl std::fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppConfig").finish_non_exhaustive()
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 5,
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
            interpolation_mode: DEFAULT_INTERPOLATION_MODE.to_string(),
            motion_strength: 0.0,
            dv_p7_el_fallback: false,
            tone_mapping: DEFAULT_TONE_MAPPING.to_string(),
            target_peak: DEFAULT_TARGET_PEAK.to_string(),
            deband_preset: DEFAULT_DEBAND_PRESET.to_string(),
            deinterlace_mode: DEFAULT_DEINTERLACE_MODE.to_string(),
            scaling_profile: DEFAULT_SCALING_PROFILE.to_string(),
            audio_device: DEFAULT_AUDIO_DEVICE.to_string(),
            audio_passthrough_enabled: false,
            audio_passthrough_codecs: default_audio_passthrough_codecs(),
            audio_channels: DEFAULT_AUDIO_CHANNELS.to_string(),
            audio_normalize_downmix: false,
            audio_loudness_preset: DEFAULT_AUDIO_LOUDNESS_PRESET.to_string(),
            volume_max: DEFAULT_VOLUME_MAX,
            audio_pitch_correction: true,
            sub_ass_override: DEFAULT_SUB_ASS_OVERRIDE.to_string(),
            secondary_sub_scale: 1.0,
            secondary_sub_pos: 0,
            sub_hdr_peak: DEFAULT_SUB_HDR_PEAK.to_string(),
            sub_fix_timing: false,
            cache_preset: DEFAULT_CACHE_PRESET.to_string(),
            seek_precision: DEFAULT_SEEK_PRECISION.to_string(),
            screenshot_format: DEFAULT_SCREENSHOT_FORMAT.to_string(),
            custom_shader_paths: Vec::new(),
            advanced_mpv_options: Vec::new(),
            legacy_motion_interpolation: None,
            legacy_battery_scaling_profile: None,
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
        if self.config_version < 5 {
            if self.legacy_motion_interpolation == Some(true)
                && self.interpolation_mode == DEFAULT_INTERPOLATION_MODE
            {
                "blend".clone_into(&mut self.interpolation_mode);
                changed = true;
            }
            if self.legacy_battery_scaling_profile == Some(true)
                && self.scaling_profile == DEFAULT_SCALING_PROFILE
            {
                "battery".clone_into(&mut self.scaling_profile);
                changed = true;
            }
            self.legacy_motion_interpolation = None;
            self.legacy_battery_scaling_profile = None;
            self.config_version = 5;
        }

        changed |= self.normalize_media_fields();
        changed |= self.normalize_audio_and_sub_fields();
        changed || self.config_version != original_version
    }

    fn normalize_media_fields(&mut self) -> bool {
        let mut changed = false;
        let mut set_static = |field: &mut String, normalize: fn(&str) -> &'static str| {
            let normalized = normalize(field);
            if field != normalized {
                normalized.clone_into(field);
                changed = true;
            }
        };
        set_static(&mut self.video_renderer, normalize_video_renderer);
        set_static(&mut self.hwdec_override, normalize_hwdec_override);
        set_static(&mut self.interpolation_mode, normalize_interpolation_mode);
        set_static(&mut self.tone_mapping, normalize_tone_mapping);
        set_static(&mut self.target_peak, normalize_target_peak);
        set_static(&mut self.deband_preset, normalize_deband_preset);
        set_static(&mut self.deinterlace_mode, normalize_deinterlace_mode);
        set_static(&mut self.scaling_profile, normalize_scaling_profile);
        set_static(&mut self.cache_preset, normalize_cache_preset);
        set_static(&mut self.seek_precision, normalize_seek_precision);
        set_static(&mut self.screenshot_format, normalize_screenshot_format);
        drop(set_static);

        let normalized_strength = normalize_motion_strength(self.motion_strength);
        if (self.motion_strength - normalized_strength).abs() > f32::EPSILON
            || (!self.motion_strength.is_finite() && normalized_strength == 0.0)
        {
            self.motion_strength = normalized_strength;
            changed = true;
        }
        let normalized_shaders = normalize_custom_shader_paths(&self.custom_shader_paths);
        if self.custom_shader_paths != normalized_shaders {
            self.custom_shader_paths = normalized_shaders;
            changed = true;
        }
        let sanitized_opts = sanitize_advanced_mpv_options(&self.advanced_mpv_options);
        if self.advanced_mpv_options != sanitized_opts {
            self.advanced_mpv_options = sanitized_opts;
            changed = true;
        }
        changed
    }

    fn normalize_audio_and_sub_fields(&mut self) -> bool {
        let mut changed = false;
        let normalized_audio_device = normalize_audio_device(&self.audio_device);
        if self.audio_device != normalized_audio_device {
            self.audio_device = normalized_audio_device;
            changed = true;
        }
        let normalized_codecs = normalize_audio_passthrough_codecs(&self.audio_passthrough_codecs);
        if self.audio_passthrough_codecs != normalized_codecs {
            self.audio_passthrough_codecs = normalized_codecs;
            changed = true;
        }
        let normalized_channels = normalize_audio_channels(&self.audio_channels);
        if self.audio_channels != normalized_channels {
            normalized_channels.clone_into(&mut self.audio_channels);
            changed = true;
        }
        let normalized_loudness = normalize_audio_loudness_preset(&self.audio_loudness_preset);
        if self.audio_loudness_preset != normalized_loudness {
            normalized_loudness.clone_into(&mut self.audio_loudness_preset);
            changed = true;
        }
        let normalized_vol_max = normalize_volume_max(self.volume_max);
        if self.volume_max != normalized_vol_max {
            self.volume_max = normalized_vol_max;
            changed = true;
        }
        let normalized_ass = normalize_sub_ass_override(&self.sub_ass_override);
        if self.sub_ass_override != normalized_ass {
            normalized_ass.clone_into(&mut self.sub_ass_override);
            changed = true;
        }
        let normalized_sec_scale = normalize_secondary_sub_scale(self.secondary_sub_scale);
        if (self.secondary_sub_scale - normalized_sec_scale).abs() > f32::EPSILON
            || !self.secondary_sub_scale.is_finite()
        {
            self.secondary_sub_scale = normalized_sec_scale;
            changed = true;
        }
        let normalized_sec_pos = normalize_secondary_sub_pos(self.secondary_sub_pos);
        if self.secondary_sub_pos != normalized_sec_pos {
            self.secondary_sub_pos = normalized_sec_pos;
            changed = true;
        }
        let normalized_sub_peak = normalize_sub_hdr_peak(&self.sub_hdr_peak);
        if self.sub_hdr_peak != normalized_sub_peak {
            normalized_sub_peak.clone_into(&mut self.sub_hdr_peak);
            changed = true;
        }
        changed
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

static SAVE_CONFIG_SEQ: AtomicU64 = AtomicU64::new(0);
static SAVE_CONFIG_WRITER_ACTIVE: AtomicBool = AtomicBool::new(false);
static SAVE_CONFIG_DIRTY: AtomicBool = AtomicBool::new(false);

struct SaveWriterGuard;

impl Drop for SaveWriterGuard {
    fn drop(&mut self) {
        SAVE_CONFIG_WRITER_ACTIVE.store(false, Ordering::Release);
    }
}

pub fn save_config(config: &AppConfig) {
    if let Some(lock) = APP_CONFIG.get()
        && let Ok(mut guard) = lock.write()
    {
        if *guard == *config && !SAVE_CONFIG_DIRTY.load(Ordering::Acquire) {
            return;
        }
        *guard = config.clone();
    }

    let initial_seq = SAVE_CONFIG_SEQ.fetch_add(1, Ordering::Release) + 1;
    if SAVE_CONFIG_WRITER_ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let initial_snapshot = config.clone();

    tokio::spawn(async move {
        let mut guard = Some(SaveWriterGuard);
        let mut pending = Some((initial_seq, initial_snapshot));
        loop {
            let (target_seq, snapshot) = pending
                .take()
                .unwrap_or_else(|| (SAVE_CONFIG_SEQ.load(Ordering::Acquire), load_config()));
            let persist = async {
                let conn = crate::db::get_conn().await?;
                let serialized = serde_json::to_string(&snapshot)?;
                conn.execute(
                    "INSERT OR REPLACE INTO settings (key, value) VALUES ('app_config', ?)",
                    [serialized],
                )
                .await?;
                Ok::<(), anyhow::Error>(())
            };
            match persist.await {
                Ok(()) => {
                    if SAVE_CONFIG_SEQ.load(Ordering::Acquire) == target_seq {
                        SAVE_CONFIG_DIRTY.store(false, Ordering::Release);
                    }
                }
                Err(error) => {
                    SAVE_CONFIG_DIRTY.store(true, Ordering::Release);
                    tracing::warn!(error = %error, "failed to persist app_config");
                }
            }
            if SAVE_CONFIG_SEQ.load(Ordering::Acquire) == target_seq {
                drop(guard.take());
                // Re-check after releasing the active flag so a concurrent
                // update racing with shutdown is never stranded.
                if SAVE_CONFIG_SEQ.load(Ordering::Acquire) == target_seq
                    || SAVE_CONFIG_WRITER_ACTIVE
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                {
                    break;
                }
                guard = Some(SaveWriterGuard);
            }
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
        assert_eq!(config.config_version, 5);
        assert_eq!(config.video_renderer, "gpu-next");
        assert_eq!(config.hwdec_override, "auto");
        assert!(!config.display_resample_sync);
        assert_eq!(config.interpolation_mode, "off");
        assert!(!config.dv_p7_el_fallback);
        assert_eq!(config.scaling_profile, "balanced");
        assert_eq!(config.volume_max, 150);
        assert!(config.audio_pitch_correction);
        assert_eq!(config.deinterlace_mode, "auto");
        assert_eq!(config.cache_preset, "balanced");
        assert_eq!(config.sub_ass_override, "auto");
        assert_eq!(config.seek_precision, "exact");
        assert_eq!(config.screenshot_format, "png");
    }

    #[test]
    fn v4_config_migrates_legacy_booleans_without_reserializing_them() {
        let mut config: AppConfig = serde_json::from_str(
            r#"{"config_version":4,"motion_interpolation":true,"battery_scaling_profile":true,"video_renderer":"gpu"}"#,
        )
        .expect("v4 config should deserialize");

        assert!(config.migrate());
        assert_eq!(config.config_version, 5);
        assert_eq!(config.video_renderer, "gpu");
        assert_eq!(config.interpolation_mode, "blend");
        assert_eq!(config.scaling_profile, "battery");
        assert!(!config.migrate());

        let serialized = serde_json::to_string(&config).expect("v5 config should serialize");
        assert!(!serialized.contains("motion_interpolation"), "{serialized}");
        assert!(
            !serialized.contains("battery_scaling_profile"),
            "{serialized}"
        );
    }

    #[test]
    fn migrate_normalizes_invalid_video_and_audio_settings() {
        let mut config: AppConfig = serde_json::from_str(
            r#"{
                "config_version":5,
                "video_renderer":"vulkan",
                "hwdec_override":"bogus",
                "interpolation_mode":"super-smooth",
                "motion_strength":9.0,
                "tone_mapping":"hable",
                "target_peak":"9999",
                "deband_preset":"extreme",
                "deinterlace_mode":"bob",
                "scaling_profile":"ultra",
                "audio_channels":"9.2",
                "audio_loudness_preset":"loud",
                "volume_max":130,
                "audio_passthrough_codecs":["AC3","bogus","ac3","truehd"],
                "sub_ass_override":"destroy",
                "secondary_sub_scale":99.0,
                "secondary_sub_pos":250,
                "sub_hdr_peak":"1000",
                "cache_preset":"huge",
                "seek_precision":"maybe",
                "screenshot_format":"bmp",
                "custom_shader_paths":["  /a/b.glsl  ","","/a/b.glsl","/bad\npath"],
                "advanced_mpv_options":["--vo=gpu","gamma=5","no-icc-profile-auto=yes","tone-mapping-knee-min=0.1","--curl-timeout=5","deband-grain=16"]
            }"#,
        )
        .expect("config should deserialize");

        assert!(config.migrate());
        assert_eq!(config.video_renderer, "gpu-next");
        assert_eq!(config.hwdec_override, "auto");
        assert_eq!(config.interpolation_mode, "off");
        assert!((config.motion_strength - 1.0).abs() < f32::EPSILON);
        assert_eq!(config.tone_mapping, "auto");
        assert_eq!(config.target_peak, "auto");
        assert_eq!(config.deband_preset, "off");
        assert_eq!(config.deinterlace_mode, "auto");
        assert_eq!(config.scaling_profile, "balanced");
        assert_eq!(config.audio_channels, "auto-safe");
        assert_eq!(config.audio_loudness_preset, "off");
        assert_eq!(config.volume_max, 150);
        assert_eq!(config.audio_passthrough_codecs, vec!["ac3", "truehd"]);
        assert_eq!(config.sub_ass_override, "auto");
        assert!((config.secondary_sub_scale - 2.0).abs() < f32::EPSILON);
        assert_eq!(config.secondary_sub_pos, 100);
        assert_eq!(config.sub_hdr_peak, "auto");
        assert_eq!(config.cache_preset, "balanced");
        assert_eq!(config.seek_precision, "exact");
        assert_eq!(config.screenshot_format, "png");
        assert_eq!(config.custom_shader_paths, vec!["/a/b.glsl"]);
        assert_eq!(
            config.advanced_mpv_options,
            vec!["gamma=5", "deband-grain=16"]
        );
        assert!(!config.migrate());

        assert_eq!(normalize_motion_strength(f32::NAN), 0.0);
        assert_eq!(normalize_motion_strength(-4.0), -1.0);
        assert_eq!(normalize_secondary_sub_scale(f32::INFINITY), 1.0);
        assert_eq!(normalize_secondary_sub_scale(0.1), 0.5);
        assert_eq!(normalize_video_renderer("GPU"), "gpu");
        assert_eq!(normalize_hwdec_override("VAAPI-COPY"), "vaapi-copy");
        assert_eq!(normalize_hwdec_override("D3D11VA"), "d3d11va");
        assert_eq!(normalize_hwdec_override("d3d11va-copy"), "d3d11va-copy");
        assert_eq!(normalize_hwdec_override("off"), "no");
        assert_eq!(normalize_hwdec_override("nvdec"), "nvdec");
    }

    #[test]
    fn advanced_mpv_option_blocklist_rejects_prefixes_and_case_variants() {
        for blocked in [
            "vo",
            "--vo",
            "NO-VO",
            "--no-VO",
            "gpu-api",
            "gpu-context",
            "wid",
            "swapchain-depth",
            "video-timing-offset",
            "target-prim",
            "target-trc",
            "icc-profile",
            "--no-icc-profile",
            "icc-profile-auto",
            "--no-icc-profile-auto",
            "icc-force-contrast",
            "video-sync",
            "--no-video-sync",
            "motion-algo",
            "motion-visualize",
            "scale",
            "cscale",
            "dscale",
            "tone-mapping-knee-adaptation",
            "--TONE-MAPPING-KNEE-MIN",
            "curl-ssl-verify",
            "--no-curl-follow-redirects",
            "stream-lavf-o",
            "http-header-fields",
            "scripts-append",
            "http-header-fields-append",
            "vo-toggle",
            "http-header-fields-set",
            "scripts-add",
            "http-header-fields-pre",
            "vo-clr",
            "scripts-del",
            "http-header-fields-remove",
            "script",
            "input-ipc-server",
            "include",
            "log-file",
        ] {
            assert!(
                is_blocklisted_mpv_option(blocked),
                "expected blocklisted: {blocked}"
            );
            assert!(
                parse_and_validate_mpv_option(&format!("{blocked}=1")).is_err(),
                "expected parse rejection: {blocked}"
            );
        }

        assert_eq!(
            parse_and_validate_mpv_option("--Contrast=5"),
            Ok("contrast=5".to_owned())
        );
        assert!(parse_and_validate_mpv_option("missing-equals").is_err());
        assert!(parse_and_validate_mpv_option("bad key=1").is_err());
        assert!(parse_and_validate_mpv_option("gamma=1\n--vo=null").is_err());

        let (accepted, rejected) = validate_advanced_mpv_options_text(&[
            "# comment".to_owned(),
            "  ".to_owned(),
            "--vo=gpu".to_owned(),
            "brightness=2".to_owned(),
            "curl-secret=hunter2".to_owned(),
        ]);
        assert_eq!(accepted, vec!["brightness=2"]);
        assert_eq!(rejected.len(), 2);
        assert!(
            !rejected.iter().any(|r| r.contains("hunter2")),
            "rejection reason must never leak option value: {rejected:?}"
        );
    }
}
