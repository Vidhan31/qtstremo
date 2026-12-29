use std::sync::{Arc, Mutex, Weak};

use client_core::{
    navigation::{DetailsPresentation, NavigationSnapshot, Route},
    ui::{
        AddonDetailsSyncView, AddonItemView, BoardCatalogEntryView, BoardCatalogsSyncView,
        BoardSectionView, BoardSyncView, CalendarCellView, CalendarMediaItemView, CalendarRowView,
        CalendarSyncView, ContentSettingsItemView, ContentSettingsSyncView, DetailsSyncView,
        DetailsUserRatingView, DiscoverSyncView, DownloadEstimateView, DownloadItemView,
        DownloadProgressPatch, DownloadTitleView, DownloadToastView, DownloadsDiskUsageView,
        DownloadsSyncView, EpisodeItemView, LibrarySyncView, LocalSearchDownloadView,
        MediaCardView, PlayerEpisodeSelectorView, PlayerHttpHeaderView, PlayerLoadMediaView,
        PlayerMediaCommand, PlayerOpeningView, PlayerSkipSegmentView, PlayerSubtitleStyleView,
        PlayerSubtitleView, RecentSearchView, SearchResultsSyncView, SearchSuggestionView,
        SettingsSyncView, SpotlightItemView, StreamLinkView, UiEvent,
    },
    ui_state::AppUiState,
};

use crate::bridge_impl::{ActiveControllers, ffi};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum AuthPresence {
    Authenticated,
    Guest,
    SignedOut,
}

pub(crate) fn to_navigation_state(snapshot: NavigationSnapshot) -> ffi::NavigationStateData {
    let search_query = snapshot
        .routes
        .iter()
        .rev()
        .find_map(|route| match route {
            Route::Search { query } => Some(query.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let details_media_id = snapshot
        .routes
        .iter()
        .rev()
        .find_map(|route| match route {
            Route::Details { media_id } => Some(media_id.clone()),
            _ => None,
        })
        .unwrap_or_default();

    ffi::NavigationStateData {
        active_tab: snapshot.active_tab_index(),
        show_details: snapshot.show_details(),
        show_player: snapshot.show_player(),
        show_addon_details: snapshot.show_addon_details(),
        can_go_back: snapshot.can_go_back(),
        can_go_forward: snapshot.can_go_forward,
        search_query,
        discover_preview_id: snapshot.discover_preview_id.unwrap_or_default(),
        details_media_id,
        revision: snapshot.revision,
    }
}

/// Sanitizes a 0..=1 progress fraction at the FFI boundary: NaN (which
/// `f32::clamp` propagates) becomes 0 and out-of-range values clamp, so a
/// malformed upstream progress can never poison Qt progress bindings.
fn finite_fraction(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

pub(crate) fn to_media_card(card: MediaCardView) -> ffi::MediaCardData {
    ffi::MediaCardData {
        id: card.id,
        media_type: card.media_type,
        video_id: card.video_id,
        title: card.title,
        poster_url: card.poster_url,
        description: card.description,
        show_checkmark: card.show_checkmark,
        show_progress: card.show_progress,
        progress_value: finite_fraction(card.progress_value),
        new_videos: card.new_videos,
        can_play: card.can_play,
        is_offline_available: card.is_offline_available,
    }
}

pub(crate) fn to_board_section(section: BoardSectionView) -> ffi::BoardSectionData {
    ffi::BoardSectionData {
        title: section.title,
        r_type: section.r_type,
        catalog_id: section.catalog_id,
        addon_base: section.addon_base,
        catalog_index: section.catalog_index,
        loading: section.loading,
        error_message: section.error_message,
        items: section.items.into_iter().map(to_media_card).collect(),
        is_continue_watching: section.is_continue_watching,
        poster_shape: section.poster_shape,
        has_next_page: section.has_next_page,
        loading_next_page: section.loading_next_page,
    }
}

pub(crate) fn to_spotlight_item(item: SpotlightItemView) -> ffi::SpotlightItemData {
    ffi::SpotlightItemData {
        id: item.id,
        media_type: item.media_type,
        video_id: item.video_id,
        title: item.title,
        logo_url: item.logo_url,
        background_url: item.background_url,
        poster_url: item.poster_url,
        description: item.description,
        release_info: item.release_info,
        runtime: item.runtime,
        imdb_rating: item.imdb_rating,
        genres: item.genres,
        in_library: item.in_library,
        watched: item.watched,
        has_trailer: item.has_trailer,
    }
}

pub(crate) fn to_board_sync(view: BoardSyncView) -> ffi::BoardSyncData {
    ffi::BoardSyncData {
        first_sync_complete: view.first_sync_complete,
        show_server_warning: view.show_server_warning,
        spotlight_enabled: view.spotlight_enabled,
        spotlight_loading: view.spotlight_loading,
        spotlight: view.spotlight.into_iter().map(to_spotlight_item).collect(),
        continue_watching: view
            .continue_watching
            .into_iter()
            .map(to_media_card)
            .collect(),
        sections: view.sections.into_iter().map(to_board_section).collect(),
    }
}

pub(crate) fn to_board_catalog_entry(entry: BoardCatalogEntryView) -> ffi::BoardCatalogEntryData {
    ffi::BoardCatalogEntryData {
        id: entry.id,
        name: entry.name,
        catalog_type: entry.catalog_type,
        addon_name: entry.addon_name,
        addon_base: entry.addon_base,
        title: entry.title,
        selected: entry.selected,
        selected_index: entry.selected_index,
        is_default: entry.is_default,
        loading: entry.loading,
        error_message: entry.error_message,
        preview_background_url: entry.preview_background_url,
        preview_logo_url: entry.preview_logo_url,
        preview_name: entry.preview_name,
        preview_count: entry.preview_count,
    }
}

pub(crate) fn to_board_catalogs_sync(view: BoardCatalogsSyncView) -> ffi::BoardCatalogsSyncData {
    ffi::BoardCatalogsSyncData {
        loaded: view.loaded,
        loaded_all: view.loaded_all,
        max_catalogs: view.max_catalogs,
        show_catalog_rows: view.show_catalog_rows,
        has_custom_catalogs: view.has_custom_catalogs,
        preview_background_url: view.preview_background_url,
        preview_logo_url: view.preview_logo_url,
        preview_name: view.preview_name,
        preview_count: view.preview_count,
        catalogs: view
            .catalogs
            .into_iter()
            .map(to_board_catalog_entry)
            .collect(),
    }
}

pub(crate) fn to_discover_sync(view: DiscoverSyncView) -> ffi::DiscoverSyncData {
    ffi::DiscoverSyncData {
        loading: view.loading,
        loading_next_page: view.loading_next_page,
        error_message: view.error_message,
        has_next_page: view.has_next_page,
        supports_search: view.supports_search,
        active_search: view.active_search,
        types: view.types,
        active_type: view.active_type,
        catalogs: view.catalogs,
        active_catalog: view.active_catalog,
        active_catalog_index: view.active_catalog_index,
        genres: view.genres,
        active_genre: view.active_genre,
        extra_options: view
            .extra_options
            .into_iter()
            .map(|opt| ffi::DiscoverExtraOption {
                extra_name: opt.extra_name,
                extra_label: opt.extra_label,
                value: opt.value,
                label: opt.label,
                selected: opt.selected,
            })
            .collect(),
        selected_addon_installed: view.selected_addon_installed,
        selected_addon_name: view.selected_addon_name,
        poster_shape: view.poster_shape,
        items: view.items.into_iter().map(to_media_card).collect(),
    }
}

pub(crate) fn to_library_sync(view: LibrarySyncView) -> ffi::LibrarySyncData {
    ffi::LibrarySyncData {
        has_next_page: view.has_next_page,
        authenticated: view.authenticated,
        has_active_type: view.active_type.is_some(),
        active_type: view.active_type.unwrap_or_default(),
        active_sort: view.active_sort,
        items: view.items.into_iter().map(to_media_card).collect(),
    }
}

fn to_calendar_media_item(item: CalendarMediaItemView) -> ffi::CalendarMediaItemData {
    ffi::CalendarMediaItemData {
        meta_id: item.meta_id,
        media_type: item.media_type,
        video_id: item.video_id,
        title: item.title,
        episode_title: item.episode_title,
        season: item.season,
        episode: item.episode,
        poster_url: item.poster_url,
    }
}

fn to_calendar_cell(cell: CalendarCellView) -> ffi::CalendarCellData {
    ffi::CalendarCellData {
        blank: cell.blank,
        day: cell.day,
        today: cell.today,
        items: cell.items.into_iter().map(to_calendar_media_item).collect(),
    }
}

fn to_calendar_row(row: CalendarRowView) -> ffi::CalendarRowData {
    ffi::CalendarRowData {
        cells: row.cells.into_iter().map(to_calendar_cell).collect(),
    }
}

pub(crate) fn to_calendar_sync(view: CalendarSyncView) -> ffi::CalendarSyncData {
    ffi::CalendarSyncData {
        selected_year: view.selected_year,
        selected_month: view.selected_month,
        previous_month: view.previous_month,
        next_month: view.next_month,
        rows: view.rows.into_iter().map(to_calendar_row).collect(),
    }
}

fn to_episode_item(ep: EpisodeItemView) -> ffi::EpisodeItemData {
    ffi::EpisodeItemData {
        id: ep.id,
        title: ep.title,
        released: ep.released,
        thumbnail_url: ep.thumbnail_url,
        season: ep.season,
        episode_num: ep.episode_num,
        is_upcoming: ep.is_upcoming,
        is_watched: ep.is_watched,
        is_scheduled: ep.is_scheduled,
        progress: finite_fraction(ep.progress),
        can_play: ep.can_play,
    }
}

pub(crate) fn to_details_sync(view: DetailsSyncView) -> ffi::DetailsSyncData {
    ffi::DetailsSyncData {
        media_id: view.media_id,
        is_preview: matches!(view.presentation, DetailsPresentation::Preview),
        share_url: view.share_url,
        title: view.title,
        description: view.description,
        year: view.year,
        runtime: view.runtime,
        rating: view.rating,
        poster_url: view.poster_url,
        logo_url: view.logo_url,
        background_url: view.background_url,
        has_trailer: view.has_trailer,
        genres: view.genres,
        cast: view.cast,
        directors: view.directors,
        is_in_library: view.is_in_library,
        is_watched: view.is_watched,
        notifications_enabled: view.notifications_enabled,
        is_series: view.is_series,
        route_reset: view.route_reset,
        seasons: view.seasons,
        active_season: view.active_season,
        active_episode_idx: view.active_episode_idx,
        active_episode_id: view.active_episode_id,
        has_episodes: view.episodes.is_some(),
        episodes: view
            .episodes
            .map(|episodes| episodes.into_iter().map(to_episode_item).collect())
            .unwrap_or_default(),
        filter_revision: view.filter_revision,
        route_revision: view.route_revision,
        user_rating_supported: view.user_rating.supported,
        user_rating_loading: view.user_rating.loading,
        user_rating_status: view.user_rating.status,
        user_rating_error: view.user_rating.error,
    }
}

pub(crate) fn to_details_user_rating(view: DetailsUserRatingView) -> ffi::DetailsUserRatingData {
    ffi::DetailsUserRatingData {
        media_id: view.media_id,
        supported: view.supported,
        loading: view.loading,
        status: view.status,
        error: view.error,
    }
}

pub(crate) fn to_stream_link(stream: StreamLinkView) -> ffi::StreamLinkData {
    ffi::StreamLinkData {
        id: stream.id,
        name: stream.name,
        description: stream.description,
        provider: stream.provider,
        thumbnail_url: stream.thumbnail_url,
        progress: finite_fraction(stream.progress),
        score: stream.score,
        score_reasons: stream.score_reasons,
        score_summary: stream.score_summary,
        filtered: stream.filtered,
        badges: stream
            .badges
            .into_iter()
            .map(|badge| ffi::StreamBadgeData {
                label: badge.label,
                image_url: badge.image_url,
                is_icon: badge.is_icon,
            })
            .collect(),
        can_download: stream.can_download,
        can_download_season: stream.can_download_season,
        download_id: stream.download_id,
        download_status: stream.download_status,
        download_progress: finite_fraction(stream.download_progress),
    }
}

pub(crate) fn to_search_suggestion(s: SearchSuggestionView) -> ffi::SearchSuggestionData {
    ffi::SearchSuggestionData {
        id: s.id,
        media_type: s.media_type,
        title: s.title,
        release_info: s.release_info,
        poster_url: s.poster_url,
        query: s.query,
        generation: s.generation,
    }
}

pub(crate) fn to_search_history_entry(entry: RecentSearchView) -> ffi::SearchHistoryEntryData {
    ffi::SearchHistoryEntryData { query: entry.query }
}

pub(crate) fn to_search_results(view: SearchResultsSyncView) -> ffi::SearchResultsSyncData {
    ffi::SearchResultsSyncData {
        catalog_count: view.catalog_count,
        loading: view.loading,
        sections: view.sections.into_iter().map(to_board_section).collect(),
    }
}

pub(crate) fn to_content_settings_item(
    item: ContentSettingsItemView,
) -> ffi::BridgeContentSettingsItem {
    ffi::BridgeContentSettingsItem {
        key: item.key,
        group: item.group,
        position: item.position,
        visible: item.visible,
        custom_title: item.custom_title,
        default_title: item.default_title,
        effective_title: item.effective_title,
        addon_name: item.addon_name,
        catalog_type: item.catalog_type,
        catalog_id: item.catalog_id,
        transport_url: item.transport_url,
    }
}

pub(crate) fn to_content_settings_sync(
    view: ContentSettingsSyncView,
) -> ffi::BridgeContentSettingsSync {
    ffi::BridgeContentSettingsSync {
        can_customize: view.can_customize,
        authenticated: view.authenticated,
        target_profile_id: view.target_profile_id,
        target_profile_name: view.target_profile_name,
        items: view
            .items
            .into_iter()
            .map(to_content_settings_item)
            .collect(),
        board_total: view.board_total,
        board_visible: view.board_visible,
        search_total: view.search_total,
        search_visible: view.search_visible,
        streams_total: view.streams_total,
        streams_visible: view.streams_visible,
    }
}

pub(crate) fn rgba_from_argb(argb: u32) -> client_core::config::RgbaColor {
    let [a, r, g, b] = argb.to_be_bytes();
    client_core::config::RgbaColor { r, g, b, a }
}

fn argb_from_rgba(color: Option<client_core::config::RgbaColor>) -> Option<u32> {
    color.map(|color| u32::from_be_bytes([color.a, color.r, color.g, color.b]))
}

pub(crate) fn to_settings_sync(view: SettingsSyncView) -> ffi::SettingsSyncData {
    ffi::SettingsSyncData {
        interface_language: view.interface_language,
        subtitles_language: view.subtitles_language,
        seek_duration: view.seek_duration.parse().unwrap_or(10),
        seek_short_duration: view.seek_short_duration.parse().unwrap_or(3),
        next_video_popup_duration: view.next_video_popup_duration.parse().unwrap_or(35),
        subtitles_size: view.subtitles_size.parse().unwrap_or(100),
        subtitles_offset: view.subtitles_offset.parse().unwrap_or(5),
        subtitles_bold: view.subtitles_bold,
        subtitles_text_color: argb_from_rgba(view.subtitles_text_color).unwrap_or(0xFFFF_FFFF),
        subtitles_background_color: argb_from_rgba(view.subtitles_background_color).unwrap_or(0),
        subtitles_outline_color: argb_from_rgba(view.subtitles_outline_color)
            .unwrap_or(0xFF00_0000),
        audio_language: view.audio_language,
        hardware_acceleration: view.hardware_acceleration,
        binge_watching: view.binge_watching,
        discord_rpc_enabled: view.discord_rpc_enabled,
        hide_spoilers: view.hide_spoilers,
        gamepad_support: view.gamepad_support,
        play_in_background: view.play_in_background,
        pause_on_minimize: view.pause_on_minimize,
        quit_on_close: view.quit_on_close,
        esc_exit_fullscreen: view.esc_exit_fullscreen,
        board_spotlight_enabled: view.board_spotlight_enabled,
        board_spotlight_show_catalog_rows: view.board_spotlight_show_catalog_rows,
        interface_scale: view.interface_scale,
        user_id: view.user_id,
        trakt_authenticated: view.trakt_authenticated,
        streaming_server_url: view.streaming_server_url,
        streaming_server_urls: view.streaming_server_urls,
        streaming_server_status: view.streaming_server_status,
        streaming_https_endpoint: view.streaming_https_endpoint.unwrap_or_default(),
        streaming_https_endpoint_options: view.streaming_https_endpoint_options,
        streaming_transcode_profile: view.streaming_transcode_profile.unwrap_or_default(),
        streaming_transcode_profile_options: view.streaming_transcode_profile_options,
        streaming_remote_url: view.streaming_remote_url,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the streaming-server config event carries the full upstream bt settings set"
)]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "each flag is an independent upstream bt toggle projected 1:1"
)]
pub(crate) fn to_streaming_server_config(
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
) -> ffi::StreamingServerConfigData {
    ffi::StreamingServerConfigData {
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
    }
}

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "each flag is an independent TIDB visibility toggle projected 1:1"
)]
pub(crate) fn to_tidb_settings(
    has_api_key: bool,
    show_intro: bool,
    show_recap: bool,
    show_credits: bool,
    show_preview: bool,
) -> ffi::TidbSettingsData {
    ffi::TidbSettingsData {
        has_api_key,
        show_intro,
        show_recap,
        show_credits,
        show_preview,
    }
}

pub(crate) fn to_video_engine_settings(
    view: client_core::ui::VideoEngineSettingsView,
) -> ffi::VideoEngineSettingsData {
    ffi::VideoEngineSettingsData {
        video_renderer: view.video_renderer,
        hwdec_override: view.hwdec_override,
        display_resample_sync: view.display_resample_sync,
        interpolation_mode: view.interpolation_mode,
        motion_strength: view.motion_strength,
        dv_p7_el_fallback: view.dv_p7_el_fallback,
        tone_mapping: view.tone_mapping,
        target_peak: view.target_peak,
        deband_preset: view.deband_preset,
        deinterlace_mode: view.deinterlace_mode,
        scaling_profile: view.scaling_profile,
        audio_device: view.audio_device,
        audio_passthrough_enabled: view.audio_passthrough_enabled,
        audio_passthrough_codecs: view.audio_passthrough_codecs,
        audio_channels: view.audio_channels,
        audio_normalize_downmix: view.audio_normalize_downmix,
        audio_loudness_preset: view.audio_loudness_preset,
        volume_max: view.volume_max,
        audio_pitch_correction: view.audio_pitch_correction,
        sub_ass_override: view.sub_ass_override,
        secondary_sub_scale: view.secondary_sub_scale,
        secondary_sub_pos: view.secondary_sub_pos,
        sub_hdr_peak: view.sub_hdr_peak,
        sub_fix_timing: view.sub_fix_timing,
        cache_preset: view.cache_preset,
        seek_precision: view.seek_precision,
        screenshot_format: view.screenshot_format,
        custom_shader_paths: view.custom_shader_paths,
        advanced_mpv_options: view.advanced_mpv_options,
    }
}

pub(crate) fn to_settings_bootstrap(
    view: client_core::models::settings::SettingsBootstrapView,
) -> ffi::SettingsBootstrapData {
    ffi::SettingsBootstrapData {
        interface_language_options: view.interface_language_options,
        tidb_show_intro: view.tidb_show_intro,
        tidb_show_recap: view.tidb_show_recap,
        tidb_show_credits: view.tidb_show_credits,
        tidb_show_preview: view.tidb_show_preview,
        custom_titlebar: view.custom_titlebar,
        app_version: view.app_version,
        build_version: view.build_version,
    }
}

pub(crate) fn to_auth_state(
    presence: AuthPresence,
    email: String,
    avatar_letter: String,
    avatar_url: String,
) -> ffi::AuthStateData {
    ffi::AuthStateData {
        authenticated: presence == AuthPresence::Authenticated,
        guest: presence == AuthPresence::Guest,
        email,
        avatar_letter,
        avatar_url,
    }
}

pub(crate) fn to_player_opening(view: PlayerOpeningView) -> ffi::PlayerOpeningData {
    ffi::PlayerOpeningData {
        title: view.title,
        stream_name: view.stream_name,
        is_series: view.is_series,
        active_video_id: view.active_video_id,
    }
}

pub(crate) fn to_player_http_header(view: PlayerHttpHeaderView) -> ffi::PlayerHttpHeaderData {
    ffi::PlayerHttpHeaderData {
        name: view.name,
        value: view.value,
    }
}

pub(crate) fn to_player_subtitle(view: PlayerSubtitleView) -> ffi::PlayerSubtitleData {
    ffi::PlayerSubtitleData {
        id: view.id,
        lang: view.lang,
        label: view.label,
        url: view.url,
        is_local: view.is_local,
    }
}

fn finite_percent(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 100.0)
    }
}

pub(crate) fn to_download_item(view: DownloadItemView) -> ffi::DownloadItemData {
    ffi::DownloadItemData {
        id: view.id,
        meta_id: view.meta_id,
        video_id: view.video_id,
        media_type: view.media_type,
        title: view.title,
        episode_title: view.episode_title,
        season: view.season,
        episode: view.episode,
        file_name: view.file_name,
        thumbnail_url: view.thumbnail_url,
        status: view.status,
        queue_reason: view.queue_reason,
        progress: finite_percent(view.progress),
        total_bytes: view.total_bytes,
        downloaded_bytes: view.downloaded_bytes,
        speed_bytes_per_sec: view.speed_bytes_per_sec,
        error: view.error,
        created_at_ms: view.created_at_ms,
        watched: view.watched,
        playback_progress: finite_fraction(view.playback_progress),
        playback_time_left_ms: view.playback_time_left_ms,
        subtitle_languages: view.subtitle_languages,
        audio_languages: view.audio_languages,
        tracks_probed: view.tracks_probed,
        missing_preferred_audio: view.missing_preferred_audio,
        missing_preferred_subtitle: view.missing_preferred_subtitle,
        failed_asset_count: view.failed_asset_count,
        file_available: view.file_available,
        drive_available: view.drive_available,
        can_play: view.can_play,
        is_own_profile: view.is_own_profile,
    }
}

pub(crate) fn to_download_title(view: DownloadTitleView) -> ffi::DownloadTitleData {
    ffi::DownloadTitleData {
        key: view.key,
        meta_id: view.meta_id,
        media_type: view.media_type,
        title: view.title,
        poster_url: view.poster_url,
        background_url: view.background_url,
        owner_profile_id: view.owner_profile_id,
        is_own_profile: view.is_own_profile,
        is_individual_files: view.is_individual_files,
        total_bytes: view.total_bytes,
        downloaded_bytes: view.downloaded_bytes,
        aggregate_status: view.aggregate_status,
        aggregate_progress: finite_percent(view.aggregate_progress),
        finished_count: view.finished_count,
        items: view.items.into_iter().map(to_download_item).collect(),
    }
}

pub(crate) fn to_download_progress_patch(
    patch: DownloadProgressPatch,
) -> ffi::DownloadProgressPatchData {
    ffi::DownloadProgressPatchData {
        id: patch.id,
        status: patch.status,
        queue_reason: patch.queue_reason,
        progress: finite_percent(patch.progress),
        downloaded_bytes: patch.downloaded_bytes,
        total_bytes: patch.total_bytes,
        speed_bytes_per_sec: patch.speed_bytes_per_sec,
    }
}

pub(crate) fn to_downloads_disk_usage(
    usage: &DownloadsDiskUsageView,
) -> ffi::DownloadsDiskUsageData {
    ffi::DownloadsDiskUsageData {
        media_bytes: usage.media_bytes,
        asset_bytes: usage.asset_bytes,
        reserved_bytes: usage.reserved_bytes,
        available_bytes: usage.available_bytes,
        available_known: usage.available_known,
        drive_available: usage.drive_available,
        download_count: usage.download_count,
    }
}

pub(crate) fn to_download_estimate(view: DownloadEstimateView) -> ffi::DownloadEstimateData {
    ffi::DownloadEstimateData {
        selection_id: view.selection_id,
        total_bytes: view.total_bytes,
        cached_bytes: view.cached_bytes,
        remaining_network_bytes: view.remaining_network_bytes,
        required_destination_bytes: view.required_destination_bytes,
        available_bytes: view.available_bytes,
        available_known: view.available_known,
        has_enough_space: view.has_enough_space,
        error: view.error,
    }
}

pub(crate) fn to_downloads_sync(view: DownloadsSyncView) -> ffi::DownloadsSyncData {
    ffi::DownloadsSyncData {
        loaded: view.loaded,
        failed: view.failed,
        authenticated: view.authenticated,
        can_add: view.can_add,
        server_mismatch: view.server_mismatch,
        is_online: view.is_online,
        active_count: view.active_count,
        total_speed_bytes_per_sec: view.total_speed_bytes_per_sec,
        disk_usage: to_downloads_disk_usage(&view.disk_usage),
        titles: view.titles.into_iter().map(to_download_title).collect(),
    }
}

pub(crate) fn to_download_toast(view: DownloadToastView) -> ffi::DownloadToastData {
    ffi::DownloadToastData {
        message: view.message,
        is_error: view.is_error,
        undo_ids: view.undo_ids,
        undo_timeout_ms: view.undo_timeout_ms,
    }
}

pub(crate) fn to_search_download(view: LocalSearchDownloadView) -> ffi::SearchDownloadData {
    ffi::SearchDownloadData {
        download_id: view.download_id,
        meta_id: view.meta_id,
        media_type: view.media_type,
        video_id: view.video_id,
        title: view.title,
        subtitle: view.subtitle,
        poster_url: view.poster_url,
        status: view.status,
    }
}

pub(crate) fn to_player_load_media(view: PlayerLoadMediaView) -> ffi::PlayerLoadMediaData {
    ffi::PlayerLoadMediaData {
        generation: view.generation,
        url: view.url,
        http_headers: view
            .http_headers
            .into_iter()
            .map(to_player_http_header)
            .collect(),
        title: view.title,
        stream_label: view.stream_label,
        start_offset_secs: view.start_offset_secs,
        is_series: view.is_series,
        active_video_id: view.active_video_id,
        subtitles: view.subtitles.into_iter().map(to_player_subtitle).collect(),
        is_local: view.is_local,
    }
}

pub(crate) fn to_player_subtitle_style(
    view: PlayerSubtitleStyleView,
) -> ffi::PlayerSubtitleStyleData {
    ffi::PlayerSubtitleStyleData {
        language: view.language,
        auto_select: view.auto_select,
        font: view.font,
        size_percent: view.size_percent,
        bold: view.bold,
        offset_percent: view.offset_percent,
        ass_styling: view.ass_styling,
        text_color_hex: view.text_color_hex,
        background_color_hex: view.background_color_hex,
        outline_color_hex: view.outline_color_hex,
        seek_step_seconds: view.seek_step_seconds,
        short_seek_step_seconds: view.short_seek_step_seconds,
        next_video_popup_seconds: view.next_video_popup_seconds,
        audio_language: view.audio_language,
    }
}

pub(crate) fn to_player_skip_segment(view: PlayerSkipSegmentView) -> ffi::PlayerSkipSegmentData {
    let start_secs = if view.start_secs.is_finite() {
        view.start_secs.max(0.0)
    } else {
        0.0
    };
    let end_secs = if view.end_secs.is_finite() {
        view.end_secs.max(start_secs)
    } else {
        start_secs
    };
    ffi::PlayerSkipSegmentData {
        kind: view.kind,
        label: view.label,
        start_secs,
        end_secs,
    }
}

pub(crate) fn to_player_episode_summary(
    view: Option<Box<PlayerEpisodeSelectorView>>,
) -> ffi::PlayerEpisodeSummaryData {
    match view {
        Some(selector) => ffi::PlayerEpisodeSummaryData {
            has_episode_selector: true,
            meta_id: selector.meta_id,
            active_season: selector.active_season,
            active_episode_idx: selector.active_episode_idx,
            active_video_id: selector.active_video_id,
            has_next_episode: selector.has_next_episode,
            next_episode_title: selector.next_episode_title,
            series_name: selector.series_name,
        },
        None => ffi::PlayerEpisodeSummaryData {
            has_episode_selector: false,
            meta_id: String::new(),
            active_season: -1,
            active_episode_idx: -1,
            active_video_id: String::new(),
            has_next_episode: false,
            next_episode_title: String::new(),
            series_name: String::new(),
        },
    }
}

fn to_player_media_command(command: PlayerMediaCommand) -> (&'static str, f64) {
    match command {
        PlayerMediaCommand::Play => ("play", 0.0),
        PlayerMediaCommand::Pause => ("pause", 0.0),
        PlayerMediaCommand::TogglePause => ("toggle-pause", 0.0),
        PlayerMediaCommand::Stop => ("stop", 0.0),
        PlayerMediaCommand::Next => ("next", 0.0),
        PlayerMediaCommand::SeekRelativeSecs(delta) => ("seek-relative", delta),
        PlayerMediaCommand::SeekAbsoluteSecs(pos) => ("seek-absolute", pos),
    }
}

pub(crate) fn to_addon_item(view: AddonItemView) -> ffi::AddonItemData {
    ffi::AddonItemData {
        id: view.id,
        name: view.name,
        version: view.version,
        description: view.description,
        logo_url: view.logo_url,
        is_installed: view.is_installed,
        transport_url: view.transport_url,
        configuration_url: view.configuration_url,
        types_label: view.types_label,
        configurable: view.configurable,
        configuration_required: view.configuration_required,
        supports_movie: view.supports_movie,
        supports_series: view.supports_series,
        supports_anime: view.supports_anime,
        supports_tv: view.supports_tv,
        background_url: view.background_url,
        adult: view.adult,
        p2p: view.p2p,
        official: view.official,
        protected_addon: view.protected,
    }
}

fn empty_addon_item_data() -> ffi::AddonItemData {
    ffi::AddonItemData {
        id: String::new(),
        name: String::new(),
        version: String::new(),
        description: String::new(),
        logo_url: String::new(),
        is_installed: false,
        transport_url: String::new(),
        configuration_url: String::new(),
        types_label: String::new(),
        configurable: false,
        configuration_required: false,
        supports_movie: false,
        supports_series: false,
        supports_anime: false,
        supports_tv: false,
        background_url: String::new(),
        adult: false,
        p2p: false,
        official: false,
        protected_addon: false,
    }
}

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "Matches UiEvent::AddonsSync fields"
)]
pub(crate) fn to_addons_sync(
    has_next_page: bool,
    items: Vec<AddonItemView>,
) -> ffi::AddonsSyncData {
    ffi::AddonsSyncData {
        has_next_page,
        items: items.into_iter().map(to_addon_item).collect(),
    }
}

pub(crate) fn to_addon_details_sync(view: AddonDetailsSyncView) -> ffi::AddonDetailsSyncData {
    ffi::AddonDetailsSyncData {
        loading: view.loading,
        error: view.error,
        has_addon: view.addon.is_some(),
        addon: view.addon.map_or_else(empty_addon_item_data, to_addon_item),
        configurable: view.configurable,
        configuration_required: view.configuration_required,
    }
}

pub(crate) fn dispatch_image_fetched(receiver: usize, result: &ffi::ImageResultData) {
    #[cfg(not(test))]
    ffi::on_image_fetched(receiver, result);
    #[cfg(test)]
    let _ = (receiver, result);
}

#[cfg_attr(
    test,
    expect(
        dead_code,
        reason = "startup state dispatch is only active in production FFI linkage"
    )
)]
pub(crate) fn dispatch_initial_state(receiver: usize, active: &ActiveControllers) {
    #[cfg(not(test))]
    {
        let auth_snapshot = active.auth.current_snapshot();
        let presence = if auth_snapshot.authenticated {
            AuthPresence::Authenticated
        } else if active.ui_state.guest_mode() {
            AuthPresence::Guest
        } else {
            AuthPresence::SignedOut
        };
        let auth_state = to_auth_state(
            presence,
            auth_snapshot.email,
            auth_snapshot.avatar_letter,
            auth_snapshot.avatar_url.unwrap_or_default(),
        );
        ffi::on_auth_updated(receiver, &auth_state);

        // Replay from long-lived controller state (once at startup):
        // the one place a converter still receives a clone, by necessity.
        let bootstrap = to_settings_bootstrap(active.settings_bootstrap.clone());
        ffi::on_settings_bootstrapped(receiver, &bootstrap);

        let nav_snapshot = active.navigation.snapshot();
        let nav_state = to_navigation_state(nav_snapshot);
        ffi::on_navigation_changed(receiver, &nav_state);
    }
    #[cfg(test)]
    let _ = (receiver, active);
}

// Handlers consume `UiEvent` by value and move view strings into FFI
// structs, avoiding roughly six string clones per card per sync.
// `dispatch_ui_event` routes by discriminant, so each event moves once.
#[cfg(not(test))]
fn dispatch_auth_event(
    receiver: usize,
    ui_state: &Arc<AppUiState>,
    controllers: &Weak<Mutex<Option<Arc<ActiveControllers>>>>,
    event: UiEvent,
) {
    match event {
        UiEvent::AuthUpdated {
            email,
            avatar_letter,
        } => {
            let avatar_url = if email.is_empty() {
                String::new()
            } else {
                let auth = controllers.upgrade().and_then(|controllers| {
                    controllers
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref()
                        .map(|c| c.auth.clone())
                });
                auth.and_then(|a| a.current_snapshot().avatar_url)
                    .unwrap_or_default()
            };
            let presence = if !email.is_empty() {
                AuthPresence::Authenticated
            } else if ui_state.guest_mode() {
                AuthPresence::Guest
            } else {
                AuthPresence::SignedOut
            };
            let state = to_auth_state(presence, email, avatar_letter, avatar_url);
            ffi::on_auth_updated(receiver, &state);
        }
        UiEvent::AuthLoading(loading) => {
            ffi::on_auth_loading(receiver, loading);
        }
        UiEvent::AuthError(error) => {
            ffi::on_auth_error(receiver, &error);
        }
        UiEvent::GuestLogin => {
            ffi::on_guest_login(receiver);
        }
        UiEvent::LoggedOut => {
            ffi::on_logged_out(receiver);
        }
        // Routed here by `matches!` in `dispatch_ui_event`.
        _ => {}
    }
}

#[cfg(not(test))]
fn dispatch_details_event(receiver: usize, event: UiEvent) {
    match event {
        UiEvent::DetailsLoading(loading) => ffi::on_details_loading(receiver, loading),
        UiEvent::DetailsSynced(view) => {
            let data = to_details_sync(view);
            ffi::on_details_synced(receiver, &data);
        }
        UiEvent::DetailsUserRatingSynced(view) => {
            let data = to_details_user_rating(view);
            ffi::on_details_user_rating(receiver, &data);
        }
        UiEvent::DetailsLibraryFlagsUpdated {
            is_in_library,
            is_watched,
            notifications_enabled,
        } => ffi::on_details_library_flags(
            receiver,
            is_in_library,
            is_watched,
            notifications_enabled,
        ),
        UiEvent::DetailsActiveSeason(season) => ffi::on_details_active_season(receiver, season),
        UiEvent::DetailsTrailerSelectionId(selection_id) => {
            ffi::on_details_trailer_id(receiver, &selection_id);
        }
        UiEvent::StreamSelectionsSynced { streams, providers } => {
            let converted: Vec<ffi::StreamLinkData> =
                streams.into_iter().map(to_stream_link).collect();
            ffi::on_streams_synced(receiver, &converted, &providers);
        }
        UiEvent::DetailsStreamLoadingCount(count) => {
            ffi::on_details_stream_loading_count(receiver, count);
        }
        UiEvent::RankingSettings {
            mode,
            show_filtered,
        } => ffi::on_ranking_settings(receiver, &mode, show_filtered),
        UiEvent::PlayerOpening(view) => {
            let data = to_player_opening(view);
            ffi::on_player_opening(receiver, &data);
        }
        // Routed here by `matches!` in `dispatch_ui_event`.
        _ => {}
    }
}

#[cfg(not(test))]
fn dispatch_player_event(receiver: usize, event: UiEvent) {
    match event {
        UiEvent::PlayerLoadMedia(view) => {
            let data = to_player_load_media(view);
            ffi::on_player_load_media(receiver, &data);
        }
        UiEvent::PlayerSubtitlesUpdated(subtitles) => {
            let converted: Vec<ffi::PlayerSubtitleData> =
                subtitles.into_iter().map(to_player_subtitle).collect();
            ffi::on_player_subtitles_updated(receiver, &converted);
        }
        UiEvent::PlayerSubtitleStyleSynced(view) => {
            let data = to_player_subtitle_style(view);
            ffi::on_player_subtitle_style_synced(receiver, &data);
        }
        UiEvent::PlayerEpisodeSelectorUpdated(view) => {
            let data = to_player_episode_summary(view);
            ffi::on_player_episode_summary_updated(receiver, &data);
        }
        UiEvent::PlayerSkipSegment { visible, label } => {
            ffi::on_player_skip_segment(receiver, visible, &label);
        }
        UiEvent::PlayerSkipSegmentsUpdated(segments) => {
            let converted: Vec<ffi::PlayerSkipSegmentData> = segments
                .into_iter()
                .filter(|seg| {
                    seg.start_secs.is_finite()
                        && seg.end_secs.is_finite()
                        && seg.end_secs > seg.start_secs.max(0.0)
                })
                .map(to_player_skip_segment)
                .collect();
            ffi::on_player_skip_segments_updated(receiver, &converted);
        }
        UiEvent::PlayerSleepTimerLabel(label) => {
            ffi::on_player_sleep_timer_label(receiver, &label);
        }
        UiEvent::PlayerMediaCommand(command) => {
            let (name, value) = to_player_media_command(command);
            ffi::on_player_media_command(receiver, name, value);
        }
        UiEvent::PlayerError(message) => ffi::on_player_error(receiver, &message),
        UiEvent::PlayerCloseRequested {
            clear_details_stream_view,
        } => ffi::on_player_close_requested(receiver, clear_details_stream_view),
        UiEvent::PlayerEpisodeFallbackToDetails {
            episode_idx,
            clear_episode_selector,
        } => ffi::on_player_episode_fallback_to_details(
            receiver,
            episode_idx,
            clear_episode_selector,
        ),
        UiEvent::StreamingStatsUpdated(stats) => {
            if let Some(stats) = stats {
                ffi::on_streaming_stats_updated(
                    receiver,
                    true,
                    &stats.download_speed,
                    &stats.upload_speed,
                    stats.peer_count,
                    stats.stream_progress,
                );
            } else {
                ffi::on_streaming_stats_updated(receiver, false, "", "", 0, 0.0);
            }
        }
        _ => {}
    }
}

#[cfg(not(test))]
#[expect(
    clippy::too_many_lines,
    reason = "one match per catalog/search/settings domain event keeps the dispatch arms together"
)]
fn dispatch_catalog_and_search_event(receiver: usize, event: UiEvent) {
    match event {
        UiEvent::BoardSynced(view) => {
            let data = to_board_sync(view);
            ffi::on_board_synced(receiver, &data);
        }
        UiEvent::DiscoverSynced(view) => {
            let data = to_discover_sync(view);
            ffi::on_discover_synced(receiver, &data);
        }
        UiEvent::DiscoverHasNextPage(has_next_page) => {
            ffi::on_discover_has_next_page(receiver, has_next_page);
        }
        UiEvent::DiscoverResetScroll => ffi::on_discover_reset_scroll(receiver),
        UiEvent::LibrarySynced(view) => {
            let data = to_library_sync(view);
            ffi::on_library_synced(receiver, &data);
        }
        UiEvent::LibraryMeta {
            has_next_page,
            authenticated,
        } => ffi::on_library_meta(receiver, has_next_page, authenticated),
        UiEvent::LibraryContinueWatchingMode(enabled) => {
            ffi::on_library_continue_watching_mode(receiver, enabled);
        }
        UiEvent::LibraryResetScroll => ffi::on_library_reset_scroll(receiver),
        UiEvent::SelectLibraryContinueWatching => {
            ffi::on_select_library_continue_watching(receiver);
        }
        UiEvent::CalendarLoading(loading) => ffi::on_calendar_loading(receiver, loading),
        UiEvent::CalendarSynced(view) => {
            let data = to_calendar_sync(view);
            ffi::on_calendar_synced(receiver, &data);
        }
        UiEvent::SearchLocalSynced(suggestions) => {
            let converted: Vec<ffi::SearchSuggestionData> =
                suggestions.into_iter().map(to_search_suggestion).collect();
            ffi::on_search_local_synced(receiver, &converted);
        }
        UiEvent::SearchSubmitted { query } => ffi::on_search_submitted(receiver, &query),
        UiEvent::SearchResultsSynced(view) => {
            let data = to_search_results(view);
            ffi::on_search_results_synced(receiver, &data);
        }
        UiEvent::SearchHistorySynced(entries) => {
            let converted: Vec<ffi::SearchHistoryEntryData> =
                entries.into_iter().map(to_search_history_entry).collect();
            ffi::on_search_history_synced(receiver, &converted);
        }
        UiEvent::ContentSettingsSynced(view) => {
            let data = to_content_settings_sync(view);
            ffi::on_content_settings_synced(receiver, &data);
        }
        UiEvent::ContentSettingsSyncError(message) => {
            ffi::on_content_settings_sync_error(receiver, &message);
        }
        UiEvent::SettingsSynced(view) => {
            let data = to_settings_sync(view);
            ffi::on_settings_synced(receiver, &data);
        }
        UiEvent::BoardCatalogsSynced(view) => {
            let data = to_board_catalogs_sync(view);
            ffi::on_board_catalogs_synced(receiver, &data);
        }
        UiEvent::SettingsBootstrapped(view) => {
            let data = to_settings_bootstrap(view);
            ffi::on_settings_bootstrapped(receiver, &data);
        }
        UiEvent::StreamingServerConfigUpdated {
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
        } => {
            let data = to_streaming_server_config(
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
            );
            ffi::on_streaming_server_config_updated(receiver, &data);
        }
        UiEvent::TidbSettingsUpdated {
            has_api_key,
            show_intro,
            show_recap,
            show_credits,
            show_preview,
        } => {
            let data = to_tidb_settings(
                has_api_key,
                show_intro,
                show_recap,
                show_credits,
                show_preview,
            );
            ffi::on_tidb_settings_updated(receiver, &data);
        }
        UiEvent::VideoEngineSettingsUpdated(view) => {
            let data = to_video_engine_settings(view);
            ffi::on_video_engine_settings_updated(receiver, &data);
        }
        UiEvent::TorrentCacheSize(cache_size) => {
            ffi::on_torrent_cache_size(receiver, &cache_size);
        }
        UiEvent::StreamingLogsText(logs_text) => {
            ffi::on_streaming_logs_text(receiver, &logs_text);
        }
        UiEvent::AddonsSynced {
            has_next_page,
            items,
        } => {
            let data = to_addons_sync(has_next_page, items);
            ffi::on_addons_synced(receiver, &data);
        }
        UiEvent::AddonDetailsSynced(view) => {
            let data = to_addon_details_sync(view);
            ffi::on_addon_details_synced(receiver, &data);
        }
        UiEvent::OpenAddonDetails(transport_url) => {
            ffi::on_open_addon_details(receiver, &transport_url);
        }
        UiEvent::CommunityAddonsLoading => ffi::on_community_addons_loading(receiver),
        UiEvent::CommunityAddonsLoaded {
            items,
            has_next_page,
            append,
            revision,
        } => {
            if !client_core::community_addons::is_revision_current(revision) {
                return;
            }
            let converted: Vec<ffi::AddonItemData> = items.into_iter().map(to_addon_item).collect();
            ffi::on_community_addons_loaded(receiver, &converted, has_next_page, append, revision);
        }
        UiEvent::CommunityAddonsUnavailable { message, revision } => {
            if !client_core::community_addons::is_revision_current(revision) {
                return;
            }
            ffi::on_community_addons_unavailable(receiver, &message, revision);
        }
        UiEvent::CommunityAdultUnlocked => ffi::on_community_adult_unlocked(receiver),
        // Routed here by `matches!` in `dispatch_ui_event`.
        _ => {}
    }
}

#[cfg_attr(
    test,
    expect(
        dead_code,
        reason = "UiEvent FFI forwarding targets C++ callbacks not linked in unit tests"
    )
)]
#[expect(
    clippy::too_many_lines,
    reason = "discriminant routing plus the remaining shell/profile arms in one dispatch"
)]
pub(crate) fn dispatch_ui_event(
    receiver: usize,
    ui_state: &Arc<AppUiState>,
    controllers: &Weak<Mutex<Option<Arc<ActiveControllers>>>>,
    event: UiEvent,
) {
    #[cfg(not(test))]
    {
        // Route by discriminant (borrowed `matches!`, no move) so the
        // event moves into exactly one handler.
        if matches!(
            event,
            UiEvent::AuthUpdated { .. }
                | UiEvent::AuthLoading(_)
                | UiEvent::AuthError(_)
                | UiEvent::GuestLogin
                | UiEvent::LoggedOut
        ) {
            dispatch_auth_event(receiver, ui_state, controllers, event);
            return;
        }
        if matches!(
            event,
            UiEvent::DetailsLoading(_)
                | UiEvent::DetailsSynced(_)
                | UiEvent::DetailsUserRatingSynced(_)
                | UiEvent::DetailsLibraryFlagsUpdated { .. }
                | UiEvent::DetailsActiveSeason(_)
                | UiEvent::DetailsTrailerSelectionId(_)
                | UiEvent::StreamSelectionsSynced { .. }
                | UiEvent::DetailsStreamLoadingCount(_)
                | UiEvent::RankingSettings { .. }
                | UiEvent::PlayerOpening(_)
        ) {
            dispatch_details_event(receiver, event);
            return;
        }
        if matches!(
            event,
            UiEvent::PlayerLoadMedia(_)
                | UiEvent::PlayerSubtitlesUpdated(_)
                | UiEvent::PlayerSubtitleStyleSynced(_)
                | UiEvent::PlayerEpisodeSelectorUpdated(_)
                | UiEvent::PlayerSkipSegment { .. }
                | UiEvent::PlayerSkipSegmentsUpdated(_)
                | UiEvent::PlayerSleepTimerLabel(_)
                | UiEvent::PlayerMediaCommand(_)
                | UiEvent::PlayerError(_)
                | UiEvent::PlayerCloseRequested { .. }
                | UiEvent::PlayerEpisodeFallbackToDetails { .. }
                | UiEvent::StreamingStatsUpdated(_)
        ) {
            dispatch_player_event(receiver, event);
            return;
        }
        if matches!(
            event,
            UiEvent::BoardSynced(_)
                | UiEvent::DiscoverSynced(_)
                | UiEvent::DiscoverHasNextPage(_)
                | UiEvent::DiscoverResetScroll
                | UiEvent::LibrarySynced(_)
                | UiEvent::LibraryMeta { .. }
                | UiEvent::LibraryContinueWatchingMode(_)
                | UiEvent::LibraryResetScroll
                | UiEvent::SelectLibraryContinueWatching
                | UiEvent::CalendarLoading(_)
                | UiEvent::CalendarSynced(_)
                | UiEvent::SearchLocalSynced(_)
                | UiEvent::SearchSubmitted { .. }
                | UiEvent::SearchResultsSynced(_)
                | UiEvent::SearchHistorySynced(_)
                | UiEvent::ContentSettingsSynced(_)
                | UiEvent::ContentSettingsSyncError(_)
                | UiEvent::SettingsSynced(_)
                | UiEvent::BoardCatalogsSynced(_)
                | UiEvent::SettingsBootstrapped(_)
                | UiEvent::StreamingServerConfigUpdated { .. }
                | UiEvent::TidbSettingsUpdated { .. }
                | UiEvent::VideoEngineSettingsUpdated(_)
                | UiEvent::TorrentCacheSize(_)
                | UiEvent::StreamingLogsText(_)
                | UiEvent::AddonsSynced { .. }
                | UiEvent::AddonDetailsSynced(_)
                | UiEvent::OpenAddonDetails(_)
                | UiEvent::CommunityAddonsLoading
                | UiEvent::CommunityAddonsLoaded { .. }
                | UiEvent::CommunityAddonsUnavailable { .. }
                | UiEvent::CommunityAdultUnlocked
        ) {
            dispatch_catalog_and_search_event(receiver, event);
            return;
        }
        match event {
            UiEvent::ShowWindow => ffi::on_show_window(receiver),
            UiEvent::Loading(loading) => ffi::on_ui_loading(receiver, loading),
            UiEvent::ErrorMessage(message) => ffi::on_error_message(receiver, &message, false),
            UiEvent::CoreError(message) => ffi::on_error_message(receiver, &message, true),
            UiEvent::ServerStatus { url, status } => ffi::on_server_status(receiver, &url, &status),
            UiEvent::ProfileSwitchedCleanup => ffi::on_profile_switched_cleanup(receiver),
            UiEvent::SelectTab(tab) => ffi::on_select_tab(receiver, tab.index()),
            UiEvent::NavigationChanged(snapshot) => {
                let state = to_navigation_state(snapshot);
                ffi::on_navigation_changed(receiver, &state);
            }
            UiEvent::CloudProfilesUpdated(snapshot) => {
                let items: Vec<ffi::CloudProfileItem> = snapshot
                    .profiles
                    .into_iter()
                    .map(|profile| ffi::CloudProfileItem {
                        id: profile.id,
                        name: profile.name,
                        has_pin: profile.has_pin,
                        can_manage_addons: profile.can_manage_addons,
                        locked: profile.locked,
                        avatar: profile.avatar,
                        gravatar: profile.gravatar,
                        is_master: profile.is_master,
                        selected: profile.selected,
                        addons: profile.addons.into_iter().map(to_addon_item).collect(),
                    })
                    .collect();
                ffi::on_cloud_profiles_updated(
                    receiver,
                    &ffi::CloudProfilesData {
                        profiles: items,
                        is_master_account: snapshot.is_master_account,
                        can_manage_profiles: snapshot.can_manage_profiles,
                        max_profiles: snapshot.max_profiles,
                        active_profile_id: snapshot.active_profile_id.unwrap_or_default(),
                        addons_locked: snapshot.addons_locked,
                        can_manage_addons: snapshot.can_manage_addons,
                        profile_lock_timeout_ms: snapshot.profile_lock_timeout_ms,
                        can_edit_profile_lock_timeout: snapshot.can_edit_profile_lock_timeout,
                        idle_lock_eligible: snapshot.idle_lock_eligible,
                        profile_lock_last_activity_ms: snapshot.profile_lock_last_activity_ms,
                    },
                );
            }
            UiEvent::AddonPermissionsUpdated {
                addons_locked,
                can_manage_addons,
            } => {
                ffi::on_addon_permissions_changed(receiver, addons_locked, can_manage_addons);
            }
            UiEvent::ProfilePickerState {
                open,
                locked,
                error,
            } => {
                ffi::on_profile_picker_state(receiver, open, locked, &error);
            }
            UiEvent::ProfileManagerError(message) => {
                ffi::on_profile_manager_message(receiver, &message);
            }
            UiEvent::ProfileManagerCompleted => {
                ffi::on_profile_manager_completed(receiver);
            }
            UiEvent::AccountImported {
                library_items_imported,
                addons_imported,
                library_items_skipped,
                addons_skipped,
            } => {
                ffi::on_account_imported(
                    receiver,
                    library_items_imported,
                    addons_imported,
                    library_items_skipped,
                    addons_skipped,
                );
            }
            UiEvent::DataExportSynced(view) => {
                ffi::on_data_export_synced(
                    receiver,
                    view.loading,
                    view.state.unwrap_or(0),
                    view.detail.as_deref().unwrap_or(""),
                );
            }
            UiEvent::DownloadsSynced(view) => {
                let data = to_downloads_sync(view);
                ffi::on_downloads_synced(receiver, &data);
            }
            UiEvent::DownloadProgressUpdated(patch) => {
                let data = to_download_progress_patch(patch);
                ffi::on_download_progress_updated(receiver, &data);
            }
            UiEvent::DownloadEstimateUpdated(view) => {
                let data = to_download_estimate(view);
                ffi::on_download_estimate_updated(receiver, &data);
            }
            UiEvent::DownloadToast(view) => {
                let data = to_download_toast(view);
                ffi::on_download_toast(receiver, &data);
            }
            UiEvent::SearchDownloadsSynced(items) => {
                let data: Vec<ffi::SearchDownloadData> =
                    items.into_iter().map(to_search_download).collect();
                ffi::on_search_downloads_synced(receiver, &data);
            }
            UiEvent::PlayerDownloadStateUpdated {
                download_id,
                status,
                progress,
                can_download,
                is_local_playback,
            } => {
                ffi::on_player_download_state_updated(
                    receiver,
                    &download_id,
                    &status,
                    finite_fraction(progress),
                    can_download,
                    is_local_playback,
                );
            }
            UiEvent::DownloadsActiveCountChanged(count) => {
                ffi::on_downloads_active_count_changed(receiver, count);
            }
            _ => {}
        }
    }

    #[cfg(test)]
    let _ = (receiver, ui_state, controllers, event);
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use client_core::{
        navigation::{DetailsPresentation, NavigationSnapshot, Route, Tab},
        ui::{
            AddonDetailsSyncView, AddonItemView, BoardCatalogEntryView, BoardCatalogsSyncView,
            BoardSectionView, BoardSyncView, CalendarCellView, CalendarMediaItemView,
            CalendarRowView, CalendarSyncView, ContentSettingsItemView, ContentSettingsSyncView,
            DetailsSyncView, DetailsUserRatingView, DiscoverFilterOptionView, DiscoverSyncView,
            EpisodeItemView, LibrarySyncView, MediaCardView, PlayerEpisodeSelectorView,
            PlayerHttpHeaderView, PlayerLoadMediaView, PlayerMediaCommand, PlayerOpeningView,
            PlayerSkipSegmentView, PlayerSubtitleStyleView, PlayerSubtitleView, RecentSearchView,
            SearchResultsSyncView, SearchSuggestionView, SettingsSyncView, SpotlightItemView,
            StreamLinkView, UiEvent, UiHandle,
        },
    };

    use super::{
        AuthPresence, to_addon_details_sync, to_addon_item, to_addons_sync, to_auth_state,
        to_board_catalogs_sync, to_board_sync, to_calendar_sync, to_content_settings_sync,
        to_details_sync, to_details_user_rating, to_discover_sync, to_library_sync, to_media_card,
        to_navigation_state, to_player_episode_summary, to_player_load_media,
        to_player_media_command, to_player_opening, to_player_skip_segment,
        to_player_subtitle_style, to_search_history_entry, to_search_results, to_search_suggestion,
        to_settings_bootstrap, to_settings_sync, to_stream_link, to_streaming_server_config,
        to_tidb_settings, to_video_engine_settings,
    };
    use crate::bridge_impl::{QtUiSink, ping};

    fn sample_card() -> MediaCardView {
        MediaCardView {
            id: "tt01".to_owned(),
            media_type: "movie".to_owned(),
            video_id: "tt01".to_owned(),
            title: "Odyssey".to_owned(),
            poster_url: "https://example.com/p.jpg".to_owned(),
            description: "Epic".to_owned(),
            show_checkmark: true,
            show_progress: true,
            progress_value: 0.5,
            new_videos: 2,
            can_play: true,
            is_offline_available: false,
        }
    }

    #[test]
    fn ping_echoes_trimmed_message_and_handles_blank_input() {
        assert_eq!(ping("  hello qt  "), "Rust pong: hello qt");
        assert_eq!(ping("   "), "Rust pong (empty message)");
    }

    #[test]
    fn qt_ui_sink_forwards_loading_and_quit_events() {
        let loading_seen = Arc::new(AtomicBool::new(true));
        let quit_seen = Arc::new(AtomicBool::new(false));

        let sink = QtUiSink::new(
            {
                let loading_seen = Arc::clone(&loading_seen);
                move |event| {
                    if let UiEvent::Loading(value) = event {
                        loading_seen.store(value, Ordering::SeqCst);
                    }
                }
            },
            {
                let quit_seen = Arc::clone(&quit_seen);
                move || {
                    quit_seen.store(true, Ordering::SeqCst);
                }
            },
        );

        let handle = UiHandle::new(sink);
        handle.emit(UiEvent::Loading(false));
        handle.quit();

        assert!(!loading_seen.load(Ordering::SeqCst));
        assert!(quit_seen.load(Ordering::SeqCst));
    }

    #[test]
    fn maps_navigation_snapshot_routes_and_flags() {
        let mut snapshot = NavigationSnapshot {
            routes: vec![
                Route::Tab(Tab::Discover),
                Route::Search {
                    query: "odyssey".to_owned(),
                },
                Route::Details {
                    media_id: "tt12345".to_owned(),
                },
            ],
            revision: 4,
            discover_preview_id: Some("tt999".to_owned()),
            can_go_forward: true,
        };

        let mapped = to_navigation_state(snapshot.clone());
        assert_eq!(mapped.active_tab, 6);
        assert!(mapped.show_details);
        assert!(!mapped.show_player);
        assert!(mapped.can_go_back);
        assert!(mapped.can_go_forward);
        assert_eq!(mapped.search_query, "odyssey");
        assert_eq!(mapped.details_media_id, "tt12345");
        assert_eq!(mapped.discover_preview_id, "tt999");

        snapshot.can_go_forward = false;
        let no_forward = to_navigation_state(snapshot);
        assert!(!no_forward.can_go_forward);
    }

    #[test]
    fn converts_auth_state() {
        let state = to_auth_state(
            AuthPresence::Authenticated,
            "user@example.com".to_owned(),
            "U".to_owned(),
            "https://example.com/avatar.png".to_owned(),
        );
        assert!(state.authenticated);
        assert!(!state.guest);
        assert_eq!(state.avatar_url, "https://example.com/avatar.png");

        let signed_out = to_auth_state(
            AuthPresence::SignedOut,
            String::new(),
            String::new(),
            String::new(),
        );
        assert!(!signed_out.authenticated);
        assert!(!signed_out.guest);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "checks each field of the shared settings snapshot"
    )]
    fn maps_settings_projection() {
        let view = SettingsSyncView {
            locale: "en-US".to_owned(),
            interface_language: "English".to_owned(),
            subtitles_language: "Spanish".to_owned(),
            hardware_acceleration: true,
            binge_watching: false,
            discord_rpc_enabled: true,
            hide_spoilers: false,
            gamepad_support: true,
            play_in_background: false,
            subtitles_auto_select: true,
            subtitles_font: "Arial".to_owned(),
            subtitles_size: "125".to_owned(),
            subtitles_bold: true,
            subtitles_offset: "20".to_owned(),
            seek_duration: "12".to_owned(),
            seek_short_duration: "5".to_owned(),
            next_video_popup_duration: "3".to_owned(),
            external_player: String::new(),
            audio_language: "English".to_owned(),
            ass_subtitles_styling: false,
            subtitles_text_color: Some(client_core::config::RgbaColor {
                r: 0xFE,
                g: 0xDC,
                b: 0xBA,
                a: 0x80,
            }),
            subtitles_background_color: None,
            subtitles_outline_color: None,
            user_id: "user-1".to_owned(),
            trakt_authenticated: true,
            streaming_server_url: "https://server.example".to_owned(),
            streaming_server_urls: vec!["https://server.example".to_owned()],
            streaming_server_status: "Online".to_owned(),
            streaming_https_endpoint: Some("https://remote.example".to_owned()),
            streaming_https_endpoint_options: vec![
                "Disabled".to_owned(),
                "https://remote.example".to_owned(),
            ],
            streaming_transcode_profile: None,
            streaming_transcode_profile_options: vec!["Disabled".to_owned()],
            streaming_remote_url: String::new(),
            pause_on_minimize: false,
            board_spotlight_enabled: false,
            board_spotlight_show_catalog_rows: true,
            quit_on_close: true,
            esc_exit_fullscreen: true,
            interface_scale: 125,
            player_seek_step_seconds: 10.0,
            player_subtitle_size_percent: 100.0,
            player_subtitle_offset_percent: 100.0,
            profile_lock_timeout_ms: 0,
        };
        let data = to_settings_sync(view);
        assert_eq!(data.interface_language, "English");
        assert_eq!(data.subtitles_language, "Spanish");
        assert_eq!(data.subtitles_size, 125);
        assert!(data.subtitles_bold);
        assert_eq!(data.subtitles_offset, 20);
        assert_eq!(data.seek_duration, 12);
        assert_eq!(data.seek_short_duration, 5);
        assert_eq!(data.next_video_popup_duration, 3);
        assert_eq!(data.subtitles_text_color, 0x80FE_DCBA);
        assert_eq!(
            super::rgba_from_argb(data.subtitles_text_color),
            client_core::config::RgbaColor {
                r: 0xFE,
                g: 0xDC,
                b: 0xBA,
                a: 0x80,
            }
        );
        assert!(data.hardware_acceleration);
        assert!(!data.binge_watching);
        assert!(!data.pause_on_minimize);
        assert!(data.quit_on_close);
        assert!(data.trakt_authenticated);
        assert_eq!(data.streaming_server_urls, vec!["https://server.example"]);
        assert_eq!(data.streaming_https_endpoint, "https://remote.example");
        assert_eq!(data.streaming_transcode_profile, "");
        // Every remaining field, with the asymmetric values set above,
        // so a swapped or dropped projection fails here.
        assert_eq!(data.audio_language, "English");
        assert!(data.discord_rpc_enabled);
        assert!(!data.hide_spoilers);
        assert!(data.gamepad_support);
        assert!(!data.play_in_background);
        assert!(data.esc_exit_fullscreen);
        assert!(!data.board_spotlight_enabled);
        assert!(data.board_spotlight_show_catalog_rows);
        assert_eq!(data.interface_scale, 125);
        assert_eq!(data.user_id, "user-1");
        assert_eq!(data.streaming_server_url, "https://server.example");
        assert_eq!(data.streaming_server_status, "Online");
        assert_eq!(
            data.streaming_https_endpoint_options,
            vec!["Disabled", "https://remote.example"]
        );
        assert_eq!(data.streaming_transcode_profile_options, vec!["Disabled"]);
        assert_eq!(data.streaming_remote_url, "");

        let bootstrap =
            to_settings_bootstrap(client_core::models::settings::SettingsBootstrapView {
                interface_language_options: vec!["English".to_owned(), "Spanish".to_owned()],
                spatial_audio_mode_label: String::new(),
                spatial_audio_status: String::new(),
                tidb_show_intro: true,
                tidb_show_recap: false,
                tidb_show_credits: true,
                tidb_show_preview: false,
                custom_titlebar: true,
                app_version: "0.1.0".to_owned(),
                build_version: "abc123def456".to_owned(),
            });
        assert_eq!(bootstrap.interface_language_options.len(), 2);
        assert!(bootstrap.tidb_show_intro);
        assert!(!bootstrap.tidb_show_recap);
        assert!(bootstrap.tidb_show_credits);
        assert!(!bootstrap.tidb_show_preview);
        assert!(bootstrap.custom_titlebar);
        assert_eq!(bootstrap.app_version, "0.1.0");
        assert_eq!(bootstrap.build_version, "abc123def456");
    }

    #[test]
    fn maps_player_skip_segment_and_sanitizes_bounds() {
        let valid = to_player_skip_segment(PlayerSkipSegmentView {
            kind: "recap".to_owned(),
            label: "Recap".to_owned(),
            start_secs: 12.5,
            end_secs: 45.0,
        });
        assert_eq!(valid.kind, "recap");
        assert_eq!(valid.label, "Recap");
        assert!((valid.start_secs - 12.5).abs() < 0.001);
        assert!((valid.end_secs - 45.0).abs() < 0.001);

        let sanitized = to_player_skip_segment(PlayerSkipSegmentView {
            kind: "intro".to_owned(),
            label: "Intro".to_owned(),
            start_secs: -10.0,
            end_secs: f64::NAN,
        });
        assert_eq!(sanitized.start_secs, 0.0);
        assert_eq!(sanitized.end_secs, 0.0);

        let inverted = to_player_skip_segment(PlayerSkipSegmentView {
            kind: "credits".to_owned(),
            label: "Credits".to_owned(),
            start_secs: 100.0,
            end_secs: 80.0,
        });
        assert_eq!(inverted.start_secs, 100.0);
        assert_eq!(inverted.end_secs, 100.0);

        let infinite = to_player_skip_segment(PlayerSkipSegmentView {
            kind: "preview".to_owned(),
            label: "Preview".to_owned(),
            start_secs: f64::NEG_INFINITY,
            end_secs: f64::INFINITY,
        });
        assert_eq!(infinite.start_secs, 0.0);
        assert_eq!(infinite.end_secs, 0.0);
    }

    #[test]
    fn maps_streaming_server_config_and_tidb_projections() {
        // Alternating booleans: any adjacent-field swap in the
        // projection (dht<->pex, proxy hostnames<->peer, ...) flips
        // at least one assertion.
        let data = to_streaming_server_config(
            "10.0 GB".to_owned(),
            "/data/cache".to_owned(),
            true,
            false,
            true,
            false,
            "9.9.9".to_owned(),
            "Fast".to_owned(),
            false,
            "Require".to_owned(),
            true,
            false,
            true,
            false,
            "SOCKS5 (Password)".to_owned(),
            "proxy.example".to_owned(),
            1080,
            "alice".to_owned(),
            "s3cret".to_owned(),
            true,
            false,
            true,
            false,
        );
        assert_eq!(data.cache_size, "10.0 GB");
        assert_eq!(data.cache_root, "/data/cache");
        assert!(data.seeding);
        assert!(!data.dht);
        assert!(data.pex);
        assert!(!data.lsd);
        assert_eq!(data.server_version, "9.9.9");
        assert_eq!(data.torrent_profile, "Fast");
        assert!(!data.proxy_streams_enabled);
        assert_eq!(data.bt_encryption_mode, "Require");
        assert!(data.bt_anonymous_mode);
        assert!(!data.bt_allow_multiple_connections_per_ip);
        assert!(data.bt_validate_https_trackers);
        assert!(!data.bt_ssrf_mitigation);
        assert_eq!(data.bt_proxy_type, "SOCKS5 (Password)");
        assert_eq!(data.bt_proxy_host, "proxy.example");
        assert_eq!(data.bt_proxy_port, 1080);
        assert_eq!(data.bt_proxy_username, "alice");
        assert_eq!(data.bt_proxy_password, "s3cret");
        assert!(data.bt_proxy_hostnames);
        assert!(!data.bt_proxy_peer_connections);
        assert!(data.bt_proxy_tracker_connections);
        assert!(!data.bt_proxy_send_host_in_connect);

        let tidb = to_tidb_settings(true, false, true, false, true);
        assert!(tidb.has_api_key);
        assert!(!tidb.show_intro);
        assert!(tidb.show_recap);
        assert!(!tidb.show_credits);
        assert!(tidb.show_preview);
    }

    #[test]
    fn maps_video_engine_settings_projection() {
        let video = to_video_engine_settings(client_core::ui::VideoEngineSettingsView {
            video_renderer: "gpu".to_owned(),
            hwdec_override: "vaapi-copy".to_owned(),
            display_resample_sync: true,
            interpolation_mode: "motion".to_owned(),
            motion_strength: 0.4,
            dv_p7_el_fallback: true,
            tone_mapping: "bt.2390".to_owned(),
            target_peak: "standard".to_owned(),
            deband_preset: "medium".to_owned(),
            deinterlace_mode: "off".to_owned(),
            scaling_profile: "high-quality".to_owned(),
            audio_device: "pipewire/dac".to_owned(),
            audio_passthrough_enabled: true,
            audio_passthrough_codecs: vec!["ac3".to_owned(), "truehd".to_owned()],
            audio_channels: "5.1".to_owned(),
            audio_normalize_downmix: true,
            audio_loudness_preset: "night".to_owned(),
            volume_max: 200,
            audio_pitch_correction: false,
            sub_ass_override: "strip".to_owned(),
            secondary_sub_scale: 0.85,
            secondary_sub_pos: 12,
            sub_hdr_peak: "150".to_owned(),
            sub_fix_timing: true,
            cache_preset: "large".to_owned(),
            seek_precision: "keyframe".to_owned(),
            screenshot_format: "webp".to_owned(),
            custom_shader_paths: vec!["/s/a.glsl".to_owned()],
            advanced_mpv_options: vec!["gamma=2".to_owned()],
        });
        assert_eq!(video.video_renderer, "gpu");
        assert_eq!(video.hwdec_override, "vaapi-copy");
        assert!(video.display_resample_sync);
        assert_eq!(video.interpolation_mode, "motion");
        assert!((video.motion_strength - 0.4).abs() < f32::EPSILON);
        assert!(video.dv_p7_el_fallback);
        assert_eq!(video.tone_mapping, "bt.2390");
        assert_eq!(video.target_peak, "standard");
        assert_eq!(video.deband_preset, "medium");
        assert_eq!(video.deinterlace_mode, "off");
        assert_eq!(video.scaling_profile, "high-quality");
        assert_eq!(video.audio_device, "pipewire/dac");
        assert!(video.audio_passthrough_enabled);
        assert_eq!(video.audio_passthrough_codecs, vec!["ac3", "truehd"]);
        assert_eq!(video.audio_channels, "5.1");
        assert!(video.audio_normalize_downmix);
        assert_eq!(video.audio_loudness_preset, "night");
        assert_eq!(video.volume_max, 200);
        assert!(!video.audio_pitch_correction);
        assert_eq!(video.sub_ass_override, "strip");
        assert!((video.secondary_sub_scale - 0.85).abs() < f32::EPSILON);
        assert_eq!(video.secondary_sub_pos, 12);
        assert_eq!(video.sub_hdr_peak, "150");
        assert!(video.sub_fix_timing);
        assert_eq!(video.cache_preset, "large");
        assert_eq!(video.seek_precision, "keyframe");
        assert_eq!(video.screenshot_format, "webp");
        assert_eq!(video.custom_shader_paths, vec!["/s/a.glsl"]);
        assert_eq!(video.advanced_mpv_options, vec!["gamma=2"]);
    }

    #[test]
    fn maps_content_settings_projection() {
        let view = ContentSettingsSyncView {
            can_customize: true,
            authenticated: true,
            target_profile_id: "sub-1".to_owned(),
            target_profile_name: "Kids".to_owned(),
            items: vec![ContentSettingsItemView {
                key: "Board|https://addon.example/manifest.json|movie|top".to_owned(),
                group: "Board".to_owned(),
                position: 2,
                visible: false,
                custom_title: "Mine".to_owned(),
                default_title: "Top Movies".to_owned(),
                effective_title: "Mine".to_owned(),
                addon_name: "Addon A".to_owned(),
                catalog_type: "movie".to_owned(),
                catalog_id: "top".to_owned(),
                transport_url: "https://addon.example/manifest.json".to_owned(),
            }],
            board_total: 3,
            board_visible: 2,
            search_total: 1,
            search_visible: 1,
            streams_total: 0,
            streams_visible: 0,
        };

        let data = to_content_settings_sync(view.clone());
        assert!(data.can_customize && data.authenticated);
        assert_eq!(data.target_profile_id, "sub-1");
        assert_eq!(data.target_profile_name, "Kids");
        assert_eq!(data.items.len(), 1);
        let item = &data.items[0];
        assert_eq!(item.key, view.items[0].key);
        assert_eq!(item.group, "Board");
        assert_eq!(item.position, 2);
        assert!(!item.visible);
        assert_eq!(item.custom_title, "Mine");
        assert_eq!(item.effective_title, "Mine");
        assert_eq!(item.catalog_id, "top");
        assert_eq!(
            (data.board_total, data.board_visible),
            (3, 2),
            "hidden board catalogs stay distinguishable from an empty board"
        );
        assert_eq!((data.search_total, data.search_visible), (1, 1));
        assert_eq!((data.streams_total, data.streams_visible), (0, 0));
    }

    #[test]
    fn maps_board_and_discover_projections() {
        let card = sample_card();
        let board = to_board_sync(BoardSyncView {
            first_sync_complete: true,
            show_server_warning: false,
            spotlight_enabled: true,
            spotlight_loading: false,
            spotlight: vec![SpotlightItemView {
                id: "tt1".to_owned(),
                media_type: "movie".to_owned(),
                video_id: "tt1:1".to_owned(),
                title: "Spotlight Title".to_owned(),
                logo_url: "https://img.example/logo.png".to_owned(),
                background_url: "https://img.example/bg.jpg".to_owned(),
                poster_url: "https://img.example/poster.jpg".to_owned(),
                description: "Desc".to_owned(),
                release_info: "2025".to_owned(),
                runtime: "110 min".to_owned(),
                imdb_rating: "7.8".to_owned(),
                genres: vec!["Drama".to_owned(), "Thriller".to_owned()],
                in_library: true,
                watched: false,
                has_trailer: true,
            }],
            continue_watching: vec![card.clone()],
            sections: vec![BoardSectionView {
                title: "Popular".to_owned(),
                r_type: "movie".to_owned(),
                catalog_id: "top".to_owned(),
                addon_base: "https://cinemeta.example".to_owned(),
                catalog_index: 0,
                loading: false,
                error_message: String::new(),
                items: vec![card.clone()],
                is_continue_watching: false,
                poster_shape: "poster".to_owned(),
                has_next_page: true,
                loading_next_page: false,
            }],
        });
        assert!(board.spotlight_enabled);
        assert_eq!(board.spotlight.len(), 1);
        assert_eq!(board.spotlight[0].title, "Spotlight Title");
        assert_eq!(board.spotlight[0].genres, vec!["Drama", "Thriller"]);
        assert!(board.spotlight[0].in_library);
        assert!(board.spotlight[0].has_trailer);
        assert_eq!(board.continue_watching.len(), 1);
        assert_eq!(board.sections[0].items[0].title, "Odyssey");
        assert!(board.sections[0].has_next_page);
        assert!(!board.sections[0].loading_next_page);

        let discover = to_discover_sync(DiscoverSyncView {
            loading: false,
            loading_next_page: false,
            error_message: String::new(),
            has_next_page: true,
            supports_search: true,
            active_search: "odyssey".to_owned(),
            types: vec!["movie".to_owned()],
            active_type: "movie".to_owned(),
            catalogs: vec!["Popular".to_owned()],
            active_catalog: "Popular".to_owned(),
            active_catalog_index: 0,
            genres: vec!["Action".to_owned()],
            active_genre: "Action".to_owned(),
            extra_options: vec![DiscoverFilterOptionView {
                extra_name: "genre".to_owned(),
                extra_label: "Genre".to_owned(),
                value: "Action".to_owned(),
                label: "Action".to_owned(),
                selected: true,
            }],
            selected_addon_installed: true,
            selected_addon_name: "Cinemeta".to_owned(),
            poster_shape: "poster".to_owned(),
            items: vec![card],
        });
        assert!(discover.has_next_page);
        assert_eq!(discover.extra_options.len(), 1);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "End-to-end projection test across details, streams, and search"
    )]
    fn maps_details_streams_and_search_projections() {
        let details = to_details_sync(DetailsSyncView {
            media_id: "tt01".to_owned(),
            presentation: DetailsPresentation::Full,
            share_url: "https://strem.io/m/tt01".to_owned(),
            title: "Odyssey".to_owned(),
            description: "Epic".to_owned(),
            year: "2026".to_owned(),
            runtime: "173 min".to_owned(),
            rating: "8.4".to_owned(),
            poster_url: String::new(),
            logo_url: String::new(),
            background_url: String::new(),
            has_trailer: true,
            genres: vec!["Action".to_owned()],
            cast: vec!["Cast".to_owned()],
            directors: vec!["Director".to_owned()],
            is_in_library: true,
            is_watched: false,
            notifications_enabled: false,
            is_series: true,
            route_reset: true,
            seasons: vec![1],
            active_season: 1,
            episode_names: vec!["Ep 1".to_owned()],
            active_episode_idx: 0,
            active_episode_id: "tt01:1:1".to_owned(),
            episodes: Some(vec![EpisodeItemView {
                id: "tt01:1:1".to_owned(),
                title: "Ep 1".to_owned(),
                released: "2026-01-01".to_owned(),
                thumbnail_url: String::new(),
                season: 1,
                episode_num: 1,
                is_upcoming: false,
                is_watched: false,
                is_scheduled: false,
                progress: 0.0,
                can_play: true,
            }]),
            filter_revision: 1,
            route_revision: 2,
            user_rating: client_core::ui::DetailsUserRatingView {
                media_id: "tt01".to_owned(),
                supported: true,
                loading: false,
                status: "liked".to_owned(),
                error: String::new(),
            },
        });
        assert!(details.has_episodes);
        assert!(!details.is_preview);
        assert!(details.user_rating_supported);
        assert!(!details.user_rating_loading);
        assert_eq!(details.user_rating_status, "liked");
        assert_eq!(details.user_rating_error, "");

        let rating = to_details_user_rating(DetailsUserRatingView {
            media_id: "tt01".to_owned(),
            supported: true,
            loading: true,
            status: "loved".to_owned(),
            error: "nope".to_owned(),
        });
        assert_eq!(rating.media_id, "tt01");
        assert!(rating.supported);
        assert!(rating.loading);
        assert_eq!(rating.status, "loved");
        assert_eq!(rating.error, "nope");

        let stream = to_stream_link(StreamLinkView {
            id: "s1".to_owned(),
            name: "1080p".to_owned(),
            description: "HDR".to_owned(),
            provider: "Addon".to_owned(),
            thumbnail_url: String::new(),
            progress: 0.2,
            score: 10,
            score_reasons: vec!["1080p".to_owned()],
            score_summary: "+10".to_owned(),
            filtered: false,
            badges: vec![client_core::ui::StreamBadgeView {
                label: "HDR".to_owned(),
                image_url: "https://example.com/hdr.png".to_owned(),
                is_icon: true,
            }],
            can_download: true,
            can_download_season: false,
            download_id: String::new(),
            download_status: String::new(),
            download_progress: 0.0,
        });
        assert_eq!(stream.score, 10);
        assert_eq!(stream.badges[0].label, "HDR");
        assert_eq!(stream.badges[0].image_url, "https://example.com/hdr.png");
        assert!(stream.badges[0].is_icon);

        let suggestion = to_search_suggestion(SearchSuggestionView {
            id: "tt01".to_owned(),
            media_type: "movie".to_owned(),
            title: "Odyssey".to_owned(),
            release_info: "2026".to_owned(),
            poster_url: String::new(),
            query: "odyssey".to_owned(),
            generation: 1,
        });
        assert_eq!(suggestion.release_info, "2026");

        let history_entry = to_search_history_entry(RecentSearchView {
            query: "odyssey".to_owned(),
        });
        assert_eq!(history_entry.query, "odyssey");

        let search_results = to_search_results(SearchResultsSyncView {
            catalog_count: 1,
            loading: false,
            sections: vec![],
        });
        assert_eq!(search_results.catalog_count, 1);

        let opening = to_player_opening(PlayerOpeningView {
            title: "Odyssey".to_owned(),
            stream_name: "1080p".to_owned(),
            is_series: false,
            active_video_id: "tt01".to_owned(),
            clear_menus: true,
        });
        assert_eq!(opening.stream_name, "1080p");

        let load_media = to_player_load_media(PlayerLoadMediaView {
            generation: 7,
            url: "https://cdn.example/video.mkv".to_owned(),
            http_headers: vec![PlayerHttpHeaderView {
                name: "Authorization".to_owned(),
                value: "Bearer token".to_owned(),
            }],
            title: "Odyssey".to_owned(),
            stream_label: "1080p HDR".to_owned(),
            start_offset_secs: 42.5,
            is_series: true,
            active_video_id: "tt01:1:1".to_owned(),
            subtitles: vec![PlayerSubtitleView {
                id: "s1".to_owned(),
                lang: "eng".to_owned(),
                label: "English".to_owned(),
                url: "https://subs.example/en.srt".to_owned(),
                is_local: false,
            }],
            is_local: false,
        });
        assert_eq!(load_media.generation, 7);
        assert_eq!(load_media.http_headers.len(), 1);
        assert_eq!(load_media.http_headers[0].name, "Authorization");
        assert_eq!(load_media.http_headers[0].value, "Bearer token");
        assert_eq!(load_media.subtitles.len(), 1);
        assert_eq!(load_media.subtitles[0].id, "s1");
        assert_eq!(load_media.subtitles[0].lang, "eng");
        assert_eq!(load_media.subtitles[0].label, "English");
        assert_eq!(load_media.subtitles[0].url, "https://subs.example/en.srt");

        let style = to_player_subtitle_style(PlayerSubtitleStyleView {
            language: "eng".to_owned(),
            auto_select: true,
            font: "Plus Jakarta Sans".to_owned(),
            size_percent: 110,
            bold: true,
            offset_percent: 8,
            ass_styling: true,
            text_color_hex: "#FFFFFFFF".to_owned(),
            background_color_hex: "#00000000".to_owned(),
            outline_color_hex: "#000000FF".to_owned(),
            seek_step_seconds: 15.0,
            short_seek_step_seconds: 5.0,
            next_video_popup_seconds: 35,
            audio_language: "eng".to_owned(),
        });
        assert_eq!(style.size_percent, 110);
        assert!(style.ass_styling);

        let ep_summary_none = to_player_episode_summary(None);
        assert!(!ep_summary_none.has_episode_selector);
        assert!(!ep_summary_none.has_next_episode);
        assert_eq!(ep_summary_none.active_season, -1);
        assert_eq!(ep_summary_none.active_episode_idx, -1);
        assert_eq!(ep_summary_none.meta_id, "");

        let ep_summary_some =
            to_player_episode_summary(Some(Box::new(PlayerEpisodeSelectorView {
                meta_id: "tt1234".to_owned(),
                seasons: Vec::new(),
                active_season: 2,
                episodes: Vec::new(),
                active_episode_idx: 4,
                active_video_id: "tt1234:2:5".to_owned(),
                has_next_episode: true,
                next_episode_title: "S2E6 — Finale".to_owned(),
                series_name: "Test Show".to_owned(),
                series_runtime: String::new(),
                series_release_year: String::new(),
                series_description: String::new(),
                series_logo_url: String::new(),
                active_season_watched: false,
            })));
        assert!(ep_summary_some.has_episode_selector);
        assert_eq!(ep_summary_some.meta_id, "tt1234");
        assert_eq!(ep_summary_some.active_season, 2);
        assert_eq!(ep_summary_some.active_episode_idx, 4);
        assert_eq!(ep_summary_some.active_video_id, "tt1234:2:5");
        assert!(ep_summary_some.has_next_episode);
        assert_eq!(ep_summary_some.next_episode_title, "S2E6 — Finale");
        assert_eq!(ep_summary_some.series_name, "Test Show");

        assert_eq!(
            to_player_media_command(PlayerMediaCommand::Play),
            ("play", 0.0)
        );
        assert_eq!(
            to_player_media_command(PlayerMediaCommand::Pause),
            ("pause", 0.0)
        );
        assert_eq!(
            to_player_media_command(PlayerMediaCommand::TogglePause),
            ("toggle-pause", 0.0)
        );
        assert_eq!(
            to_player_media_command(PlayerMediaCommand::Stop),
            ("stop", 0.0)
        );
        assert_eq!(
            to_player_media_command(PlayerMediaCommand::Next),
            ("next", 0.0)
        );
        assert_eq!(
            to_player_media_command(PlayerMediaCommand::SeekRelativeSecs(-10.0)),
            ("seek-relative", -10.0)
        );
        assert_eq!(
            to_player_media_command(PlayerMediaCommand::SeekAbsoluteSecs(123.5)),
            ("seek-absolute", 123.5)
        );

        let library = to_library_sync(LibrarySyncView {
            has_next_page: true,
            authenticated: true,
            active_type: Some("Movies".to_owned()),
            active_sort: "A–Z".to_owned(),
            items: vec![sample_card()],
        });
        assert!(library.has_next_page);
        assert!(library.authenticated);
        assert!(library.has_active_type);
        assert_eq!(library.active_type, "Movies");
        assert_eq!(library.active_sort, "A–Z");
        assert_eq!(library.items.len(), 1);

        let calendar = to_calendar_sync(CalendarSyncView {
            selected_year: 2026,
            selected_month: "December".to_owned(),
            previous_month: "November".to_owned(),
            next_month: "January".to_owned(),
            rows: vec![CalendarRowView {
                cells: vec![
                    CalendarCellView {
                        blank: true,
                        day: 0,
                        today: false,
                        items: Vec::new(),
                    },
                    CalendarCellView {
                        blank: false,
                        day: 7,
                        today: true,
                        items: vec![CalendarMediaItemView {
                            meta_id: "tt0944947".to_owned(),
                            media_type: "series".to_owned(),
                            video_id: "tt0944947:1:1".to_owned(),
                            title: "Game of Thrones".to_owned(),
                            episode_title: "Winter Is Coming".to_owned(),
                            season: 1,
                            episode: 1,
                            poster_url: "https://example.com/got.jpg".to_owned(),
                        }],
                    },
                ],
            }],
        });
        assert_eq!(calendar.selected_year, 2026);
        assert_eq!(calendar.selected_month, "December");
        assert_eq!(calendar.previous_month, "November");
        assert_eq!(calendar.next_month, "January");
        assert_eq!(calendar.rows.len(), 1);
        assert_eq!(calendar.rows[0].cells.len(), 2);
        assert!(calendar.rows[0].cells[0].blank);
        assert_eq!(calendar.rows[0].cells[1].day, 7);
        assert!(calendar.rows[0].cells[1].today);
        assert_eq!(calendar.rows[0].cells[1].items.len(), 1);
        assert_eq!(calendar.rows[0].cells[1].items[0].meta_id, "tt0944947");

        let sample_addon = AddonItemView {
            id: "com.stremio.cinemeta".to_owned(),
            name: "Cinemeta".to_owned(),
            version: "v.3.0.14".to_owned(),
            description: "The official addon".to_owned(),
            logo_url: "https://example.com/logo.png".to_owned(),
            is_installed: true,
            transport_url: "https://v3-cinemeta.strem.io/manifest.json".to_owned(),
            configuration_url: "https://v3-cinemeta.strem.io/configure".to_owned(),
            types_label: "Movie & Series".to_owned(),
            configurable: true,
            configuration_required: false,
            supports_movie: true,
            supports_series: true,
            supports_anime: false,
            supports_tv: false,
            background_url: String::new(),
            adult: false,
            p2p: false,
            official: true,
            protected: true,
        };
        let addons_sync = to_addons_sync(true, vec![sample_addon.clone()]);
        assert!(addons_sync.has_next_page);
        assert_eq!(addons_sync.items.len(), 1);
        assert!(addons_sync.items[0].official);
        assert!(addons_sync.items[0].protected_addon);
        assert!(addons_sync.items[0].configurable);

        let details_sync = to_addon_details_sync(AddonDetailsSyncView {
            loading: false,
            error: String::new(),
            addon: Some(sample_addon),
            configurable: true,
            configuration_required: false,
        });
        assert!(!details_sync.loading);
        assert!(details_sync.has_addon);
        assert_eq!(details_sync.addon.name, "Cinemeta");
    }

    #[test]
    fn maps_board_catalogs_projection() {
        let board_catalogs = to_board_catalogs_sync(BoardCatalogsSyncView {
            loaded: true,
            loaded_all: true,
            max_catalogs: 3,
            show_catalog_rows: false,
            has_custom_catalogs: true,
            preview_background_url: "https://img.example/bg.jpg".to_owned(),
            preview_logo_url: "https://img.example/logo.png".to_owned(),
            preview_name: "Preview".to_owned(),
            preview_count: 6,
            catalogs: vec![BoardCatalogEntryView {
                id: "top".to_owned(),
                name: "Top".to_owned(),
                catalog_type: "movie".to_owned(),
                addon_name: "Cinemeta".to_owned(),
                addon_base: "https://cinemeta.example".to_owned(),
                title: "Top Movies".to_owned(),
                selected: true,
                selected_index: 0,
                is_default: true,
                loading: false,
                error_message: String::new(),
                preview_background_url: "https://img.example/bg.jpg".to_owned(),
                preview_logo_url: "https://img.example/logo.png".to_owned(),
                preview_name: "Preview".to_owned(),
                preview_count: 6,
            }],
        });
        assert!(board_catalogs.loaded && board_catalogs.loaded_all);
        assert!(!board_catalogs.show_catalog_rows);
        assert!(board_catalogs.has_custom_catalogs);
        assert_eq!(board_catalogs.max_catalogs, 3);
        assert_eq!(board_catalogs.preview_name, "Preview");
        assert_eq!(board_catalogs.preview_count, 6);
        assert_eq!(board_catalogs.catalogs.len(), 1);
        assert_eq!(board_catalogs.catalogs[0].title, "Top Movies");
        assert!(board_catalogs.catalogs[0].selected);
        assert!(board_catalogs.catalogs[0].is_default);
    }

    #[test]
    fn addon_background_url_survives_the_ffi_projection() {
        // The manifest background is populated upstream into the view;
        // dropping it here silently lost the addon-details backdrop.
        let view = AddonItemView {
            background_url: "https://example.com/bg.jpg".to_owned(),
            ..sample_addon_view()
        };
        assert_eq!(
            to_addon_item(view).background_url,
            "https://example.com/bg.jpg"
        );

        // A missing addon (loading/error state) projects an empty addon
        // whose error text still reaches Qt verbatim.
        let empty = to_addon_details_sync(AddonDetailsSyncView {
            loading: true,
            error: "manifest fetch failed".to_owned(),
            addon: None,
            configurable: false,
            configuration_required: true,
        });
        assert!(empty.loading);
        assert!(!empty.has_addon);
        assert_eq!(empty.error, "manifest fetch failed");
        assert_eq!(empty.addon.background_url, "");
        assert_eq!(empty.addon.name, "");
        assert!(empty.configuration_required);
    }

    fn sample_addon_view() -> AddonItemView {
        AddonItemView {
            id: "com.example.addon".to_owned(),
            name: "Example".to_owned(),
            version: "v.1.0.0".to_owned(),
            description: String::new(),
            logo_url: String::new(),
            is_installed: false,
            transport_url: "https://example.com/manifest.json".to_owned(),
            configuration_url: String::new(),
            types_label: String::new(),
            configurable: false,
            configuration_required: false,
            supports_movie: false,
            supports_series: false,
            supports_anime: false,
            supports_tv: false,
            background_url: String::new(),
            adult: false,
            p2p: false,
            official: false,
            protected: false,
        }
    }

    #[test]
    fn malformed_progress_values_are_sanitized_at_the_boundary() {
        // NaN propagates through f32::clamp and poisons QML bindings;
        // out-of-range fractions from stale upstream progress clamp.
        // Every producer is exercised, not just one projection.
        for (input, expected) in [
            (f32::NAN, 0.0),
            (f32::NEG_INFINITY, 0.0),
            (f32::INFINITY, 1.0),
            (-0.5, 0.0),
            (1.5, 1.0),
            (0.25, 0.25),
            (0.0, 0.0),
            (1.0, 1.0),
        ] {
            let mut card = sample_card();
            card.progress_value = input;
            assert_eq!(
                to_media_card(card).progress_value,
                expected,
                "media card progress {input}"
            );

            let stream = StreamLinkView {
                id: "s1".to_owned(),
                name: String::new(),
                description: String::new(),
                provider: String::new(),
                thumbnail_url: String::new(),
                progress: input,
                score: 0,
                score_reasons: Vec::new(),
                score_summary: String::new(),
                filtered: false,
                badges: Vec::new(),
                can_download: false,
                can_download_season: false,
                download_id: String::new(),
                download_status: String::new(),
                download_progress: 0.0,
            };
            assert_eq!(
                to_stream_link(stream).progress,
                expected,
                "stream progress {input}"
            );
        }

        // Episode progress rides the details projection.
        let details = to_details_sync(DetailsSyncView {
            episodes: Some(vec![EpisodeItemView {
                id: "tt1:1:1".to_owned(),
                title: "Ep".to_owned(),
                released: String::new(),
                thumbnail_url: String::new(),
                season: 1,
                episode_num: 1,
                is_upcoming: false,
                is_watched: false,
                is_scheduled: false,
                progress: f32::NAN,
                can_play: true,
            }]),
            ..sample_details_view()
        });
        assert_eq!(details.episodes[0].progress, 0.0);
    }

    fn sample_details_view() -> DetailsSyncView {
        DetailsSyncView {
            media_id: "tt01".to_owned(),
            presentation: DetailsPresentation::Full,
            share_url: String::new(),
            title: String::new(),
            description: String::new(),
            year: String::new(),
            runtime: String::new(),
            rating: String::new(),
            poster_url: String::new(),
            logo_url: String::new(),
            background_url: String::new(),
            has_trailer: false,
            genres: Vec::new(),
            cast: Vec::new(),
            directors: Vec::new(),
            is_in_library: false,
            is_watched: false,
            notifications_enabled: false,
            is_series: true,
            route_reset: false,
            seasons: Vec::new(),
            active_season: 0,
            episode_names: Vec::new(),
            active_episode_idx: -1,
            active_episode_id: String::new(),
            episodes: None,
            filter_revision: 0,
            route_revision: 0,
            user_rating: client_core::ui::DetailsUserRatingView::default(),
        }
    }

    #[test]
    fn details_episode_presence_distinguishes_unknown_from_empty() {
        // `episodes: None` (not loaded / not a series) must not read as
        // an empty episode list, and vice versa.
        let unknown = to_details_sync(sample_details_view());
        assert!(!unknown.has_episodes);
        assert_eq!(unknown.episodes.len(), 0);

        let empty = to_details_sync(DetailsSyncView {
            episodes: Some(Vec::new()),
            ..sample_details_view()
        });
        assert!(empty.has_episodes);
        assert_eq!(empty.episodes.len(), 0);
    }

    #[test]
    fn library_without_active_type_projects_the_absent_flag() {
        // A missing (None) type filter must reach Qt as
        // has_active_type=false with an empty label, distinct from a
        // filter that is set.
        let data = to_library_sync(LibrarySyncView {
            has_next_page: false,
            authenticated: false,
            active_type: None,
            active_sort: "A–Z".to_owned(),
            items: Vec::new(),
        });
        assert!(!data.has_active_type);
        assert_eq!(data.active_type, "");
        assert!(!data.authenticated);
    }

    #[test]
    fn navigation_without_routes_projects_board_defaults() {
        // A snapshot before any route lands (startup race) must map to
        // the Board tab with no details/player/search claim, never to a
        // phantom route.
        let mapped = to_navigation_state(NavigationSnapshot {
            routes: Vec::new(),
            revision: 0,
            discover_preview_id: None,
            can_go_forward: false,
        });
        assert_eq!(mapped.active_tab, 0);
        assert!(!mapped.show_details);
        assert!(!mapped.show_player);
        assert!(!mapped.show_addon_details);
        assert!(!mapped.can_go_back);
        assert!(!mapped.can_go_forward);
        assert_eq!(mapped.search_query, "");
        assert_eq!(mapped.details_media_id, "");
        assert_eq!(mapped.discover_preview_id, "");
    }

    #[test]
    fn navigation_finds_newest_search_and_details_routes() {
        // With stacked routes the newest wins; a stale older search
        // query must not resurface after navigating deeper.
        let mapped = to_navigation_state(NavigationSnapshot {
            routes: vec![
                Route::Tab(Tab::Board),
                Route::Search {
                    query: "stale".to_owned(),
                },
                Route::Details {
                    media_id: "tt111".to_owned(),
                },
                Route::Search {
                    query: "fresh".to_owned(),
                },
                Route::Details {
                    media_id: "tt222".to_owned(),
                },
            ],
            revision: 9,
            discover_preview_id: None,
            can_go_forward: true,
        });
        assert_eq!(mapped.search_query, "fresh");
        assert_eq!(mapped.details_media_id, "tt222");
        assert_eq!(mapped.revision, 9);
    }

    #[test]
    fn guest_auth_presence_is_distinct_from_signed_out_and_authenticated() {
        let guest = to_auth_state(
            AuthPresence::Guest,
            String::new(),
            String::new(),
            String::new(),
        );
        assert!(!guest.authenticated);
        assert!(guest.guest);

        let authenticated = to_auth_state(
            AuthPresence::Authenticated,
            "user@example.com".to_owned(),
            "U".to_owned(),
            String::new(),
        );
        assert!(authenticated.authenticated);
        assert!(!authenticated.guest);
    }

    #[test]
    fn download_conversions_clamp_nan_and_preserve_metadata() {
        let patch = super::to_download_progress_patch(client_core::ui::DownloadProgressPatch {
            id: "dl-1".to_owned(),
            status: "running".to_owned(),
            queue_reason: "waitingForPlayback".to_owned(),
            progress: f32::NAN,
            downloaded_bytes: 50,
            total_bytes: 100,
            speed_bytes_per_sec: 12,
        });
        assert_eq!(patch.progress, 0.0);
        assert_eq!(patch.queue_reason, "waitingForPlayback");

        let sync = super::to_downloads_sync(client_core::ui::DownloadsSyncView {
            loaded: true,
            can_add: false,
            titles: vec![client_core::ui::DownloadTitleView {
                key: "tt1:p1".to_owned(),
                meta_id: "tt1".to_owned(),
                media_type: "movie".to_owned(),
                title: "Offline Movie".to_owned(),
                aggregate_status: "finished".to_owned(),
                aggregate_progress: 140.0,
                items: vec![client_core::ui::DownloadItemView {
                    id: "dl-1".to_owned(),
                    progress: -5.0,
                    playback_progress: 2.0,
                    can_play: true,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(sync.loaded);
        assert!(!sync.can_add);
        assert_eq!(sync.titles[0].aggregate_progress, 100.0);
        assert_eq!(sync.titles[0].items[0].progress, 0.0);
        assert_eq!(sync.titles[0].items[0].playback_progress, 1.0);

        let est = super::to_download_estimate(client_core::ui::DownloadEstimateView {
            selection_id: "sel-1".to_owned(),
            total_bytes: 1000,
            cached_bytes: 400,
            remaining_network_bytes: 600,
            required_destination_bytes: 1000,
            available_bytes: 5000,
            available_known: true,
            has_enough_space: true,
            error: String::new(),
        });
        assert_eq!(est.remaining_network_bytes, 600);

        let toast = super::to_download_toast(client_core::ui::DownloadToastView {
            message: "Added".to_owned(),
            is_error: false,
            undo_ids: vec!["dl-1".to_owned()],
            undo_timeout_ms: 10_000,
        });
        assert_eq!(toast.undo_ids, vec!["dl-1"]);

        let hit = super::to_search_download(client_core::ui::LocalSearchDownloadView {
            download_id: "dl-1".to_owned(),
            meta_id: "tt1".to_owned(),
            media_type: "movie".to_owned(),
            video_id: "tt1".to_owned(),
            title: "Offline Movie".to_owned(),
            subtitle: String::new(),
            poster_url: "local-download://dl-1/poster".to_owned(),
            status: "finished".to_owned(),
        });
        assert_eq!(hit.poster_url, "local-download://dl-1/poster");
    }
}
