//! Frontend-agnostic UI bridge types and event port.
//!
//! `client-core` emits [`UiEvent`] values through a [`UiHandle`] without
//! depending on any UI toolkit (Qt/QML, etc.). Frontends implement
//! [`UiSink`] to marshal events onto their own UI event loop.

use std::sync::Arc;

use crate::{
    config::RgbaColor,
    navigation::{DetailsPresentation, NavigationSnapshot, Tab},
};

/// UI-agnostic media card view model shared across board, discover, library, and search.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "card presentation flags (checkmark, progress bar, quick-play, offline badge) are independent UI fields"
)]
pub struct MediaCardView {
    pub id: String,
    pub media_type: String,
    pub video_id: String,
    pub title: String,
    pub poster_url: String,
    pub description: String,
    pub show_checkmark: bool,
    pub show_progress: bool,
    pub progress_value: f32,
    pub new_videos: i32,
    pub can_play: bool,
    pub is_offline_available: bool,
}

/// UI-agnostic catalog section view model for Board and Search.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "loading, paging, and continue-watching flags are independent frontend protocol flags"
)]
pub struct BoardSectionView {
    pub title: String,
    pub r_type: String,
    pub catalog_id: String,
    pub addon_base: String,
    pub catalog_index: i32,
    pub loading: bool,
    pub error_message: String,
    pub items: Vec<MediaCardView>,
    pub is_continue_watching: bool,
    pub poster_shape: String,
    /// Another page may be loaded for this section (search paging);
    /// always false for capped preview sections such as Board.
    pub has_next_page: bool,
    /// A subsequent page is currently loading.
    pub loading_next_page: bool,
}

/// UI-agnostic Board Spotlight hero item view model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightItemView {
    pub id: String,
    pub media_type: String,
    pub video_id: String,
    pub title: String,
    pub logo_url: String,
    pub background_url: String,
    pub poster_url: String,
    pub description: String,
    pub release_info: String,
    pub runtime: String,
    pub imdb_rating: String,
    pub genres: Vec<String>,
    pub in_library: bool,
    pub watched: bool,
    pub has_trailer: bool,
}

/// UI-agnostic Board page projection snapshot.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "sync state and spotlight loading are independent frontend flags"
)]
pub struct BoardSyncView {
    pub first_sync_complete: bool,
    pub show_server_warning: bool,
    pub spotlight_enabled: bool,
    pub spotlight_loading: bool,
    pub spotlight: Vec<SpotlightItemView>,
    pub continue_watching: Vec<MediaCardView>,
    pub sections: Vec<BoardSectionView>,
}

/// UI-agnostic Board Spotlight catalog picker entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardCatalogEntryView {
    pub id: String,
    pub name: String,
    pub catalog_type: String,
    pub addon_name: String,
    pub addon_base: String,
    pub title: String,
    pub selected: bool,
    pub selected_index: i32,
    pub is_default: bool,
    pub loading: bool,
    pub error_message: String,
    pub preview_background_url: String,
    pub preview_logo_url: String,
    pub preview_name: String,
    pub preview_count: i32,
}

/// UI-agnostic Board Spotlight catalog picker snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "picker loading and settings preferences are independent frontend flags"
)]
pub struct BoardCatalogsSyncView {
    pub loaded: bool,
    pub loaded_all: bool,
    pub max_catalogs: i32,
    pub show_catalog_rows: bool,
    pub has_custom_catalogs: bool,
    pub preview_background_url: String,
    pub preview_logo_url: String,
    pub preview_name: String,
    pub preview_count: i32,
    pub catalogs: Vec<BoardCatalogEntryView>,
}

/// UI-agnostic extra filter option on Discover.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoverFilterOptionView {
    pub extra_name: String,
    pub extra_label: String,
    pub value: String,
    pub label: String,
    pub selected: bool,
}

/// UI-agnostic Discover page projection snapshot.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "these fields are independent frontend loading and capability flags"
)]
pub struct DiscoverSyncView {
    pub loading: bool,
    pub loading_next_page: bool,
    pub error_message: String,
    pub has_next_page: bool,
    pub supports_search: bool,
    pub active_search: String,
    pub types: Vec<String>,
    pub active_type: String,
    pub catalogs: Vec<String>,
    pub active_catalog: String,
    pub active_catalog_index: i32,
    pub genres: Vec<String>,
    pub active_genre: String,
    pub extra_options: Vec<DiscoverFilterOptionView>,
    pub selected_addon_installed: bool,
    pub selected_addon_name: String,
    pub poster_shape: String,
    pub items: Vec<MediaCardView>,
}

/// UI-agnostic Library page projection snapshot.
#[derive(Clone, Debug)]
pub struct LibrarySyncView {
    pub has_next_page: bool,
    pub authenticated: bool,
    pub active_type: Option<String>,
    pub active_sort: String,
    pub items: Vec<MediaCardView>,
}

/// UI-agnostic Calendar item view model.
#[derive(Clone, Debug)]
pub struct CalendarMediaItemView {
    pub meta_id: String,
    pub media_type: String,
    pub video_id: String,
    pub title: String,
    pub episode_title: String,
    pub season: i32,
    pub episode: i32,
    pub poster_url: String,
}

/// UI-agnostic Calendar day cell view model.
#[derive(Clone, Debug)]
pub struct CalendarCellView {
    pub blank: bool,
    pub day: i32,
    pub today: bool,
    pub items: Vec<CalendarMediaItemView>,
}

/// UI-agnostic Calendar week row view model.
#[derive(Clone, Debug)]
pub struct CalendarRowView {
    pub cells: Vec<CalendarCellView>,
}

/// UI-agnostic Calendar page projection snapshot.
#[derive(Clone, Debug)]
pub struct CalendarSyncView {
    pub selected_year: i32,
    pub selected_month: String,
    pub previous_month: String,
    pub next_month: String,
    pub rows: Vec<CalendarRowView>,
}

/// UI-agnostic Search autocomplete suggestion view model.
#[derive(Clone, Debug)]
pub struct SearchSuggestionView {
    pub id: String,
    pub media_type: String,
    pub title: String,
    pub release_info: String,
    pub poster_url: String,
    pub query: String,
    pub generation: u64,
}

/// One recent search query from the upstream search-history bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentSearchView {
    pub query: String,
}

/// UI-agnostic Search results projection snapshot.
#[derive(Clone, Debug)]
pub struct SearchResultsSyncView {
    pub catalog_count: i32,
    pub loading: bool,
    pub sections: Vec<BoardSectionView>,
}

/// UI-agnostic addon catalog/installed item view model.
#[derive(Clone, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "addon capabilities and statuses are independent frontend protocol flags"
)]
pub struct AddonItemView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub logo_url: String,
    pub is_installed: bool,
    pub transport_url: String,
    pub configuration_url: String,
    pub types_label: String,
    pub configurable: bool,
    pub configuration_required: bool,
    pub supports_movie: bool,
    pub supports_series: bool,
    pub supports_anime: bool,
    pub supports_tv: bool,
    pub background_url: String,
    pub adult: bool,
    pub p2p: bool,
    pub official: bool,
    pub protected: bool,
}

/// UI-agnostic Addon details drawer snapshot.
#[derive(Clone, Debug)]
pub struct AddonDetailsSyncView {
    pub loading: bool,
    pub error: String,
    pub addon: Option<AddonItemView>,
    pub configurable: bool,
    pub configuration_required: bool,
}

/// UI-agnostic series episode item view model.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "episode playback and library statuses are independent frontend protocol flags"
)]
pub struct EpisodeItemView {
    pub id: String,
    pub title: String,
    pub released: String,
    pub thumbnail_url: String,
    pub season: i32,
    pub episode_num: i32,
    pub is_upcoming: bool,
    pub is_watched: bool,
    pub is_scheduled: bool,
    pub progress: f32,
    pub can_play: bool,
}

/// UI-agnostic details / preview metadata snapshot.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "details presentation properties are independent frontend protocol flags"
)]
pub struct DetailsSyncView {
    pub media_id: String,
    pub presentation: DetailsPresentation,
    pub share_url: String,
    pub title: String,
    pub description: String,
    pub year: String,
    pub runtime: String,
    pub rating: String,
    pub poster_url: String,
    pub logo_url: String,
    pub background_url: String,
    pub has_trailer: bool,
    pub genres: Vec<String>,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub is_in_library: bool,
    pub is_watched: bool,
    pub notifications_enabled: bool,
    pub is_series: bool,
    pub route_reset: bool,
    pub seasons: Vec<i32>,
    pub active_season: i32,
    pub episode_names: Vec<String>,
    pub active_episode_idx: i32,
    pub active_episode_id: String,
    pub episodes: Option<Vec<EpisodeItemView>>,
    pub filter_revision: u64,
    pub route_revision: u64,
    /// Native Stremio user rating for the selected title. Also delivered
    /// live via [`UiEvent::DetailsUserRatingSynced`] so rating changes
    /// never rebuild the rest of this snapshot.
    pub user_rating: DetailsUserRatingView,
}

/// Native Stremio user rating (`MetaDetails::rating_info`) for one title.
///
/// `status` is the canonical lowercase wire value: `""` (unrated),
/// `"watched"`, `"liked"`, or `"loved"`. `supported` mirrors upstream's
/// `rating_info.is_some()` gate (authenticated + supported ID/type), so
/// it stays `true` while loading and after errors — the UI hides the
/// controls only when unsupported. `error` is a friendly message when the
/// last get/send failed; the raw upstream error is never projected (it
/// may embed the requests URL, including the auth token).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailsUserRatingView {
    /// Selected meta ID this rating belongs to; stale updates for other
    /// titles must be ignored by consumers.
    pub media_id: String,
    pub supported: bool,
    pub loading: bool,
    pub status: String,
    pub error: String,
}

/// Label, icon, or artwork supplied by an addon for a stream.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamBadgeView {
    pub label: String,
    pub image_url: String,
    pub is_icon: bool,
}

/// UI-agnostic stream link view model.
#[derive(Clone, Debug)]
pub struct StreamLinkView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub provider: String,
    pub thumbnail_url: String,
    pub progress: f32,
    pub score: i32,
    pub score_reasons: Vec<String>,
    pub score_summary: String,
    pub filtered: bool,
    pub badges: Vec<StreamBadgeView>,
    pub can_download: bool,
    pub can_download_season: bool,
    pub download_id: String,
    pub download_status: String,
    pub download_progress: f32,
}

/// UI-agnostic casting target descriptor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CastDeviceView {
    pub id: String,
    pub name: String,
}

/// UI-agnostic streaming server telemetry snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamingStatsView {
    pub download_speed: String,
    pub upload_speed: String,
    pub peer_count: i32,
    pub stream_progress: f32,
}

/// UI-agnostic profile + streaming server settings snapshot.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "these values mirror independent binary settings in the frontend protocol"
)]
pub struct SettingsSyncView {
    pub locale: String,
    pub interface_language: String,
    pub subtitles_language: String,
    pub hardware_acceleration: bool,
    pub binge_watching: bool,
    pub discord_rpc_enabled: bool,
    pub hide_spoilers: bool,
    pub gamepad_support: bool,
    pub play_in_background: bool,
    pub subtitles_auto_select: bool,
    pub subtitles_font: String,
    pub subtitles_size: String,
    pub subtitles_bold: bool,
    pub subtitles_offset: String,
    pub seek_duration: String,
    pub seek_short_duration: String,
    pub next_video_popup_duration: String,
    pub external_player: String,
    pub audio_language: String,
    pub ass_subtitles_styling: bool,
    pub subtitles_text_color: Option<RgbaColor>,
    pub subtitles_background_color: Option<RgbaColor>,
    pub subtitles_outline_color: Option<RgbaColor>,
    pub user_id: String,
    pub trakt_authenticated: bool,
    pub streaming_server_url: String,
    pub streaming_server_urls: Vec<String>,
    pub streaming_server_status: String,
    pub streaming_https_endpoint: Option<String>,
    pub streaming_https_endpoint_options: Vec<String>,
    pub streaming_transcode_profile: Option<String>,
    pub streaming_transcode_profile_options: Vec<String>,
    pub streaming_remote_url: String,
    pub pause_on_minimize: bool,
    pub quit_on_close: bool,
    pub esc_exit_fullscreen: bool,
    pub board_spotlight_enabled: bool,
    pub board_spotlight_show_catalog_rows: bool,
    pub interface_scale: u8,
    pub player_seek_step_seconds: f32,
    pub player_subtitle_size_percent: f32,
    pub player_subtitle_offset_percent: f32,
    /// Idle auto-lock timeout in milliseconds; `0` means disabled.
    pub profile_lock_timeout_ms: u32,
}

/// One user-customizable catalog or stream-addon entry, projected from the
/// active profile's content settings bucket.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentSettingsItemView {
    /// Canonical opaque [`stremio_core::types::content_settings::ContentSettingsKey`]
    /// string; frontends treat it as an opaque identifier and never construct
    /// or parse it.
    pub key: String,
    /// Owning group: `"Board"`, `"Search"`, or `"Streams"`.
    pub group: String,
    /// Normalized 0-based position within its group.
    pub position: i32,
    /// Whether the entry is currently shown.
    pub visible: bool,
    /// User-assigned custom title, empty when unset (reset state).
    pub custom_title: String,
    /// Manifest-provided default title (catalog name, falling back to the
    /// catalog id for catalogs; the addon name for stream addons).
    pub default_title: String,
    /// Title to display: the custom title when set, otherwise the default.
    pub effective_title: String,
    /// Name of the addon providing this entry.
    pub addon_name: String,
    /// Catalog media type, empty for the Streams group.
    pub catalog_type: String,
    /// Catalog id, empty for the Streams group.
    pub catalog_id: String,
    /// Transport URL of the providing addon.
    pub transport_url: String,
}

/// UI-agnostic content-settings snapshot for the active profile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentSettingsSyncView {
    /// Whether the active profile may edit content settings (upstream
    /// `features.catalog_weights` entitlement, premium included).
    pub can_customize: bool,
    /// Whether a user is signed in.
    pub authenticated: bool,
    /// Sub-profile being edited on behalf of the master account, empty
    /// when the snapshot describes the active profile.
    pub target_profile_id: String,
    /// Display name of [`Self::target_profile_id`], empty for the active profile.
    pub target_profile_name: String,
    /// All resolvable entries, grouped Board, then Search, then Streams,
    /// each group ordered by normalized position.
    pub items: Vec<ContentSettingsItemView>,
    /// Total Board entries (visible plus hidden).
    pub board_total: i32,
    /// Visible Board entries.
    pub board_visible: i32,
    /// Total Search entries (visible plus hidden).
    pub search_total: i32,
    /// Visible Search entries.
    pub search_visible: i32,
    /// Total Streams entries (visible plus hidden).
    pub streams_total: i32,
    /// Visible Streams entries.
    pub streams_visible: i32,
}

/// UI-agnostic data export progress snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DataExportSyncView {
    pub loading: bool,
    pub state: Option<i32>,
    pub detail: Option<String>,
}

/// UI-agnostic system event modal snapshot.
#[derive(Clone, Debug)]
pub struct EventModalView {
    pub id: String,
    pub title: String,
    pub message: String,
    pub addon_name: String,
    pub addon_manifest_url: String,
    pub external_url: String,
}

/// UI-agnostic player opening metadata for deep links and stream launches.
#[derive(Clone, Debug, Default)]
pub struct PlayerOpeningView {
    pub title: String,
    pub stream_name: String,
    pub is_series: bool,
    pub active_video_id: String,
    pub clear_menus: bool,
}

/// One HTTP request header forwarded directly to `libmpv` for a resolved stream.
///
/// Hand-written `Debug` redacts `value` so credentials such as `Authorization`
/// or `Cookie` are never written to logs.
#[derive(Clone, Eq, PartialEq)]
pub struct PlayerHttpHeaderView {
    pub name: String,
    pub value: String,
}

impl std::fmt::Debug for PlayerHttpHeaderView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerHttpHeaderView")
            .field("name", &self.name)
            .field("value", &"<redacted>")
            .finish()
    }
}

/// External subtitle track projected from the selected stream or subtitle addons.
#[derive(Clone, Eq, PartialEq)]
pub struct PlayerSubtitleView {
    pub id: String,
    pub lang: String,
    pub label: String,
    pub url: String,
    pub is_local: bool,
}

impl std::fmt::Debug for PlayerSubtitleView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerSubtitleView")
            .field("id", &self.id)
            .field("lang", &self.lang)
            .field("label", &self.label)
            .field("url", &core_env::sanitized_url_for_log(&self.url))
            .field("is_local", &self.is_local)
            .finish()
    }
}

/// Resolved playback target emitted by `client-core` to the frontend video engine.
#[derive(Clone, PartialEq)]
pub struct PlayerLoadMediaView {
    pub generation: u64,
    pub url: String,
    pub http_headers: Vec<PlayerHttpHeaderView>,
    pub title: String,
    pub stream_label: String,
    pub start_offset_secs: f64,
    pub is_series: bool,
    pub active_video_id: String,
    pub subtitles: Vec<PlayerSubtitleView>,
    /// True strictly when `VerifiedLocalPlayback::matches_media_url` accepted this URL.
    pub is_local: bool,
}

impl std::fmt::Debug for PlayerLoadMediaView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerLoadMediaView")
            .field("generation", &self.generation)
            .field("url", &core_env::sanitized_url_for_log(&self.url))
            .field("http_header_count", &self.http_headers.len())
            .field("title", &self.title)
            .field("stream_label", &self.stream_label)
            .field("start_offset_secs", &self.start_offset_secs)
            .field("is_series", &self.is_series)
            .field("active_video_id", &self.active_video_id)
            .field("subtitle_count", &self.subtitles.len())
            .field("is_local", &self.is_local)
            .finish()
    }
}

/// Transport command originating outside the player UI (e.g. MPRIS / SMTC media keys).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerMediaCommand {
    Play,
    Pause,
    TogglePause,
    Stop,
    Next,
    SeekRelativeSecs(f64),
    SeekAbsoluteSecs(f64),
}

/// Resolved skip-segment span (intro, recap, credits, or preview) for timeline display.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSkipSegmentView {
    /// Canonical category: `"intro"`, `"recap"`, `"credits"`, or `"preview"`.
    pub kind: String,
    /// Short display label (e.g. `"Intro"`, `"Recap"`, `"Credits"`, `"Preview"`).
    pub label: String,
    /// Inclusive start timestamp in seconds.
    pub start_secs: f64,
    /// Exclusive end timestamp in seconds.
    pub end_secs: f64,
}

/// Subtitle, language, and seek preferences projected from profile settings to `libmpv`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSubtitleStyleView {
    pub language: String,
    pub auto_select: bool,
    pub font: String,
    pub size_percent: u8,
    pub bold: bool,
    pub offset_percent: u8,
    pub ass_styling: bool,
    pub text_color_hex: String,
    pub background_color_hex: String,
    pub outline_color_hex: String,
    pub seek_step_seconds: f32,
    pub short_seek_step_seconds: f32,
    pub next_video_popup_seconds: u32,
    pub audio_language: String,
}

/// Local video engine rendering, hardware decoding, audio, HDR, subtitle, cache, and advanced preferences.
///
/// `Debug` is hand-written to avoid rendering raw shader paths, audio device IDs, or advanced options.
#[derive(Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag represents an independent user-facing video engine preference"
)]
pub struct VideoEngineSettingsView {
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
}

impl std::fmt::Debug for VideoEngineSettingsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoEngineSettingsView")
            .field("video_renderer", &self.video_renderer)
            .field("hwdec_override", &self.hwdec_override)
            .field("display_resample_sync", &self.display_resample_sync)
            .field("interpolation_mode", &self.interpolation_mode)
            .field("dv_p7_el_fallback", &self.dv_p7_el_fallback)
            .field("tone_mapping", &self.tone_mapping)
            .field("target_peak", &self.target_peak)
            .field("deband_preset", &self.deband_preset)
            .field("deinterlace_mode", &self.deinterlace_mode)
            .field("scaling_profile", &self.scaling_profile)
            .field("audio_device_is_auto", &(self.audio_device == "auto"))
            .field("audio_passthrough_enabled", &self.audio_passthrough_enabled)
            .field("audio_channels", &self.audio_channels)
            .field("audio_loudness_preset", &self.audio_loudness_preset)
            .field("volume_max", &self.volume_max)
            .field("sub_ass_override", &self.sub_ass_override)
            .field("cache_preset", &self.cache_preset)
            .field("seek_precision", &self.seek_precision)
            .field("screenshot_format", &self.screenshot_format)
            .field("custom_shader_count", &self.custom_shader_paths.len())
            .field("advanced_option_count", &self.advanced_mpv_options.len())
            .finish_non_exhaustive()
    }
}

/// UI-agnostic upstream cloud profile view model.
///
/// Mirrors the quick-switch list derived upstream from
/// `ctx.profile.auth.user.premium_prefs.user_profiles`
/// (`derive_user_profiles_from_ctx` in stremio-core-web).
#[derive(Clone, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors an independent upstream cloud-profile attribute"
)]
pub struct CloudProfileView {
    pub id: String,
    pub name: String,
    pub has_pin: bool,
    pub can_manage_addons: bool,
    pub locked: bool,
    /// Avatar index selected for the profile (upstream `avatar`).
    pub avatar: i32,
    /// Gravatar URL/hash when the profile uses one.
    pub gravatar: String,
    pub is_master: bool,
    pub selected: bool,
    /// The profile's installed add-ons as known to the upstream
    /// profiles-manager model (empty until that model has loaded
    /// per-profile data). Projected with `is_installed` set.
    pub addons: Vec<AddonItemView>,
}

/// Snapshot of upstream cloud-profile state for the active account.
///
/// Emitted whenever the `Ctx` or `ProfilesManager` model changes, so
/// the frontend can render the profile switcher/manager and gate
/// profile-management and add-on mutation affordances.
#[derive(Clone, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent upstream account capability"
)]
pub struct CloudProfilesSnapshot {
    pub profiles: Vec<CloudProfileView>,
    /// The signed-in user is the master account (no parent profile).
    pub is_master_account: bool,
    /// Master account with the profiles feature enabled for >1 profile.
    pub can_manage_profiles: bool,
    /// Total profiles the account's feature tier allows.
    pub max_profiles: u32,
    /// Currently active upstream user id, if authenticated.
    pub active_profile_id: Option<String>,
    /// Add-on mutations are locked for the active profile.
    pub addons_locked: bool,
    /// The active profile may manage its own add-ons.
    pub can_manage_addons: bool,
    /// Idle auto-lock timeout in milliseconds; `0` means disabled
    /// (upstream `None` or `Some(0)`).
    pub profile_lock_timeout_ms: u32,
    /// Only the master account may change the auto-lock timeout.
    pub can_edit_profile_lock_timeout: bool,
    /// Auto-lock can engage: authenticated, timeout set, and more than
    /// one profile or at least one PIN-protected profile exists.
    pub idle_lock_eligible: bool,
    /// Unix epoch ms of the last persisted profile activity; `0` if none.
    pub profile_lock_last_activity_ms: i64,
}

/// UI-agnostic player episode selector projection for series playback.
#[derive(Clone, Debug)]
pub struct PlayerEpisodeSelectorView {
    pub meta_id: String,
    pub seasons: Vec<i32>,
    pub active_season: i32,
    pub episodes: Vec<EpisodeItemView>,
    pub active_episode_idx: i32,
    pub active_video_id: String,
    pub has_next_episode: bool,
    pub next_episode_title: String,
    pub series_name: String,
    pub series_runtime: String,
    pub series_release_year: String,
    pub series_description: String,
    pub series_logo_url: String,
    pub active_season_watched: bool,
}

/// Deferred, coalesced playback-state delta producer.
///
/// The frontend invokes [`PendingPlayerStateDelta::take`] on the UI thread when
/// ready to apply the update, keeping at most one outstanding UI callback while
/// always projecting the latest playback snapshot.
#[derive(Clone)]
pub struct PendingPlayerStateDelta(Arc<dyn Fn() -> Option<PlayerStateDelta> + Send + Sync>);

impl PendingPlayerStateDelta {
    /// Wraps a callback that computes the latest [`PlayerStateDelta`] on demand.
    #[must_use]
    pub fn new<F>(f: F) -> Self
    where
        F: Fn() -> Option<PlayerStateDelta> + Send + Sync + 'static,
    {
        Self(Arc::new(f))
    }

    /// Computes and returns the latest [`PlayerStateDelta`], if any.
    #[must_use]
    pub fn take(&self) -> Option<PlayerStateDelta> {
        (self.0)()
    }
}

impl std::fmt::Debug for PendingPlayerStateDelta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PendingPlayerStateDelta").finish()
    }
}

/// Diffed player playback state update projected from MPV.
#[derive(Clone, Debug, Default)]
pub struct PlayerStateDelta {
    pub loading: Option<bool>,
    pub buffering: Option<bool>,
    pub buffering_percent: Option<f32>,
    pub paused: Option<bool>,
    pub volume: Option<f32>,
    pub muted: Option<bool>,
    pub playback_speed: Option<f32>,
    pub progress: Option<f32>,
    pub elapsed_time_str: Option<String>,
    pub total_time_str: Option<String>,
    pub duration_seconds: Option<f32>,
    pub audio_tracks: Option<Vec<String>>,
    pub audio_track_languages: Option<Vec<String>>,
    pub audio_track_labels: Option<Vec<String>>,
    pub active_audio_idx: Option<i32>,
    pub subtitles_tracks: Option<Vec<String>>,
    pub subtitle_track_languages: Option<Vec<String>>,
    pub subtitle_track_origins: Option<Vec<String>>,
    pub subtitle_languages: Option<Vec<String>>,
    pub subtitle_language_track_indices: Option<Vec<i32>>,
    pub active_subtitle_idx: Option<i32>,
    pub active_secondary_subtitle_idx: Option<i32>,
    pub ab_loop_a: Option<f32>,
    pub ab_loop_b: Option<f32>,
    pub hdr_mode: Option<i32>,
    pub hdr_content: Option<bool>,
    pub hdr_passthrough_available: Option<bool>,
    pub video_format: Option<String>,
    pub audio_format: Option<String>,
    pub file_format: Option<String>,
    pub hwdec: Option<String>,
    pub buffered_percent: Option<f32>,
}

/// OS taskbar playback button state (used on Windows thumbnail toolbar).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskbarButtonState {
    Hidden,
    Playing,
    Paused,
}

/// Single offline download item (movie or episode) projected for the UI.
#[derive(Clone, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent UI capability and track availability flags"
)]
pub struct DownloadItemView {
    pub id: String,
    pub meta_id: String,
    pub video_id: String,
    pub media_type: String,
    pub title: String,
    pub episode_title: String,
    pub season: i32,
    pub episode: i32,
    pub file_name: String,
    pub thumbnail_url: String,
    pub status: String,
    pub queue_reason: String,
    pub progress: f32,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub error: String,
    pub created_at_ms: i64,
    pub watched: bool,
    pub playback_progress: f32,
    pub playback_time_left_ms: u64,
    pub subtitle_languages: Vec<String>,
    pub audio_languages: Vec<String>,
    pub tracks_probed: bool,
    pub missing_preferred_audio: bool,
    pub missing_preferred_subtitle: bool,
    pub failed_asset_count: u32,
    pub file_available: bool,
    pub drive_available: bool,
    pub can_play: bool,
    pub is_own_profile: bool,
}

/// Grouped offline downloads title (movie, series, or individual files).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DownloadTitleView {
    pub key: String,
    pub meta_id: String,
    pub media_type: String,
    pub title: String,
    pub poster_url: String,
    pub background_url: String,
    pub owner_profile_id: String,
    pub is_own_profile: bool,
    pub is_individual_files: bool,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub aggregate_status: String,
    pub aggregate_progress: f32,
    pub finished_count: u32,
    pub items: Vec<DownloadItemView>,
}

/// Incremental row update pushed directly from the embedded download manager.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DownloadProgressPatch {
    pub id: String,
    pub status: String,
    pub queue_reason: String,
    pub progress: f32,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
}

/// Persistent downloads volume disk usage summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadsDiskUsageView {
    pub media_bytes: u64,
    pub asset_bytes: u64,
    pub reserved_bytes: u64,
    pub available_bytes: u64,
    pub available_known: bool,
    pub drive_available: bool,
    pub download_count: u32,
}

/// Pre-download torrent cache reuse and disk space estimate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadEstimateView {
    pub selection_id: String,
    pub total_bytes: u64,
    pub cached_bytes: u64,
    pub remaining_network_bytes: u64,
    pub required_destination_bytes: u64,
    pub available_bytes: u64,
    pub available_known: bool,
    pub has_enough_space: bool,
    pub error: String,
}

/// Full Downloads destination projection snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent downloads service readiness, auth, entitlement, and connectivity flags"
)]
pub struct DownloadsSyncView {
    pub loaded: bool,
    pub failed: bool,
    pub authenticated: bool,
    pub can_add: bool,
    pub server_mismatch: bool,
    pub is_online: bool,
    pub active_count: u32,
    pub total_speed_bytes_per_sec: u64,
    pub disk_usage: DownloadsDiskUsageView,
    pub titles: Vec<DownloadTitleView>,
}

/// Download notification toast with optional Undo IDs (10s window).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadToastView {
    pub message: String,
    pub is_error: bool,
    pub undo_ids: Vec<String>,
    pub undo_timeout_ms: u32,
}

/// On-device offline search hit backed by visible personal downloads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalSearchDownloadView {
    pub download_id: String,
    pub meta_id: String,
    pub media_type: String,
    pub video_id: String,
    pub title: String,
    pub subtitle: String,
    pub poster_url: String,
    pub status: String,
}

/// Sink implemented by the active UI frontend (Qt QML).
pub trait UiSink: Send + Sync + 'static {
    /// Schedules delivery of a [`UiEvent`] onto the frontend's UI thread.
    fn send(&self, event: UiEvent);

    /// Requests the UI event loop to terminate cleanly.
    fn quit(&self);
}

/// Cheaply cloneable handle used by `client-core` services to notify the UI.
#[derive(Clone)]
pub struct UiHandle(Arc<dyn UiSink>);

impl_opaque_debug!(UiHandle);

impl UiHandle {
    /// Wraps a frontend [`UiSink`] implementation.
    #[must_use]
    pub fn new<S: UiSink>(sink: S) -> Self {
        Self(Arc::new(sink))
    }

    /// Returns a no-op handle suitable for headless tests and CLI contexts.
    #[must_use]
    pub fn noop() -> Self {
        struct NoopSink;
        impl UiSink for NoopSink {
            fn send(&self, _event: UiEvent) {}
            fn quit(&self) {}
        }
        Self::new(NoopSink)
    }

    /// Dispatches `event` to the attached frontend.
    pub fn emit(&self, event: UiEvent) {
        self.0.send(event);
    }

    /// Requests the frontend event loop to exit.
    pub fn quit(&self) {
        self.0.quit();
    }
}

/// Events emitted by `client-core` subsystems for presentation by the UI shell.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum UiEvent {
    /// Requests the main application window to be shown and focused.
    ShowWindow,
    /// Updates global loading spinner state.
    Loading(bool),
    /// Requests the main window to display a global error toast/banner.
    ErrorMessage(String),
    /// Core runtime error event (clears loading spinners and shows error message).
    CoreError(String),

    /// Navigation snapshot changed.
    NavigationChanged(NavigationSnapshot),
    /// Requests switching root tab via frontend tab handler.
    SelectTab(Tab),
    SelectLibraryContinueWatching,

    /// Auth / user avatar presentation changed.
    AuthUpdated {
        email: String,
        avatar_letter: String,
    },
    /// Auth loading indicator changed.
    AuthLoading(bool),
    /// Auth failure message (clears loading and sets error).
    AuthError(String),
    /// Guest mode activated.
    GuestLogin,
    /// User logged out.
    LoggedOut,

    /// System event modal opened or closed.
    EventModalUpdated(Option<EventModalView>),
    /// Board projection updated.
    BoardSynced(BoardSyncView),
    /// Discover projection updated.
    DiscoverSynced(DiscoverSyncView),
    /// Discover pagination flag changed without full grid reprojection.
    DiscoverHasNextPage(bool),
    /// Discover filters reset before catalog reload.
    DiscoverResetScroll,
    LibraryResetScroll,
    /// Library projection updated.
    LibrarySynced(LibrarySyncView),
    /// Library pagination/auth flags changed without full grid reprojection.
    LibraryMeta {
        has_next_page: bool,
        authenticated: bool,
    },
    /// Library continue-watching mode toggled.
    LibraryContinueWatchingMode(bool),

    /// Calendar loading state changed.
    CalendarLoading(bool),
    /// Calendar projection updated.
    CalendarSynced(CalendarSyncView),

    /// Search autocomplete suggestions updated.
    SearchLocalSynced(Vec<SearchSuggestionView>),
    /// Search submitted from deep link or query box.
    SearchSubmitted {
        query: String,
    },
    /// Search catalog results updated.
    SearchResultsSynced(SearchResultsSyncView),
    /// Recent search queries updated (newest first).
    SearchHistorySynced(Vec<RecentSearchView>),

    /// Installed + remote addons list updated.
    AddonsSynced {
        has_next_page: bool,
        items: Vec<AddonItemView>,
    },
    /// Addon details drawer updated.
    AddonDetailsSynced(AddonDetailsSyncView),
    /// Requests opening the addon details view for a transport URL.
    OpenAddonDetails(String),

    /// Details loading spinner changed.
    DetailsLoading(bool),
    /// Details metadata or preview panel updated.
    DetailsSynced(DetailsSyncView),
    /// Native user rating changed; targeted patch that never rebuilds
    /// episodes or streams.
    DetailsUserRatingSynced(DetailsUserRatingView),
    /// Details library/watched/notification flags updated.
    DetailsLibraryFlagsUpdated {
        is_in_library: bool,
        is_watched: bool,
        notifications_enabled: bool,
    },
    /// Details active season changed.
    DetailsActiveSeason(i32),
    /// Details trailer selection ID updated.
    DetailsTrailerSelectionId(String),
    /// Details stream list and providers updated.
    StreamSelectionsSynced {
        streams: Vec<StreamLinkView>,
        providers: Vec<String>,
    },
    /// Details stream loading addon count changed.
    DetailsStreamLoadingCount(i32),

    /// Streaming server stats updated.
    StreamingStatsUpdated(Option<StreamingStatsView>),
    /// Cast devices updated.
    CastDevicesUpdated {
        devices: Vec<CastDeviceView>,
        loading: bool,
    },
    /// Player opening state from deep link / saved stream.
    PlayerOpening(PlayerOpeningView),
    /// Resolved stream target ready for playback by the frontend engine.
    PlayerLoadMedia(PlayerLoadMediaView),
    /// External addon + stream subtitle list updated for the active playback item.
    PlayerSubtitlesUpdated(Vec<PlayerSubtitleView>),
    /// Subtitle styling, language, and seek preferences synchronized from profile settings.
    PlayerSubtitleStyleSynced(PlayerSubtitleStyleView),
    /// OS media control action (MPRIS/SMTC) forwarded to the active player engine.
    PlayerMediaCommand(PlayerMediaCommand),
    /// Diffed MPV playback property update, evaluated on the UI thread when consumed.
    PlayerStateChanged(PendingPlayerStateDelta),
    /// Player window/overlay title changed.
    PlayerTitle(String),
    /// Resets player surface state before loading a new stream or local file.
    PlayerResetForLoad {
        clear_error: bool,
        loading: bool,
        local_stream_label: Option<String>,
    },
    /// Player fatal/recoverable playback error shown in player overlay.
    PlayerError(String),
    /// Transient player status banner message.
    PlayerStatusMessage(String),
    /// Player sleep timer badge text changed.
    PlayerSleepTimerLabel(String),
    /// Skip intro/recap/credits/preview button visibility & label changed.
    PlayerSkipSegment {
        visible: bool,
        label: String,
    },
    /// Full resolved skip-segment list for timeline marker rendering.
    PlayerSkipSegmentsUpdated(Vec<PlayerSkipSegmentView>),
    /// Last captured frame file path updated.
    PlayerLastCapturePath(String),
    /// Player subtitle / seek preference values synchronized.
    PlayerSubtitlePrefs {
        delay_seconds: Option<f32>,
        size_percent: Option<f32>,
        offset_percent: Option<f32>,
        seek_step_seconds: Option<f32>,
        short_seek_step_seconds: Option<f32>,
    },
    /// Player series episode selector & next-episode metadata updated or cleared.
    PlayerEpisodeSelectorUpdated(Option<Box<PlayerEpisodeSelectorView>>),
    /// Player active episode index changed (including return-to-details switch).
    PlayerActiveEpisodeIdx(i32),
    /// Returning from player to details after selecting an episode without saved stream.
    PlayerEpisodeFallbackToDetails {
        episode_idx: i32,
        clear_episode_selector: bool,
    },
    /// HDR mode / capability updated.
    PlayerHdrUpdated {
        mode: i32,
        content_hdr: bool,
        passthrough_available: bool,
        status_message: Option<String>,
    },
    /// Requests reclaiming keyboard focus for app shortcuts after stream load.
    PlayerFocusAppShortcuts,
    /// Player controls overlay visibility changed.
    PlayerControlsVisible(bool),
    /// Autohide timer elapsed; frontend should hide controls & pointer if playing and no menus open.
    PlayerAutoHideElapsed,
    /// Requests exiting Picture-in-Picture if active (e.g., sleep timer / EOF).
    PlayerExitPip,
    /// Requests closing any open player menus and resetting fullscreen/PiP/cursor on exit.
    PlayerExitedCleanup,
    /// Requests closing the player screen (e.g., to stream list or details).
    PlayerCloseRequested {
        clear_details_stream_view: bool,
    },
    /// Updates the OS taskbar thumbnail button state.
    TaskbarMediaState(TaskbarButtonState),
    /// Updates the OS taskbar progress indicator.
    TaskbarMediaProgress {
        position_secs: i64,
        duration_secs: i64,
    },

    /// Settings state projected.
    SettingsSynced(SettingsSyncView),
    /// Board spotlight catalog picker & preview snapshot updated.
    BoardCatalogsSynced(BoardCatalogsSyncView),
    /// Content-settings (catalog/stream customization) snapshot updated.
    ContentSettingsSynced(ContentSettingsSyncView),
    /// Content-settings cloud/storage sync status; empty clears the error.
    ContentSettingsSyncError(String),
    /// Data export progress updated.
    DataExportSynced(DataExportSyncView),
    /// Spatial audio mode updated.
    SpatialAudioSettingsUpdated {
        mode_label: String,
    },
    /// Spatial audio status banner text updated.
    SpatialAudioStatus(String),
    /// Streaming server runtime settings (cache/seeding/DHT/PEX/LSD/profile/privacy/proxy) updated.
    StreamingServerConfigUpdated {
        cache_size: String,
        cache_root: String,
        seeding: bool,
        dht: bool,
        pex: bool,
        lsd: bool,
        server_version: String,
        torrent_profile: String,
        proxy_streams_enabled: bool,
        bt_encryption_mode: String,
        bt_anonymous_mode: bool,
        bt_allow_multiple_connections_per_ip: bool,
        bt_validate_https_trackers: bool,
        bt_ssrf_mitigation: bool,
        bt_proxy_type: String,
        bt_proxy_host: String,
        bt_proxy_port: u16,
        bt_proxy_username: String,
        bt_proxy_password: String,
        bt_proxy_hostnames: bool,
        bt_proxy_peer_connections: bool,
        bt_proxy_tracker_connections: bool,
        bt_proxy_send_host_in_connect: bool,
    },
    /// TIDB (`TheIntroDB`) integration settings updated.
    TidbSettingsUpdated {
        has_api_key: bool,
        show_intro: bool,
        show_recap: bool,
        show_credits: bool,
        show_preview: bool,
    },
    /// Local video engine preferences updated.
    VideoEngineSettingsUpdated(VideoEngineSettingsView),
    /// Streaming server cache size text updated.
    TorrentCacheSize(String),
    /// Combined application + streaming logs text updated.
    StreamingLogsText(String),

    /// Community addons request started.
    CommunityAddonsLoading,
    /// Community addons page loaded.
    CommunityAddonsLoaded {
        items: Vec<AddonItemView>,
        has_next_page: bool,
        append: bool,
        revision: u64,
    },
    /// Community addons directory failed.
    CommunityAddonsUnavailable {
        message: String,
        revision: u64,
    },
    /// Owner unlocked NSFW addons in community directory.
    CommunityAdultUnlocked,

    /// Embedded streaming server URL and online status changed.
    ServerStatus {
        url: String,
        status: String,
    },
    /// Stream ranking mode / filtered visibility settings updated.
    RankingSettings {
        mode: String,
        show_filtered: bool,
    },
    /// Initial profile-scoped settings snapshot ready after startup.
    SettingsBootstrapped(crate::models::settings::SettingsBootstrapView),

    /// Upstream cloud profile directory + capability flags updated.
    CloudProfilesUpdated(CloudProfilesSnapshot),
    /// Add-on mutation permissions for the active profile changed.
    AddonPermissionsUpdated {
        addons_locked: bool,
        can_manage_addons: bool,
    },
    /// Cloud profile picker visibility and error message changed.
    /// `locked` is the idle/manual lock: while true the picker cannot be
    /// dismissed and profile management is unavailable.
    ProfilePickerState {
        open: bool,
        locked: bool,
        error: String,
    },
    /// Cloud profile manager error or status text changed.
    ProfileManagerError(String),
    /// A submitted profile create/update/delete operation completed
    /// successfully (terminal acknowledgment for its submitter).
    ProfileManagerCompleted,
    /// Another account's data was imported into a profile (upstream
    /// `Event::AccountImported`), with the imported/skipped counts.
    /// Also the terminal acknowledgment for the import operation.
    AccountImported {
        library_items_imported: u64,
        addons_imported: u64,
        library_items_skipped: u64,
        addons_skipped: u64,
    },
    /// Clears transient UI dialogs and caches immediately on profile switch.
    ProfileSwitchedCleanup,

    /// Full Downloads destination snapshot updated.
    DownloadsSynced(DownloadsSyncView),
    /// Incremental byte/speed/status update for a single active download row.
    DownloadProgressUpdated(DownloadProgressPatch),
    /// Pre-download torrent cache reuse and disk space estimate updated.
    DownloadEstimateUpdated(DownloadEstimateView),
    /// Download status or error toast, optionally offering Undo for newly added IDs.
    DownloadToast(DownloadToastView),
    /// On-device offline search hits updated.
    SearchDownloadsSynced(Vec<LocalSearchDownloadView>),
    /// Active player download availability/progress updated.
    PlayerDownloadStateUpdated {
        download_id: String,
        status: String,
        progress: f32,
        can_download: bool,
        is_local_playback: bool,
    },
    /// Active download transfer count changed (for nav badge & close confirmation).
    DownloadsActiveCountChanged(u32),
}
