//! CXX FFI bridge between `client-core` and the Qt 6.12 QML frontend.

/// Desktop app allocator: mimalloc (same choice as the standalone
/// server binary). Isolated A/B on JSON-parse + model-clone +
/// `HashMap` churn measured ~1.5x faster than glibc malloc overall
/// (2.7x on small-string clone churn) at ~5MB extra peak RSS on a
/// small workload. Only Rust allocations route here; C++/Qt keep
/// glibc malloc. Feature-gated and off by default in Cargo dev
/// builds; enable with `--features mimalloc` (or `STREMIO_MIMALLOC=ON`
/// in `CMake`, the default for `Release`).
#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod convert;

#[expect(
    clippy::multiple_unsafe_ops_per_block,
    reason = "cxx::bridge macro generates FFI shims containing multiple unsafe calls"
)]
#[expect(
    unreachable_pub,
    reason = "cxx::bridge generates pub FFI shims inside crate-private ffi module"
)]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "CXX FFI callbacks mirror C++ bool parameters"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "CXX FFI callbacks mirror the multi-field C++ and upstream API signatures"
)]
#[cfg_attr(
    test,
    expect(
        dead_code,
        reason = "C++ FFI callbacks are linked only in CMake/Corrosion builds"
    )
)]
mod bridge_impl {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
        time::Duration,
    };

    use client_core::{
        app_session::{AppSession, SessionStartOptions, StreamActionController, WindowController},
        community_addons::CommunityAddonsController,
        media_session::MediaSession,
        models::{
            addons::AddonsController,
            auth::AuthController,
            board::BoardController,
            calendar::CalendarController,
            content_settings::ContentSettingsController,
            details::DetailsController,
            discover::DiscoverController,
            downloads::DownloadsController,
            library::LibraryController,
            profiles_manager::ProfilesManagerController,
            search::SearchController,
            settings::{SettingsBootstrapView, SettingsController},
        },
        navigation::NavigationController,
        paths,
        single_instance::{self, InstanceStartup, PrimaryInstance},
        ui::{UiEvent, UiHandle, UiSink},
        ui_state::AppUiState,
    };
    use tokio::{
        runtime::Runtime,
        task::{AbortHandle, JoinHandle},
    };

    use crate::convert::{dispatch_initial_state, dispatch_ui_event, rgba_from_argb};

    #[cxx::bridge(namespace = "stremio::bridge")]
    pub(crate) mod ffi {
        /// Basic runtime metadata returned from Rust to verify the CXX bridge.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct BridgeInfo {
            /// `qt-bridge` crate version string.
            version: String,
            /// Compile target `<os>-<arch>` triple summary.
            target: String,
            /// Bridge connectivity confirmation string.
            greeting: String,
        }

        /// Upstream cloud profile item sent to the Qt profile switcher/manager.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct CloudProfileItem {
            id: String,
            name: String,
            has_pin: bool,
            can_manage_addons: bool,
            locked: bool,
            avatar: i32,
            gravatar: String,
            is_master: bool,
            selected: bool,
            addons: Vec<AddonItemData>,
        }

        /// Cloud profile directory plus account capability flags payload.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct CloudProfilesData {
            profiles: Vec<CloudProfileItem>,
            is_master_account: bool,
            can_manage_profiles: bool,
            max_profiles: u32,
            active_profile_id: String,
            addons_locked: bool,
            can_manage_addons: bool,
            profile_lock_timeout_ms: u32,
            can_edit_profile_lock_timeout: bool,
            idle_lock_eligible: bool,
            profile_lock_last_activity_ms: i64,
        }

        /// Authentication status and avatar metadata for Qt UI.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct AuthStateData {
            authenticated: bool,
            guest: bool,
            email: String,
            avatar_letter: String,
            avatar_url: String,
        }

        /// Snapshot of the current navigation route stack and back/forward capability.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct NavigationStateData {
            active_tab: i32,
            show_details: bool,
            show_player: bool,
            show_addon_details: bool,
            can_go_back: bool,
            can_go_forward: bool,
            search_query: String,
            discover_preview_id: String,
            details_media_id: String,
            revision: u64,
        }

        /// Shared media card projection used across Board, Discover, and Search.
        #[derive(Debug, Clone, PartialEq)]
        struct MediaCardData {
            id: String,
            media_type: String,
            video_id: String,
            title: String,
            poster_url: String,
            description: String,
            show_checkmark: bool,
            show_progress: bool,
            progress_value: f32,
            new_videos: i32,
            can_play: bool,
            is_offline_available: bool,
        }

        /// Catalog shelf / grid section used across Board and Search results.
        #[derive(Debug, Clone, PartialEq)]
        struct BoardSectionData {
            title: String,
            r_type: String,
            catalog_id: String,
            addon_base: String,
            catalog_index: i32,
            loading: bool,
            error_message: String,
            items: Vec<MediaCardData>,
            is_continue_watching: bool,
            poster_shape: String,
            has_next_page: bool,
            loading_next_page: bool,
        }

        /// Board Spotlight hero item projected for Qt.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SpotlightItemData {
            id: String,
            media_type: String,
            video_id: String,
            title: String,
            logo_url: String,
            background_url: String,
            poster_url: String,
            description: String,
            release_info: String,
            runtime: String,
            imdb_rating: String,
            genres: Vec<String>,
            in_library: bool,
            watched: bool,
            has_trailer: bool,
        }

        /// Full Board state snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct BoardSyncData {
            first_sync_complete: bool,
            show_server_warning: bool,
            spotlight_enabled: bool,
            spotlight_loading: bool,
            spotlight: Vec<SpotlightItemData>,
            continue_watching: Vec<MediaCardData>,
            sections: Vec<BoardSectionData>,
        }

        /// Board Spotlight catalog picker entry projected for Qt.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct BoardCatalogEntryData {
            id: String,
            name: String,
            catalog_type: String,
            addon_name: String,
            addon_base: String,
            title: String,
            selected: bool,
            selected_index: i32,
            is_default: bool,
            loading: bool,
            error_message: String,
            preview_background_url: String,
            preview_logo_url: String,
            preview_name: String,
            preview_count: i32,
        }

        /// Full Board Spotlight catalog picker & preview snapshot.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct BoardCatalogsSyncData {
            loaded: bool,
            loaded_all: bool,
            max_catalogs: i32,
            show_catalog_rows: bool,
            has_custom_catalogs: bool,
            preview_background_url: String,
            preview_logo_url: String,
            preview_name: String,
            preview_count: i32,
            catalogs: Vec<BoardCatalogEntryData>,
        }

        /// Extra catalog filter pill option on Discover.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DiscoverExtraOption {
            extra_name: String,
            extra_label: String,
            value: String,
            label: String,
            selected: bool,
        }

        /// Full Discover catalog + filters snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct DiscoverSyncData {
            loading: bool,
            loading_next_page: bool,
            error_message: String,
            has_next_page: bool,
            supports_search: bool,
            active_search: String,
            types: Vec<String>,
            active_type: String,
            catalogs: Vec<String>,
            active_catalog: String,
            active_catalog_index: i32,
            genres: Vec<String>,
            active_genre: String,
            extra_options: Vec<DiscoverExtraOption>,
            selected_addon_installed: bool,
            selected_addon_name: String,
            poster_shape: String,
            items: Vec<MediaCardData>,
        }

        /// Full Library catalog + filters snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct LibrarySyncData {
            has_next_page: bool,
            authenticated: bool,
            has_active_type: bool,
            active_type: String,
            active_sort: String,
            items: Vec<MediaCardData>,
        }

        /// Single airing item on a calendar day.
        #[derive(Debug, Clone, PartialEq)]
        struct CalendarMediaItemData {
            meta_id: String,
            media_type: String,
            video_id: String,
            title: String,
            episode_title: String,
            season: i32,
            episode: i32,
            poster_url: String,
        }

        /// Single day cell in the calendar month grid.
        #[derive(Debug, Clone, PartialEq)]
        struct CalendarCellData {
            blank: bool,
            day: i32,
            today: bool,
            items: Vec<CalendarMediaItemData>,
        }

        /// Single week row (7 cells) in the calendar month grid.
        #[derive(Debug, Clone, PartialEq)]
        struct CalendarRowData {
            cells: Vec<CalendarCellData>,
        }

        /// Full Calendar month projection snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct CalendarSyncData {
            selected_year: i32,
            selected_month: String,
            previous_month: String,
            next_month: String,
            rows: Vec<CalendarRowData>,
        }

        /// Single episode entry projected for series Details view.
        #[derive(Debug, Clone, PartialEq)]
        struct EpisodeItemData {
            id: String,
            title: String,
            released: String,
            thumbnail_url: String,
            season: i32,
            episode_num: i32,
            is_upcoming: bool,
            is_watched: bool,
            is_scheduled: bool,
            progress: f32,
            can_play: bool,
        }

        /// Full Details / `MetaPreview` snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct DetailsSyncData {
            media_id: String,
            is_preview: bool,
            share_url: String,
            title: String,
            description: String,
            year: String,
            runtime: String,
            rating: String,
            poster_url: String,
            logo_url: String,
            background_url: String,
            has_trailer: bool,
            genres: Vec<String>,
            cast: Vec<String>,
            directors: Vec<String>,
            is_in_library: bool,
            is_watched: bool,
            notifications_enabled: bool,
            is_series: bool,
            route_reset: bool,
            seasons: Vec<i32>,
            active_season: i32,
            active_episode_idx: i32,
            active_episode_id: String,
            has_episodes: bool,
            episodes: Vec<EpisodeItemData>,
            filter_revision: u64,
            route_revision: u64,
            user_rating_supported: bool,
            user_rating_loading: bool,
            user_rating_status: String,
            user_rating_error: String,
        }

        /// Native Stremio user rating patch for the active details title.
        #[derive(Debug, Clone, PartialEq)]
        struct DetailsUserRatingData {
            media_id: String,
            supported: bool,
            loading: bool,
            status: String,
            error: String,
        }

        /// Stream entry shown in the Details stream selector panel.
        #[derive(Debug, Clone, PartialEq)]
        struct StreamBadgeData {
            label: String,
            image_url: String,
            is_icon: bool,
        }

        #[derive(Debug, Clone, PartialEq)]
        struct StreamLinkData {
            id: String,
            name: String,
            description: String,
            provider: String,
            thumbnail_url: String,
            progress: f32,
            score: i32,
            score_reasons: Vec<String>,
            score_summary: String,
            filtered: bool,
            badges: Vec<StreamBadgeData>,
            can_download: bool,
            can_download_season: bool,
            download_id: String,
            download_status: String,
            download_progress: f32,
        }

        /// Synced profile + streaming-server settings for the settings page.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SettingsSyncData {
            interface_language: String,
            subtitles_language: String,
            seek_duration: i32,
            seek_short_duration: i32,
            next_video_popup_duration: i32,
            subtitles_size: i32,
            subtitles_offset: i32,
            subtitles_bold: bool,
            subtitles_text_color: u32,
            subtitles_background_color: u32,
            subtitles_outline_color: u32,
            audio_language: String,
            hardware_acceleration: bool,
            binge_watching: bool,
            discord_rpc_enabled: bool,
            hide_spoilers: bool,
            gamepad_support: bool,
            play_in_background: bool,
            pause_on_minimize: bool,
            quit_on_close: bool,
            esc_exit_fullscreen: bool,
            board_spotlight_enabled: bool,
            board_spotlight_show_catalog_rows: bool,
            interface_scale: u8,
            user_id: String,
            trakt_authenticated: bool,
            streaming_server_url: String,
            streaming_server_urls: Vec<String>,
            streaming_server_status: String,
            streaming_https_endpoint: String,
            streaming_https_endpoint_options: Vec<String>,
            streaming_transcode_profile: String,
            streaming_transcode_profile_options: Vec<String>,
            streaming_remote_url: String,
        }

        /// Streaming-server runtime configuration snapshot.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct StreamingServerConfigData {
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
        }

        /// TIDB (`TheIntroDB`) integration settings snapshot.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct TidbSettingsData {
            has_api_key: bool,
            show_intro: bool,
            show_recap: bool,
            show_credits: bool,
            show_preview: bool,
        }

        /// Local video engine rendering, hardware decoding, audio, HDR, subtitle, cache, and advanced preferences.
        #[derive(Debug, Clone, PartialEq)]
        struct VideoEngineSettingsData {
            video_renderer: String,
            hwdec_override: String,
            display_resample_sync: bool,
            interpolation_mode: String,
            motion_strength: f32,
            dv_p7_el_fallback: bool,
            tone_mapping: String,
            target_peak: String,
            deband_preset: String,
            deinterlace_mode: String,
            scaling_profile: String,
            audio_device: String,
            audio_passthrough_enabled: bool,
            audio_passthrough_codecs: Vec<String>,
            audio_channels: String,
            audio_normalize_downmix: bool,
            audio_loudness_preset: String,
            volume_max: u16,
            audio_pitch_correction: bool,
            sub_ass_override: String,
            secondary_sub_scale: f32,
            secondary_sub_pos: u8,
            sub_hdr_peak: String,
            sub_fix_timing: bool,
            cache_preset: String,
            seek_precision: String,
            screenshot_format: String,
            custom_shader_paths: Vec<String>,
            advanced_mpv_options: Vec<String>,
        }

        /// Startup settings snapshot sent before the first sync lands.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SettingsBootstrapData {
            interface_language_options: Vec<String>,
            tidb_show_intro: bool,
            tidb_show_recap: bool,
            tidb_show_credits: bool,
            tidb_show_preview: bool,
            custom_titlebar: bool,
            app_version: String,
            build_version: String,
        }

        /// Player opening banner metadata.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PlayerOpeningData {
            title: String,
            stream_name: String,
            is_series: bool,
            active_video_id: String,
        }

        /// One HTTP request header forwarded directly to `libmpv`.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PlayerHttpHeaderData {
            name: String,
            value: String,
        }

        /// External subtitle track projected from stream or addons.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PlayerSubtitleData {
            id: String,
            lang: String,
            label: String,
            url: String,
            is_local: bool,
        }

        /// Resolved playback target emitted by `client-core`.
        #[derive(Debug, Clone, PartialEq)]
        struct PlayerLoadMediaData {
            generation: u64,
            url: String,
            http_headers: Vec<PlayerHttpHeaderData>,
            title: String,
            stream_label: String,
            start_offset_secs: f64,
            is_series: bool,
            active_video_id: String,
            subtitles: Vec<PlayerSubtitleData>,
            is_local: bool,
        }

        /// Subtitle styling, language, and seek preferences projected from settings.
        #[derive(Debug, Clone, PartialEq)]
        struct PlayerSubtitleStyleData {
            language: String,
            auto_select: bool,
            font: String,
            size_percent: u8,
            bold: bool,
            offset_percent: u8,
            ass_styling: bool,
            text_color_hex: String,
            background_color_hex: String,
            outline_color_hex: String,
            seek_step_seconds: f32,
            short_seek_step_seconds: f32,
            next_video_popup_seconds: u32,
            audio_language: String,
        }

        /// Next-episode and series context for the active player item.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct PlayerEpisodeSummaryData {
            has_episode_selector: bool,
            meta_id: String,
            active_season: i32,
            active_episode_idx: i32,
            active_video_id: String,
            has_next_episode: bool,
            next_episode_title: String,
            series_name: String,
        }

        /// Resolved skip-segment span (intro, recap, credits, or preview) for timeline display.
        #[derive(Debug, Clone, PartialEq)]
        struct PlayerSkipSegmentData {
            kind: String,
            label: String,
            start_secs: f64,
            end_secs: f64,
        }

        /// Instant autocomplete suggestion in the top Search bar.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SearchSuggestionData {
            id: String,
            media_type: String,
            title: String,
            release_info: String,
            poster_url: String,
            query: String,
            generation: u64,
        }

        /// One recent search query shown in the top Search bar.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SearchHistoryEntryData {
            query: String,
        }

        /// Search results page snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct SearchResultsSyncData {
            catalog_count: i32,
            loading: bool,
            sections: Vec<BoardSectionData>,
        }

        /// Single installed, official, or community addon item projected for Qt.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct AddonItemData {
            id: String,
            name: String,
            version: String,
            description: String,
            logo_url: String,
            is_installed: bool,
            transport_url: String,
            configuration_url: String,
            types_label: String,
            configurable: bool,
            configuration_required: bool,
            supports_movie: bool,
            supports_series: bool,
            supports_anime: bool,
            supports_tv: bool,
            background_url: String,
            adult: bool,
            p2p: bool,
            official: bool,
            protected_addon: bool,
        }

        /// Installed + official remote addons snapshot.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct AddonsSyncData {
            has_next_page: bool,
            items: Vec<AddonItemData>,
        }

        /// Single offline download item (movie or episode) projected for Qt.
        #[derive(Debug, Clone, PartialEq)]
        struct DownloadItemData {
            id: String,
            meta_id: String,
            video_id: String,
            media_type: String,
            title: String,
            episode_title: String,
            season: i32,
            episode: i32,
            file_name: String,
            thumbnail_url: String,
            status: String,
            queue_reason: String,
            progress: f32,
            total_bytes: u64,
            downloaded_bytes: u64,
            speed_bytes_per_sec: u64,
            error: String,
            created_at_ms: i64,
            watched: bool,
            playback_progress: f32,
            playback_time_left_ms: u64,
            subtitle_languages: Vec<String>,
            audio_languages: Vec<String>,
            tracks_probed: bool,
            missing_preferred_audio: bool,
            missing_preferred_subtitle: bool,
            failed_asset_count: u32,
            file_available: bool,
            drive_available: bool,
            can_play: bool,
            is_own_profile: bool,
        }

        /// Grouped offline downloads title (movie, series, or individual files).
        #[derive(Debug, Clone, PartialEq)]
        struct DownloadTitleData {
            key: String,
            meta_id: String,
            media_type: String,
            title: String,
            poster_url: String,
            background_url: String,
            owner_profile_id: String,
            is_own_profile: bool,
            is_individual_files: bool,
            total_bytes: u64,
            downloaded_bytes: u64,
            aggregate_status: String,
            aggregate_progress: f32,
            finished_count: u32,
            items: Vec<DownloadItemData>,
        }

        /// Incremental row update pushed directly from the embedded download manager.
        #[derive(Debug, Clone, PartialEq)]
        struct DownloadProgressPatchData {
            id: String,
            status: String,
            queue_reason: String,
            progress: f32,
            downloaded_bytes: u64,
            total_bytes: u64,
            speed_bytes_per_sec: u64,
        }

        /// Persistent downloads volume disk usage summary.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DownloadsDiskUsageData {
            media_bytes: u64,
            asset_bytes: u64,
            reserved_bytes: u64,
            available_bytes: u64,
            available_known: bool,
            drive_available: bool,
            download_count: u32,
        }

        /// Pre-download torrent cache reuse and disk space estimate.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DownloadEstimateData {
            selection_id: String,
            total_bytes: u64,
            cached_bytes: u64,
            remaining_network_bytes: u64,
            required_destination_bytes: u64,
            available_bytes: u64,
            available_known: bool,
            has_enough_space: bool,
            error: String,
        }

        /// Full Downloads destination projection snapshot.
        #[derive(Debug, Clone, PartialEq)]
        struct DownloadsSyncData {
            loaded: bool,
            failed: bool,
            authenticated: bool,
            can_add: bool,
            server_mismatch: bool,
            is_online: bool,
            active_count: u32,
            total_speed_bytes_per_sec: u64,
            disk_usage: DownloadsDiskUsageData,
            titles: Vec<DownloadTitleData>,
        }

        /// Download notification toast with optional Undo IDs.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct DownloadToastData {
            message: String,
            is_error: bool,
            undo_ids: Vec<String>,
            undo_timeout_ms: u32,
        }

        /// On-device offline search hit backed by visible personal downloads.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct SearchDownloadData {
            download_id: String,
            meta_id: String,
            media_type: String,
            video_id: String,
            title: String,
            subtitle: String,
            poster_url: String,
            status: String,
        }

        /// One customizable catalog or stream-addon entry for Qt.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct BridgeContentSettingsItem {
            key: String,
            group: String,
            position: i32,
            visible: bool,
            custom_title: String,
            default_title: String,
            effective_title: String,
            addon_name: String,
            catalog_type: String,
            catalog_id: String,
            transport_url: String,
        }

        /// Active-profile content settings snapshot for Qt.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct BridgeContentSettingsSync {
            can_customize: bool,
            authenticated: bool,
            target_profile_id: String,
            target_profile_name: String,
            items: Vec<BridgeContentSettingsItem>,
            board_total: i32,
            board_visible: i32,
            search_total: i32,
            search_visible: i32,
            streams_total: i32,
            streams_visible: i32,
        }

        /// Addon details / manifest preview modal snapshot.
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct AddonDetailsSyncData {
            loading: bool,
            error: String,
            has_addon: bool,
            addon: AddonItemData,
            configurable: bool,
            configuration_required: bool,
        }

        /// Async image delivery payload for `StremioImageProvider`.
        ///
        /// When `encoded` is true, `data` holds the raw compressed image
        /// bytes (JPEG/PNG/WebP/...) and `width`/`height` are 0; Qt decodes
        /// and scales it natively. When `encoded` is false, `data` holds
        /// decoded RGBA8888 pixels at `width` x `height` (the fallback for
        /// formats Qt cannot decode, e.g. WebP without the `qwebp` plugin).
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct ImageResultData {
            request_id: u64,
            ok: bool,
            encoded: bool,
            width: u32,
            height: u32,
            data: Vec<u8>,
            error: String,
        }

        unsafe extern "C++" {
            include!("BridgeCallbacks.h");

            fn on_ui_loading(receiver: usize, loading: bool);
            fn on_session_started(receiver: usize, ok: bool, error: &str);
            fn on_ui_quit(receiver: usize);
            fn on_show_window(receiver: usize);
            fn on_error_message(receiver: usize, message: &str, is_core_error: bool);
            fn on_server_status(receiver: usize, url: &str, status: &str);
            fn on_profile_switched_cleanup(receiver: usize);
            fn on_select_tab(receiver: usize, tab: i32);

            fn on_cloud_profiles_updated(receiver: usize, data: &CloudProfilesData);
            fn on_addon_permissions_changed(
                receiver: usize,
                addons_locked: bool,
                can_manage_addons: bool,
            );
            fn on_profile_picker_state(receiver: usize, open: bool, locked: bool, error: &str);
            fn on_profile_manager_message(receiver: usize, message: &str);
            fn on_profile_manager_completed(receiver: usize);
            fn on_account_imported(
                receiver: usize,
                library_items_imported: u64,
                addons_imported: u64,
                library_items_skipped: u64,
                addons_skipped: u64,
            );

            fn on_auth_updated(receiver: usize, state: &AuthStateData);
            fn on_auth_loading(receiver: usize, loading: bool);
            fn on_auth_error(receiver: usize, error: &str);
            fn on_guest_login(receiver: usize);
            fn on_logged_out(receiver: usize);
            fn on_data_export_synced(receiver: usize, loading: bool, state: i32, detail: &str);

            fn on_navigation_changed(receiver: usize, state: &NavigationStateData);

            fn on_board_synced(receiver: usize, data: &BoardSyncData);

            fn on_discover_synced(receiver: usize, data: &DiscoverSyncData);
            fn on_discover_has_next_page(receiver: usize, has_next_page: bool);
            fn on_discover_reset_scroll(receiver: usize);

            fn on_library_synced(receiver: usize, data: &LibrarySyncData);
            fn on_library_meta(receiver: usize, has_next_page: bool, authenticated: bool);
            fn on_library_continue_watching_mode(receiver: usize, enabled: bool);
            fn on_library_reset_scroll(receiver: usize);
            fn on_select_library_continue_watching(receiver: usize);

            fn on_calendar_loading(receiver: usize, loading: bool);
            fn on_calendar_synced(receiver: usize, data: &CalendarSyncData);

            fn on_details_loading(receiver: usize, loading: bool);
            fn on_details_synced(receiver: usize, data: &DetailsSyncData);
            fn on_details_user_rating(receiver: usize, data: &DetailsUserRatingData);
            fn on_details_library_flags(
                receiver: usize,
                is_in_library: bool,
                is_watched: bool,
                notifications_enabled: bool,
            );
            fn on_details_active_season(receiver: usize, season: i32);
            fn on_details_trailer_id(receiver: usize, selection_id: &str);
            fn on_streams_synced(receiver: usize, streams: &[StreamLinkData], providers: &[String]);
            fn on_details_stream_loading_count(receiver: usize, count: i32);
            fn on_ranking_settings(receiver: usize, mode: &str, show_filtered: bool);
            fn on_player_opening(receiver: usize, data: &PlayerOpeningData);
            fn on_player_load_media(receiver: usize, data: &PlayerLoadMediaData);
            fn on_player_subtitles_updated(receiver: usize, subtitles: &[PlayerSubtitleData]);
            fn on_player_subtitle_style_synced(receiver: usize, data: &PlayerSubtitleStyleData);
            fn on_player_episode_summary_updated(receiver: usize, data: &PlayerEpisodeSummaryData);
            fn on_player_skip_segment(receiver: usize, visible: bool, label: &str);
            fn on_player_skip_segments_updated(receiver: usize, segments: &[PlayerSkipSegmentData]);
            fn on_player_sleep_timer_label(receiver: usize, label: &str);
            fn on_player_media_command(receiver: usize, command: &str, value: f64);
            fn on_player_error(receiver: usize, message: &str);
            fn on_player_close_requested(receiver: usize, clear_details_stream_view: bool);
            fn on_player_episode_fallback_to_details(
                receiver: usize,
                episode_idx: i32,
                clear_episode_selector: bool,
            );
            fn on_streaming_stats_updated(
                receiver: usize,
                available: bool,
                download_speed: &str,
                upload_speed: &str,
                peer_count: i32,
                stream_progress: f32,
            );

            fn on_search_local_synced(receiver: usize, suggestions: &[SearchSuggestionData]);
            fn on_search_submitted(receiver: usize, query: &str);
            fn on_search_results_synced(receiver: usize, data: &SearchResultsSyncData);
            fn on_search_history_synced(receiver: usize, entries: &[SearchHistoryEntryData]);

            fn on_content_settings_synced(receiver: usize, data: &BridgeContentSettingsSync);
            fn on_content_settings_sync_error(receiver: usize, message: &str);
            fn on_settings_synced(receiver: usize, data: &SettingsSyncData);
            fn on_board_catalogs_synced(receiver: usize, data: &BoardCatalogsSyncData);
            fn on_settings_bootstrapped(receiver: usize, data: &SettingsBootstrapData);
            fn on_streaming_server_config_updated(
                receiver: usize,
                data: &StreamingServerConfigData,
            );
            fn on_tidb_settings_updated(receiver: usize, data: &TidbSettingsData);
            fn on_video_engine_settings_updated(receiver: usize, data: &VideoEngineSettingsData);
            fn on_torrent_cache_size(receiver: usize, cache_size: &str);
            fn on_streaming_logs_text(receiver: usize, logs_text: &str);

            fn on_addons_synced(receiver: usize, data: &AddonsSyncData);
            fn on_addon_details_synced(receiver: usize, data: &AddonDetailsSyncData);
            fn on_open_addon_details(receiver: usize, transport_url: &str);
            fn on_community_addons_loading(receiver: usize);
            fn on_community_addons_loaded(
                receiver: usize,
                items: &[AddonItemData],
                has_next_page: bool,
                append: bool,
                revision: u64,
            );
            fn on_community_addons_unavailable(receiver: usize, message: &str, revision: u64);
            fn on_community_adult_unlocked(receiver: usize);

            fn on_downloads_synced(receiver: usize, data: &DownloadsSyncData);
            fn on_download_progress_updated(receiver: usize, data: &DownloadProgressPatchData);
            fn on_download_estimate_updated(receiver: usize, data: &DownloadEstimateData);
            fn on_download_toast(receiver: usize, data: &DownloadToastData);
            fn on_search_downloads_synced(receiver: usize, items: &[SearchDownloadData]);
            fn on_player_download_state_updated(
                receiver: usize,
                download_id: &str,
                status: &str,
                progress: f32,
                can_download: bool,
                is_local_playback: bool,
            );
            fn on_downloads_active_count_changed(receiver: usize, count: u32);

            fn on_image_fetched(receiver: usize, result: &ImageResultData);
        }

        extern "Rust" {
            type SessionHandle;

            /// Runs the out-of-process crash reporter when this process was launched in helper mode.
            fn run_crash_reporter_from_args() -> Result<bool>;

            /// Returns build and FFI version details for sanity checks.
            fn bridge_info() -> BridgeInfo;

            /// Echoes a trimmed greeting to verify Rust-to-Qt string round-tripping.
            fn ping(message: &str) -> String;

            /// Checks whether a queued Community addon response is still current.
            fn community_addons_revision_is_current(revision: u64) -> bool;

            /// Boots `AppSession` on a dedicated Tokio runtime owned by the returned handle.
            fn start_session(receiver: usize) -> Result<Box<SessionHandle>>;

            /// Initializes paths + logging before QML load so early Qt/QML
            /// failures reach `stremio.log`. Idempotent with `start_session`.
            /// Must only run after `acquire_instance_early` has decided
            /// this process is the primary instance.
            fn init_logging_early() -> Result<()>;

            /// Arbitrates the single-instance endpoint before logging
            /// rotates/opens the shared log. Returns `true` when this
            /// process forwarded its command to the already-running
            /// primary and should exit without touching the shared log.
            /// A primary result is stored and reused by `start_session`.
            fn acquire_instance_early() -> Result<bool>;

            /// Forwards one Qt message-handler record into `tracing` so Qt,
            /// QML, and Rust logs share one file and one filter policy.
            /// `level` is the `QtMsgType` discriminant; `category` is the
            /// `QLoggingCategory` name (or "default").
            fn log_from_qt(level: i32, category: &str, message: &str);

            /// Replaces the runtime log filter (Settings log-level control).
            fn set_log_level(spec: &str) -> Result<()>;

            /// The log filter spec currently in effect ("info" if unknown).
            fn log_level() -> String;

            /// Switches the active upstream cloud profile (empty id = master).
            fn select_profile(&self, profile_id: &str, pin: &str) -> Result<()>;
            fn open_profiles_manager(&self) -> Result<()>;
            fn close_profiles_manager(&self) -> Result<()>;
            fn set_profile_lock_timeout(&self, timeout_ms: u32) -> Result<()>;
            fn lock_profile(&self) -> Result<()>;
            fn record_profile_activity(&self, now_ms: i64, force: bool) -> Result<()>;
            fn select_profile_for_edit(&self, profile_id: &str) -> Result<()>;
            fn create_profile(
                &self,
                name: &str,
                clone_addons: bool,
                pin: &str,
                can_manage_addons: bool,
                avatar: i32,
                gravatar_email: &str,
            ) -> Result<()>;
            fn update_profile(
                &self,
                profile_id: &str,
                name: &str,
                pin: &str,
                remove_pin: bool,
                can_manage_addons: bool,
                avatar: i32,
                gravatar_email: &str,
                remove_gravatar: bool,
            ) -> Result<()>;
            fn delete_profile(&self, profile_id: &str) -> Result<()>;
            fn profile_install_addon(&self, profile_id: &str, manifest_url: &str) -> Result<()>;
            fn profile_uninstall_addon(&self, profile_id: &str, transport_url: &str) -> Result<()>;
            fn profile_import_account(
                &self,
                email: &str,
                password: &str,
                target_profile_id: &str,
                new_name: &str,
                new_pin: &str,
                avatar: i32,
                can_manage_addons: bool,
            ) -> Result<()>;

            /// Fetches an image asynchronously through `client-core`'s image cache.
            ///
            /// `max_width`/`max_height` bound the Rust-side fallback decode;
            /// `qt_supports_webp` reports whether Qt has the `qwebp` plugin.
            fn fetch_image(
                &self,
                receiver: usize,
                request_id: u64,
                url: &str,
                max_width: u32,
                max_height: u32,
                qt_supports_webp: bool,
            ) -> Result<()>;
            /// Aborts the in-flight image fetch for `request_id`, if any.
            fn cancel_image(&self, request_id: u64);

            // Window / navigation lifecycle
            fn select_tab(&self, tab: i32) -> Result<()>;
            fn navigate_back(&self) -> Result<()>;
            fn navigate_forward(&self) -> Result<()>;
            fn open_external_url(&self, url: &str) -> Result<()>;
            fn play_clipboard_url(&self) -> Result<()>;
            fn dispatch_focus_sync(&self) -> Result<()>;
            fn sync_now(&self) -> Result<()>;
            fn export_account_data(&self) -> Result<()>;
            fn settings_change_interface_language(&self, lang: &str) -> Result<()>;
            fn settings_change_seek_duration(&self, value: i32) -> Result<()>;
            fn settings_change_seek_short_duration(&self, value: i32) -> Result<()>;
            fn settings_change_next_video_popup_duration(&self, value: i32) -> Result<()>;
            fn settings_change_subtitles_size(&self, value: i32) -> Result<()>;
            fn settings_change_subtitles_offset(&self, value: i32) -> Result<()>;
            fn settings_change_subtitles_bold(&self, value: bool) -> Result<()>;
            fn settings_change_subtitles_text_color(&self, value: u32) -> Result<()>;
            fn settings_change_subtitles_background_color(&self, value: u32) -> Result<()>;
            fn settings_change_subtitles_outline_color(&self, value: u32) -> Result<()>;
            fn settings_change_subtitles_language(&self, lang: &str) -> Result<()>;
            fn settings_change_audio_language(&self, lang: &str) -> Result<()>;
            fn settings_change_torrent_profile(&self, profile: &str) -> Result<()>;
            fn settings_change_hardware_acceleration(&self, enabled: bool) -> Result<()>;
            fn settings_change_binge_watching(&self, enabled: bool) -> Result<()>;
            fn settings_change_discord_rpc_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_hide_spoilers(&self, enabled: bool) -> Result<()>;
            fn settings_change_gamepad_support(&self, enabled: bool) -> Result<()>;
            fn settings_change_play_in_background(&self, enabled: bool) -> Result<()>;
            fn settings_change_pause_on_minimize(&self, enabled: bool) -> Result<()>;
            fn settings_change_quit_on_close(&self, enabled: bool) -> Result<()>;
            fn settings_change_esc_exit_fullscreen(&self, enabled: bool) -> Result<()>;
            fn settings_change_board_spotlight_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_board_spotlight_show_catalog_rows(&self, show: bool) -> Result<()>;
            fn settings_load_board_catalogs(&self, load_all: bool) -> Result<()>;
            fn settings_unload_board_catalogs(&self) -> Result<()>;
            fn settings_toggle_board_spotlight_catalog(
                &self,
                addon_base: &str,
                catalog_type: &str,
                catalog_id: &str,
            ) -> Result<()>;
            fn settings_reset_board_spotlight_catalogs(&self) -> Result<()>;
            fn settings_change_interface_scale(&self, scale: u8) -> Result<()>;
            fn settings_clear_search_history(&self) -> Result<()>;
            fn settings_toggle_trakt(&self) -> Result<()>;
            fn settings_subscribe_calendar(&self) -> Result<()>;
            fn settings_add_streaming_server_url(&self, value: &str) -> Result<()>;
            fn settings_select_streaming_server_url(&self, value: &str) -> Result<()>;
            fn settings_reload_streaming_server(&self) -> Result<()>;
            fn settings_delete_streaming_server_url(&self, value: &str) -> Result<()>;
            fn settings_change_cache_root(&self, value: &str) -> Result<()>;
            fn settings_change_streaming_https_endpoint(&self, value: &str) -> Result<()>;
            fn settings_change_streaming_transcode_profile(&self, value: &str) -> Result<()>;
            fn settings_change_seeding_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_dht_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_pex_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_lsd_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_apply_cache_settings(&self, gb: f32) -> Result<()>;
            fn settings_copy_remote_url(&self, value: &str) -> Result<()>;
            fn settings_refresh_logs(&self) -> Result<()>;
            fn settings_open_logs_folder(&self) -> Result<()>;
            fn settings_change_tidb_api_key(&self, value: &str) -> Result<()>;
            fn settings_change_tidb_show_intro(&self, enabled: bool) -> Result<()>;
            fn settings_change_tidb_show_recap(&self, enabled: bool) -> Result<()>;
            fn settings_change_tidb_show_credits(&self, enabled: bool) -> Result<()>;
            fn settings_change_tidb_show_preview(&self, enabled: bool) -> Result<()>;
            fn settings_change_custom_titlebar(&self, enabled: bool) -> Result<()>;
            fn settings_change_video_renderer(&self, renderer: &str) -> Result<()>;
            fn settings_change_hwdec_override(&self, hwdec: &str) -> Result<()>;
            fn settings_change_display_resample_sync(&self, enabled: bool) -> Result<()>;
            fn settings_change_interpolation_mode(&self, mode: &str) -> Result<()>;
            fn settings_change_motion_strength(&self, strength: f32) -> Result<()>;
            fn settings_change_dv_p7_el_fallback(&self, enabled: bool) -> Result<()>;
            fn settings_change_tone_mapping(&self, mode: &str) -> Result<()>;
            fn settings_change_target_peak(&self, peak: &str) -> Result<()>;
            fn settings_change_deband_preset(&self, preset: &str) -> Result<()>;
            fn settings_change_deinterlace_mode(&self, mode: &str) -> Result<()>;
            fn settings_change_scaling_profile(&self, profile: &str) -> Result<()>;
            fn settings_change_audio_device(&self, device_id: &str) -> Result<()>;
            fn settings_change_audio_passthrough_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_audio_passthrough_codecs(&self, codecs: Vec<String>) -> Result<()>;
            fn settings_change_audio_channels(&self, channels: &str) -> Result<()>;
            fn settings_change_audio_normalize_downmix(&self, enabled: bool) -> Result<()>;
            fn settings_change_audio_loudness_preset(&self, preset: &str) -> Result<()>;
            fn settings_change_volume_max(&self, volume_max: u16) -> Result<()>;
            fn settings_change_audio_pitch_correction(&self, enabled: bool) -> Result<()>;
            fn settings_change_sub_ass_override(&self, mode: &str) -> Result<()>;
            fn settings_change_secondary_sub_scale(&self, scale: f32) -> Result<()>;
            fn settings_change_secondary_sub_pos(&self, pos: u8) -> Result<()>;
            fn settings_change_sub_hdr_peak(&self, peak: &str) -> Result<()>;
            fn settings_change_sub_fix_timing(&self, enabled: bool) -> Result<()>;
            fn settings_change_cache_preset(&self, preset: &str) -> Result<()>;
            fn settings_change_seek_precision(&self, mode: &str) -> Result<()>;
            fn settings_change_screenshot_format(&self, format: &str) -> Result<()>;
            fn settings_change_custom_shader_paths(&self, paths: Vec<String>) -> Result<()>;
            fn settings_change_advanced_mpv_options(
                &self,
                options: Vec<String>,
            ) -> Result<Vec<String>>;
            fn settings_change_proxy_streams_enabled(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_encryption_mode(&self, mode: &str) -> Result<()>;
            fn settings_change_bt_anonymous_mode(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_allow_multiple_connections_per_ip(
                &self,
                enabled: bool,
            ) -> Result<()>;
            fn settings_change_bt_validate_https_trackers(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_ssrf_mitigation(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_proxy_type(&self, proxy_type: &str) -> Result<()>;
            fn settings_change_bt_proxy_host(&self, host: &str) -> Result<()>;
            fn settings_change_bt_proxy_port(&self, port: u16) -> Result<()>;
            fn settings_change_bt_proxy_username(&self, username: &str) -> Result<()>;
            fn settings_change_bt_proxy_password(&self, password: &str) -> Result<()>;
            fn settings_change_bt_proxy_host_port(&self, host: &str, port: u16) -> Result<()>;
            fn settings_change_bt_proxy_credentials(
                &self,
                username: &str,
                password: &str,
            ) -> Result<()>;
            fn settings_change_bt_proxy_hostnames(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_proxy_peer_connections(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_proxy_tracker_connections(&self, enabled: bool) -> Result<()>;
            fn settings_change_bt_proxy_send_host_in_connect(&self, enabled: bool) -> Result<()>;

            // Authentication
            fn auth_submit_login(&self, email: &str, password: &str) -> Result<()>;
            fn auth_submit_register(
                &self,
                email: &str,
                password: &str,
                tos: bool,
                privacy: bool,
                marketing: bool,
            ) -> Result<()>;
            fn auth_facebook_login(&self) -> Result<()>;
            fn auth_apple_login(&self) -> Result<()>;
            fn auth_cancel(&self) -> Result<()>;
            fn auth_request_password_reset(&self, email: &str) -> Result<()>;
            fn auth_logout(&self) -> Result<()>;
            fn auth_guest_login(&self) -> Result<()>;
            fn auth_delete_account(&self, password: &str) -> Result<()>;

            // Board
            fn board_catalog_visible(&self, index: i32) -> Result<()>;
            fn board_select_item(&self, id: &str, media_type: &str, video_id: &str) -> Result<()>;
            fn board_play_item(&self, id: &str) -> Result<()>;
            fn board_remove_continue_watching(&self, id: &str) -> Result<()>;
            fn board_see_all_continue_watching(&self) -> Result<()>;
            fn board_see_all_catalog(&self, catalog_index: i32) -> Result<()>;
            fn board_dismiss_server_warning(&self) -> Result<()>;
            fn board_dismiss_server_warning_on_reload(&self) -> Result<()>;
            fn board_dismiss_server_warning_on_open_settings(&self) -> Result<()>;
            fn board_toggle_spotlight_library(&self, id: &str) -> Result<()>;
            fn board_play_spotlight_trailer(&self, id: &str) -> Result<()>;

            // Discover
            fn discover_load_next_page(&self) -> Result<()>;
            fn discover_type_changed(&self, r_type: &str) -> Result<()>;
            fn discover_catalog_changed(&self, cat_name: &str) -> Result<()>;
            fn discover_catalog_changed_at(&self, index: usize) -> Result<()>;
            fn discover_genre_changed(&self, genre: &str) -> Result<()>;
            fn discover_extra_changed(&self, name: &str, value: &str) -> Result<()>;
            fn discover_search_changed(&self, query: &str) -> Result<()>;
            fn discover_install_selected_addon(&self) -> Result<()>;
            fn discover_select_item(
                &self,
                id: &str,
                media_type: &str,
                video_id: &str,
            ) -> Result<()>;
            fn discover_activate_item(
                &self,
                id: &str,
                media_type: &str,
                video_id: &str,
            ) -> Result<()>;
            fn discover_play_preview(&self) -> Result<()>;
            fn discover_toggle_library_preview(&self, library_id: &str) -> Result<()>;

            // Library
            fn library_load_next_page(&self) -> Result<()>;
            fn library_type_changed(&self, label: &str) -> Result<()>;
            fn library_sort_changed(&self, label: &str) -> Result<()>;
            fn library_search_changed(&self, query: &str) -> Result<()>;
            fn library_select_item(&self, id: &str, media_type: &str, video_id: &str)
            -> Result<()>;
            fn library_remove_item(&self, id: &str) -> Result<()>;
            fn library_set_watched(&self, id: &str, is_watched: bool) -> Result<()>;
            fn library_dismiss_item(&self, id: &str) -> Result<()>;
            fn library_play_item(&self, id: &str) -> Result<()>;

            // Calendar
            fn calendar_previous(&self) -> Result<()>;
            fn calendar_next(&self) -> Result<()>;
            fn calendar_select_item(
                &self,
                id: &str,
                media_type: &str,
                video_id: &str,
            ) -> Result<()>;

            // Details & Streams
            fn details_toggle_library(&self) -> Result<()>;
            fn details_toggle_user_rating(&self, status: &str) -> Result<()>;
            fn details_toggle_watched(&self) -> Result<()>;
            fn details_open_link(&self, category: &str, name: &str) -> Result<()>;
            fn details_notifications_changed(&self, enabled: bool) -> Result<()>;
            fn details_season_changed(&self, season: i32) -> Result<()>;
            fn details_season_step(&self, direction: i32) -> Result<()>;
            fn details_episode_changed(&self, video_id: &str) -> Result<()>;
            fn details_manual_episode_selected(&self, season: i32, episode: i32) -> Result<()>;
            fn details_episode_search_changed(&self, query: &str) -> Result<()>;
            fn details_toggle_episode_watched(&self, video_id: &str) -> Result<()>;
            fn details_toggle_season_watched(&self, season: i32) -> Result<()>;
            fn details_share_copy(&self, share_url: &str) -> Result<()>;
            fn details_share_social(&self, platform: &str, share_url: &str) -> Result<()>;
            fn stream_play(&self, selection_id: &str) -> Result<()>;
            fn stream_ranking_mode_changed(&self, mode: &str) -> Result<()>;
            fn stream_show_filtered_changed(&self, show: bool) -> Result<()>;
            fn stream_copy_link(&self, selection_id: &str) -> bool;
            fn stream_copy_magnet(&self, selection_id: &str) -> bool;

            // Player
            fn player_attach_media_controls(&self, hwnd: u64) -> Result<()>;
            fn player_report_position(
                &self,
                generation: u64,
                position_secs: f64,
                duration_secs: f64,
            ) -> Result<()>;
            fn player_report_seek(
                &self,
                generation: u64,
                position_secs: f64,
                duration_secs: f64,
            ) -> Result<()>;
            fn player_report_paused(&self, generation: u64, paused: bool) -> Result<()>;
            fn player_report_ended(&self, generation: u64) -> Result<()>;
            fn player_report_error(&self, generation: u64, message: &str) -> Result<()>;
            fn player_report_unload(&self) -> Result<()>;
            fn player_skip_active_segment(&self) -> f64;
            fn player_play_next_episode(&self) -> Result<()>;
            fn player_set_sleep_mode(&self, value: i32) -> Result<()>;
            fn player_prepare_capture_path(&self) -> Result<String>;
            fn player_export_diagnostics(&self, snapshot: &str) -> Result<String>;

            // Search
            fn search_query_edited(&self, query: &str, generation: u64) -> Result<()>;
            fn search_submit(&self, query: &str, generation: u64) -> Result<()>;
            fn search_open_item(
                &self,
                id: &str,
                media_type: &str,
                video_id: &str,
                generation: u64,
            ) -> Result<()>;
            fn search_catalog_visible(&self, index: i32) -> Result<()>;
            fn search_catalog_load_next_page(&self, index: i32) -> Result<()>;
            fn search_catalog_retry(&self, index: i32) -> Result<()>;

            // Content Settings (catalog & stream-addon customization)
            fn move_content_item(&self, key: &str, target_position: u32) -> Result<()>;
            fn set_content_visibility(&self, key: &str, visible: bool) -> Result<()>;
            fn set_content_title(&self, key: &str, title: &str) -> Result<()>;
            fn retry_content_settings_sync(&self) -> Result<()>;
            fn set_content_settings_target(&self, profile_id: &str) -> Result<()>;

            // Addons & Community Addons
            fn addons_load_next_page(&self) -> Result<()>;
            fn addons_install(&self, manifest_url: &str) -> Result<()>;
            fn addons_uninstall(&self, transport_url: &str) -> Result<()>;
            fn addons_upgrade(&self, transport_url: &str) -> Result<()>;
            fn addons_install_all_profiles(&self, manifest_url: &str) -> Result<()>;
            fn addons_uninstall_all_profiles(&self, transport_url: &str) -> Result<()>;
            fn addons_open_details(&self, transport_url: &str) -> Result<()>;
            fn addons_close_details(&self) -> Result<()>;
            fn addons_configure(&self, configuration_url: &str) -> Result<()>;
            fn addons_share(&self, transport_url: &str) -> Result<()>;
            fn addons_share_social(&self, platform: &str, transport_url: &str) -> Result<()>;
            fn addons_search_changed(&self, query: &str) -> Result<()>;
            fn addons_community_filters_changed(
                &self,
                media_type: &str,
                sort: &str,
                category: &str,
                query: &str,
            ) -> Result<()>;
            fn addons_community_load_next(
                &self,
                media_type: &str,
                sort: &str,
                category: &str,
                query: &str,
                page: i32,
            ) -> Result<()>;
            fn addons_community_unlock_adult(
                &self,
                pin: &str,
                media_type: &str,
                sort: &str,
                category: &str,
                query: &str,
            ) -> Result<()>;
            fn addons_community_open_directory(&self) -> Result<()>;

            // Offline Downloads
            fn downloads_refresh(&self) -> Result<()>;
            fn downloads_add_selection(&self, selection_id: &str) -> Result<()>;
            fn downloads_add_current_player_stream(&self) -> Result<()>;
            fn downloads_add_season_for_selection(&self, selection_id: &str) -> Result<()>;
            fn downloads_estimate_selection(&self, selection_id: &str) -> Result<()>;
            fn downloads_pause(&self, id: &str) -> Result<()>;
            fn downloads_resume(&self, id: &str) -> Result<()>;
            fn downloads_remove(&self, id: &str) -> Result<()>;
            fn downloads_remove_many(&self, ids: Vec<String>) -> Result<()>;
            fn downloads_pause_all(&self) -> Result<()>;
            fn downloads_resume_all(&self) -> Result<()>;
            fn downloads_retry_missing_assets(&self, id: &str) -> Result<()>;
            fn downloads_play(&self, download_id: &str) -> Result<()>;
            fn downloads_switch_to_local_server(&self) -> Result<()>;
            fn downloads_active_count(&self) -> u32;
            fn downloads_notify_player_buffering(&self, buffering: bool) -> Result<()>;
            fn downloads_notify_system_sleep(&self) -> Result<()>;
            fn downloads_notify_system_wake(&self) -> Result<()>;
            fn downloads_set_online(&self, online: bool) -> Result<()>;

            /// Shuts down `AppSession` and checkpoints the Turso database cleanly.
            fn shutdown_session(handle: Box<SessionHandle>) -> Result<()>;
            /// Flushes and releases process-wide logger guards after Qt shutdown.
            fn finalize_logger_guards();
        }
    }

    #[derive(Clone)]
    pub(crate) struct ActiveControllers {
        pub(crate) runtime_handle: tokio::runtime::Handle,
        pub(crate) ui: UiHandle,
        pub(crate) navigation: NavigationController,
        pub(crate) ui_state: Arc<AppUiState>,
        pub(crate) auth: AuthController,
        pub(crate) board: BoardController,
        pub(crate) discover: DiscoverController,
        pub(crate) library: LibraryController,
        pub(crate) calendar: CalendarController,
        pub(crate) addons: AddonsController,
        pub(crate) content_settings: ContentSettingsController,
        pub(crate) community_addons: CommunityAddonsController,
        pub(crate) details: DetailsController,
        pub(crate) downloads: DownloadsController,
        pub(crate) player: client_core::models::player::PlayerController,
        pub(crate) search: SearchController,
        pub(crate) settings: SettingsController,
        pub(crate) settings_bootstrap: SettingsBootstrapView,
        pub(crate) profiles: ProfilesManagerController,
        pub(crate) streams: StreamActionController,
        pub(crate) window: WindowController,
    }

    impl ActiveControllers {
        fn from_session(session: &AppSession, runtime_handle: tokio::runtime::Handle) -> Self {
            Self {
                runtime_handle,
                ui: session.ui.clone(),
                navigation: session.navigation.clone(),
                ui_state: Arc::clone(&session.ui_state),
                auth: session.auth.clone(),
                board: session.board.clone(),
                discover: session.discover.clone(),
                library: session.library.clone(),
                calendar: session.calendar.clone(),
                addons: session.addons.clone(),
                content_settings: session.content_settings.clone(),
                community_addons: session.community_addons.clone(),
                details: session.details.clone(),
                downloads: session.downloads.clone(),
                player: session.player.clone(),
                search: session.search.clone(),
                settings: session.settings.clone(),
                settings_bootstrap: session.settings_bootstrap.clone(),
                profiles: session.profiles.clone(),
                streams: session.streams.clone(),
                window: session.window.clone(),
            }
        }
    }

    /// Owns the running `AppSession` lifecycle handle across the FFI boundary.
    pub(crate) struct SessionHandle {
        runtime: Option<Runtime>,
        startup_task: Option<JoinHandle<Result<AppSession, String>>>,
        ui_state: Option<Arc<AppUiState>>,
        controllers: Arc<Mutex<Option<Arc<ActiveControllers>>>>,
        /// In-flight image fetches by request id, so Qt can cancel them.
        image_tasks: Arc<Mutex<HashMap<u64, AbortHandle>>>,
    }

    impl std::fmt::Debug for SessionHandle {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SessionHandle")
                .field("has_runtime", &self.runtime.is_some())
                .field("has_startup_task", &self.startup_task.is_some())
                .finish_non_exhaustive()
        }
    }

    impl SessionHandle {
        fn with_controllers<T>(
            &self,
            action: impl FnOnce(&ActiveControllers) -> T,
        ) -> Result<T, String> {
            let active = self
                .controllers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
                .ok_or_else(|| "session is not active".to_owned())?;
            let _enter = active.runtime_handle.enter();
            Ok(action(&active))
        }

        fn shutdown_inner(&mut self) -> Result<(), String> {
            self.abort_image_tasks();
            self.ui_state = None;
            *self
                .controllers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;

            let Some(runtime) = self.runtime.take() else {
                return Ok(());
            };

            let (shutdown_result, _event_rx_guard) = if let Some(startup_task) =
                self.startup_task.take()
            {
                runtime.block_on(async move {
                    match startup_task.await {
                        Ok(Ok(session)) => {
                            // Run AppSession::shutdown_keeping_event_rx on a Tokio worker thread so
                            // `tokio::task::block_in_place` and `db::close_and_checkpoint_db`
                            // execute inside a multi-threaded runtime worker context.
                            match tokio::spawn(async move { session.shutdown_keeping_event_rx() }).await {
                                Ok((result, guard)) => (
                                    result.map_err(|error| format!("AppSession shutdown failed: {error}")),
                                    guard,
                                ),
                                Err(error) => (
                                    Err(format!("session shutdown task failed: {error}")),
                                    client_core::app_session::ShutdownEventGuard::default(),
                                ),
                            }
                        }
                        Ok(Err(startup_error)) => {
                            let result = if let Err(checkpoint_error) =
                                client_core::db::close_and_checkpoint_db().await
                            {
                                Err(format!(
                                    "{startup_error} (database WAL checkpoint failed: {checkpoint_error})"
                                ))
                            } else {
                                Err(startup_error)
                            };
                            (result, client_core::app_session::ShutdownEventGuard::default())
                        }
                        Err(join_error) => {
                            let result = if let Err(checkpoint_error) =
                                client_core::db::close_and_checkpoint_db().await
                            {
                                Err(format!(
                                    "AppSession startup task failed: {join_error} (database WAL checkpoint failed: {checkpoint_error})"
                                ))
                            } else {
                                Err(format!("AppSession startup task failed: {join_error}"))
                            };
                            (result, client_core::app_session::ShutdownEventGuard::default())
                        }
                    }
                })
            } else {
                (
                    Ok(()),
                    client_core::app_session::ShutdownEventGuard::default(),
                )
            };

            // Clear the global runtime handle before stopping worker threads so a
            // subsequent start_session never schedules work on a stopped runtime.
            client_core::app_session::clear_runtime_handle();

            // Stop all remaining Tokio worker threads before C++ teardown / exit().
            // `_event_rx_guard` stays alive across `shutdown_timeout` so in-flight
            // `stremio-core` effects never see a disconnected event channel.
            runtime.shutdown_timeout(Duration::from_secs(2));
            shutdown_result
        }

        fn select_profile(&self, profile_id: &str, pin: &str) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.switch_profile(profile_id, pin))
        }

        fn select_profile_for_edit(&self, profile_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.select_for_edit(profile_id))
        }

        fn open_profiles_manager(&self) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.open_profiles_manager())
        }

        fn close_profiles_manager(&self) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.close_profiles_manager())
        }

        fn set_profile_lock_timeout(&self, timeout_ms: u32) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.set_profile_lock_timeout(timeout_ms))
        }

        fn lock_profile(&self) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.lock_profile())
        }

        fn record_profile_activity(&self, now_ms: i64, force: bool) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.record_profile_activity(now_ms, force))
        }

        fn create_profile(
            &self,
            name: &str,
            clone_addons: bool,
            pin: &str,
            can_manage_addons: bool,
            avatar: i32,
            gravatar_email: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.profiles.create_profile(
                    name,
                    clone_addons,
                    pin,
                    can_manage_addons,
                    avatar,
                    gravatar_email,
                );
            })
        }

        fn update_profile(
            &self,
            profile_id: &str,
            name: &str,
            pin: &str,
            remove_pin: bool,
            can_manage_addons: bool,
            avatar: i32,
            gravatar_email: &str,
            remove_gravatar: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.profiles.update_profile(
                    profile_id,
                    name,
                    pin,
                    remove_pin,
                    can_manage_addons,
                    avatar,
                    gravatar_email,
                    remove_gravatar,
                );
            })
        }

        fn delete_profile(&self, profile_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.profiles.delete_profile(profile_id))
        }

        fn profile_install_addon(
            &self,
            profile_id: &str,
            manifest_url: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.profiles
                    .install_addon_for_profile(profile_id, manifest_url.to_owned());
            })
        }

        fn profile_uninstall_addon(
            &self,
            profile_id: &str,
            transport_url: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.profiles
                    .uninstall_addon_for_profile(profile_id, transport_url);
            })
        }

        fn profile_import_account(
            &self,
            email: &str,
            password: &str,
            target_profile_id: &str,
            new_name: &str,
            new_pin: &str,
            avatar: i32,
            can_manage_addons: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.profiles.import_account(
                    email,
                    password,
                    target_profile_id,
                    new_name,
                    new_pin,
                    avatar,
                    can_manage_addons,
                );
            })
        }

        fn fetch_image(
            &self,
            receiver: usize,
            request_id: u64,
            url: &str,
            max_width: u32,
            max_height: u32,
            qt_supports_webp: bool,
        ) -> Result<(), String> {
            let Some(runtime) = self.runtime.as_ref() else {
                return Err("session runtime is not running".to_owned());
            };
            let url = url.to_owned();
            let downloads = self
                .controllers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .map(|c| c.downloads.clone());
            let image_tasks = Arc::clone(&self.image_tasks);
            let task_image_tasks = Arc::clone(&image_tasks);
            // Cleanup removes the entry only if it still belongs to this
            // task, so a late superseded fetch cannot evict a newer one
            // using the same request id. The lock keeps this handle visible
            // before cleanup can inspect it.
            let own_handle: Arc<Mutex<Option<AbortHandle>>> = Arc::new(Mutex::new(None));
            let task_own_handle = Arc::clone(&own_handle);
            // Hold the lock across spawn + insert so a fast completion
            // cannot clean up before its handle is registered.
            let mut tasks = image_tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let handle = runtime.spawn(async move {
                let result = fetch_image_result(
                    request_id,
                    url,
                    max_width,
                    max_height,
                    qt_supports_webp,
                    downloads,
                )
                .await;
                crate::convert::dispatch_image_fetched(receiver, &result);
                let mut tasks = task_image_tasks
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let own = task_own_handle
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if let Some(own) = own {
                    remove_image_task_if_current(&mut tasks, request_id, &own);
                }
            });
            let abort_handle = handle.abort_handle();
            *own_handle
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(abort_handle.clone());
            let previous = tasks.insert(request_id, abort_handle);
            drop(tasks);
            // Detach the JoinHandle: the AbortHandle in the map (and the
            // task's own copy) is the cancellation authority now.
            drop(handle);
            if let Some(previous) = previous {
                previous.abort();
            }
            Ok(())
        }

        fn cancel_image(&self, request_id: u64) {
            let handle = self
                .image_tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&request_id);
            if let Some(handle) = handle {
                handle.abort();
            }
        }

        fn abort_image_tasks(&self) {
            let mut tasks = self
                .image_tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (_, handle) in tasks.drain() {
                handle.abort();
            }
        }

        fn select_tab(&self, tab: i32) -> Result<(), String> {
            self.with_controllers(|c| c.streams.tab_changed(tab))
        }

        fn navigate_back(&self) -> Result<(), String> {
            self.with_controllers(|c| c.streams.navigation_back())
        }

        fn navigate_forward(&self) -> Result<(), String> {
            self.with_controllers(|c| c.streams.navigation_forward())
        }

        fn open_external_url(&self, url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.streams.open_external_url(url))
        }

        fn play_clipboard_url(&self) -> Result<(), String> {
            self.with_controllers(|c| c.streams.play_url_magnet_from_clipboard())
        }

        fn dispatch_focus_sync(&self) -> Result<(), String> {
            self.with_controllers(|c| c.window.dispatch_focus_sync())
        }

        fn sync_now(&self) -> Result<(), String> {
            self.with_controllers(|c| c.window.sync_now())
        }

        fn export_account_data(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.export_data())
        }

        fn settings_change_interface_language(&self, lang: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_interface_language(lang))
        }

        fn settings_change_seek_duration(&self, value: i32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_seek_duration(&value.to_string()))
        }

        fn settings_change_seek_short_duration(&self, value: i32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_seek_short_duration(&value.to_string()))
        }

        fn settings_change_next_video_popup_duration(&self, value: i32) -> Result<(), String> {
            self.with_controllers(|c| {
                c.settings
                    .change_next_video_popup_duration(&value.to_string());
            })
        }

        fn settings_change_subtitles_size(&self, value: i32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_subtitles_size(&value.to_string()))
        }

        fn settings_change_subtitles_offset(&self, value: i32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_subtitles_offset(&value.to_string()))
        }

        fn settings_change_subtitles_bold(&self, value: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_subtitles_bold(value))
        }

        fn settings_change_subtitles_text_color(&self, value: u32) -> Result<(), String> {
            self.with_controllers(|c| {
                c.settings
                    .change_subtitles_text_color(rgba_from_argb(value));
            })
        }

        fn settings_change_subtitles_background_color(&self, value: u32) -> Result<(), String> {
            self.with_controllers(|c| {
                c.settings
                    .change_subtitles_background_color(rgba_from_argb(value));
            })
        }

        fn settings_change_subtitles_outline_color(&self, value: u32) -> Result<(), String> {
            self.with_controllers(|c| {
                c.settings
                    .change_subtitles_outline_color(rgba_from_argb(value));
            })
        }

        fn settings_change_subtitles_language(&self, lang: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_subtitles_language(lang))
        }

        fn settings_change_audio_language(&self, lang: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_language(lang))
        }

        fn settings_change_torrent_profile(&self, profile: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_torrent_profile(profile))
        }

        fn settings_change_hardware_acceleration(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_hardware_acceleration(enabled))
        }

        fn settings_change_binge_watching(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_binge_watching(enabled))
        }

        fn settings_change_discord_rpc_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_discord_rpc_enabled(enabled))
        }

        fn settings_change_hide_spoilers(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_hide_spoilers(enabled))
        }

        fn settings_change_gamepad_support(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_gamepad_support(enabled))
        }

        fn settings_change_play_in_background(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_play_in_background(enabled))
        }

        fn settings_change_pause_on_minimize(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_pause_on_minimize(enabled))
        }

        fn settings_change_quit_on_close(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_quit_on_close(enabled))
        }

        fn settings_change_esc_exit_fullscreen(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_esc_exit_fullscreen(enabled))
        }

        fn settings_change_board_spotlight_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_board_spotlight_enabled(enabled))
        }

        fn settings_change_board_spotlight_show_catalog_rows(
            &self,
            show: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_board_spotlight_show_catalog_rows(show))
        }

        fn settings_load_board_catalogs(&self, load_all: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.load_board_catalogs(load_all))
        }

        fn settings_unload_board_catalogs(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.unload_board_catalogs())
        }

        fn settings_toggle_board_spotlight_catalog(
            &self,
            addon_base: &str,
            catalog_type: &str,
            catalog_id: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.settings
                    .toggle_board_spotlight_catalog(addon_base, catalog_type, catalog_id);
            })
        }

        fn settings_reset_board_spotlight_catalogs(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.reset_board_spotlight_catalogs())
        }

        fn settings_change_interface_scale(&self, scale: u8) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_interface_scale(scale))
        }

        fn settings_clear_search_history(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.clear_search_history())
        }

        fn settings_toggle_trakt(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.toggle_trakt())
        }

        fn settings_subscribe_calendar(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.subscribe_calendar())
        }

        fn settings_add_streaming_server_url(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.add_streaming_server_url(value))
        }

        fn settings_select_streaming_server_url(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.select_streaming_server_url(value))
        }

        fn settings_reload_streaming_server(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.reload_streaming_server())
        }

        fn settings_delete_streaming_server_url(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.delete_streaming_server_url(value))
        }

        fn settings_change_cache_root(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_cache_root(value))
        }

        fn settings_change_streaming_https_endpoint(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_streaming_https_endpoint(value))
        }

        fn settings_change_streaming_transcode_profile(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_streaming_transcode_profile(value))
        }

        fn settings_change_seeding_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_seeding_enabled(enabled))
        }

        fn settings_change_dht_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_dht_enabled(enabled))
        }

        fn settings_change_pex_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_pex_enabled(enabled))
        }

        fn settings_change_lsd_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_lsd_enabled(enabled))
        }

        fn settings_apply_cache_settings(&self, gb: f32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.apply_cache_settings(gb))
        }

        fn settings_copy_remote_url(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.copy_remote_url(value))
        }

        fn settings_refresh_logs(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.refresh_logs())
        }

        fn settings_open_logs_folder(&self) -> Result<(), String> {
            self.with_controllers(|c| c.settings.open_logs_folder())
        }

        fn settings_change_tidb_api_key(&self, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_tidb_api_key(value))
        }

        fn settings_change_tidb_show_intro(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_tidb_show_intro(enabled))
        }

        fn settings_change_tidb_show_recap(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_tidb_show_recap(enabled))
        }

        fn settings_change_tidb_show_credits(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_tidb_show_credits(enabled))
        }

        fn settings_change_tidb_show_preview(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_tidb_show_preview(enabled))
        }

        fn settings_change_custom_titlebar(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_custom_titlebar(enabled))
        }

        fn settings_change_video_renderer(&self, renderer: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_video_renderer(renderer))
        }

        fn settings_change_hwdec_override(&self, hwdec: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_hwdec_override(hwdec))
        }

        fn settings_change_display_resample_sync(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_display_resample_sync(enabled))
        }

        fn settings_change_interpolation_mode(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_interpolation_mode(mode))
        }

        fn settings_change_motion_strength(&self, strength: f32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_motion_strength(strength))
        }

        fn settings_change_dv_p7_el_fallback(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_dv_p7_el_fallback(enabled))
        }

        fn settings_change_tone_mapping(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_tone_mapping(mode))
        }

        fn settings_change_target_peak(&self, peak: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_target_peak(peak))
        }

        fn settings_change_deband_preset(&self, preset: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_deband_preset(preset))
        }

        fn settings_change_deinterlace_mode(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_deinterlace_mode(mode))
        }

        fn settings_change_scaling_profile(&self, profile: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_scaling_profile(profile))
        }

        fn settings_change_audio_device(&self, device_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_device(device_id))
        }

        fn settings_change_audio_passthrough_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_passthrough_enabled(enabled))
        }

        #[expect(
            clippy::needless_pass_by_value,
            reason = "cxx bridge extern Rust signature takes owned Vec<String> from C++"
        )]
        fn settings_change_audio_passthrough_codecs(
            &self,
            codecs: Vec<String>,
        ) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_passthrough_codecs(&codecs))
        }

        fn settings_change_audio_channels(&self, channels: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_channels(channels))
        }

        fn settings_change_audio_normalize_downmix(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_normalize_downmix(enabled))
        }

        fn settings_change_audio_loudness_preset(&self, preset: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_loudness_preset(preset))
        }

        fn settings_change_volume_max(&self, volume_max: u16) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_volume_max(volume_max))
        }

        fn settings_change_audio_pitch_correction(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_audio_pitch_correction(enabled))
        }

        fn settings_change_sub_ass_override(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_sub_ass_override(mode))
        }

        fn settings_change_secondary_sub_scale(&self, scale: f32) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_secondary_sub_scale(scale))
        }

        fn settings_change_secondary_sub_pos(&self, pos: u8) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_secondary_sub_pos(pos))
        }

        fn settings_change_sub_hdr_peak(&self, peak: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_sub_hdr_peak(peak))
        }

        fn settings_change_sub_fix_timing(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_sub_fix_timing(enabled))
        }

        fn settings_change_cache_preset(&self, preset: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_cache_preset(preset))
        }

        fn settings_change_seek_precision(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_seek_precision(mode))
        }

        fn settings_change_screenshot_format(&self, format: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_screenshot_format(format))
        }

        #[expect(
            clippy::needless_pass_by_value,
            reason = "cxx bridge extern Rust signature takes owned Vec<String> from C++"
        )]
        fn settings_change_custom_shader_paths(&self, paths: Vec<String>) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_custom_shader_paths(&paths))
        }

        #[expect(
            clippy::needless_pass_by_value,
            reason = "cxx bridge extern Rust signature takes owned Vec<String> from C++"
        )]
        fn settings_change_advanced_mpv_options(
            &self,
            options: Vec<String>,
        ) -> Result<Vec<String>, String> {
            self.with_controllers(|c| c.settings.change_advanced_mpv_options(&options))
        }

        fn settings_change_proxy_streams_enabled(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_proxy_streams_enabled(enabled))
        }

        fn settings_change_bt_encryption_mode(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_encryption_mode(mode))
        }

        fn settings_change_bt_anonymous_mode(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_anonymous_mode(enabled))
        }

        fn settings_change_bt_allow_multiple_connections_per_ip(
            &self,
            enabled: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.settings
                    .change_bt_allow_multiple_connections_per_ip(enabled);
            })
        }

        fn settings_change_bt_validate_https_trackers(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_validate_https_trackers(enabled))
        }

        fn settings_change_bt_ssrf_mitigation(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_ssrf_mitigation(enabled))
        }

        fn settings_change_bt_proxy_type(&self, proxy_type: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_type(proxy_type))
        }

        fn settings_change_bt_proxy_host(&self, host: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_host(host))
        }

        fn settings_change_bt_proxy_port(&self, port: u16) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_port(port))
        }

        fn settings_change_bt_proxy_username(&self, username: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_username(username))
        }

        fn settings_change_bt_proxy_password(&self, password: &str) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_password(password))
        }

        fn settings_change_bt_proxy_host_port(&self, host: &str, port: u16) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_host_port(host, port))
        }

        fn settings_change_bt_proxy_credentials(
            &self,
            username: &str,
            password: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_credentials(username, password))
        }

        fn settings_change_bt_proxy_hostnames(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_hostnames(enabled))
        }

        fn settings_change_bt_proxy_peer_connections(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_peer_connections(enabled))
        }

        fn settings_change_bt_proxy_tracker_connections(
            &self,
            enabled: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_tracker_connections(enabled))
        }

        fn settings_change_bt_proxy_send_host_in_connect(
            &self,
            enabled: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| c.settings.change_bt_proxy_send_host_in_connect(enabled))
        }

        fn auth_submit_login(&self, email: &str, password: &str) -> Result<(), String> {
            self.with_controllers(|c| c.auth.submit_login(email, password))
        }

        fn auth_submit_register(
            &self,
            email: &str,
            password: &str,
            tos: bool,
            privacy: bool,
            marketing: bool,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.auth
                    .submit_register(email, password, tos, privacy, marketing);
            })
        }

        fn auth_facebook_login(&self) -> Result<(), String> {
            self.with_controllers(|c| c.auth.facebook_login())
        }

        fn auth_apple_login(&self) -> Result<(), String> {
            self.with_controllers(|c| c.auth.apple_login())
        }

        fn auth_cancel(&self) -> Result<(), String> {
            self.with_controllers(|c| c.auth.cancel_auth())
        }

        fn auth_request_password_reset(&self, email: &str) -> Result<(), String> {
            self.with_controllers(|_| AuthController::request_password_reset(email))
        }

        fn auth_logout(&self) -> Result<(), String> {
            self.with_controllers(|c| c.auth.logout())
        }

        fn auth_guest_login(&self) -> Result<(), String> {
            self.with_controllers(|c| c.auth.guest_login())
        }

        fn auth_delete_account(&self, password: &str) -> Result<(), String> {
            self.with_controllers(|c| c.auth.delete_account(password))
        }

        fn board_catalog_visible(&self, index: i32) -> Result<(), String> {
            self.with_controllers(|c| c.board.catalog_visible(index))
        }

        fn board_select_item(
            &self,
            id: &str,
            media_type: &str,
            video_id: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.board
                    .select_item(id.to_owned(), media_type.to_owned(), video_id.to_owned());
            })
        }

        fn board_play_item(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.board.play_item(id.to_owned()))
        }

        fn board_remove_continue_watching(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.board.remove_continue_watching(id.to_owned()))
        }

        fn board_see_all_continue_watching(&self) -> Result<(), String> {
            self.with_controllers(|c| c.board.see_all_continue_watching())
        }

        fn board_see_all_catalog(&self, catalog_index: i32) -> Result<(), String> {
            self.with_controllers(|c| c.board.see_all_catalog(catalog_index))
        }

        fn board_dismiss_server_warning(&self) -> Result<(), String> {
            self.with_controllers(|_| BoardController::dismiss_server_warning())
        }

        fn board_dismiss_server_warning_on_reload(&self) -> Result<(), String> {
            self.with_controllers(|c| c.board.dismiss_server_warning_on_reload())
        }

        fn board_dismiss_server_warning_on_open_settings(&self) -> Result<(), String> {
            self.with_controllers(|c| c.board.dismiss_server_warning_on_open_settings())
        }

        fn board_toggle_spotlight_library(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.board.toggle_spotlight_library(id.to_owned()))
        }

        fn board_play_spotlight_trailer(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.board.play_spotlight_trailer(id))
        }

        fn discover_load_next_page(&self) -> Result<(), String> {
            self.with_controllers(|c| c.discover.load_next_page())
        }

        fn discover_type_changed(&self, r_type: &str) -> Result<(), String> {
            self.with_controllers(|c| c.discover.type_changed(r_type))
        }

        fn discover_catalog_changed(&self, cat_name: &str) -> Result<(), String> {
            self.with_controllers(|c| c.discover.catalog_changed(cat_name))
        }

        fn discover_catalog_changed_at(&self, index: usize) -> Result<(), String> {
            self.with_controllers(|c| c.discover.catalog_changed_at(index))
        }

        fn discover_genre_changed(&self, genre: &str) -> Result<(), String> {
            self.with_controllers(|c| c.discover.genre_changed(genre))
        }

        fn discover_extra_changed(&self, name: &str, value: &str) -> Result<(), String> {
            self.with_controllers(|c| c.discover.extra_changed(name, value))
        }

        fn discover_search_changed(&self, query: &str) -> Result<(), String> {
            self.with_controllers(|c| c.discover.search_changed(query))
        }

        fn discover_install_selected_addon(&self) -> Result<(), String> {
            self.with_controllers(|c| c.discover.install_selected_addon())
        }

        fn discover_select_item(
            &self,
            id: &str,
            media_type: &str,
            video_id: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.discover
                    .select_item(id.to_owned(), media_type.to_owned(), video_id.to_owned());
            })
        }

        fn discover_activate_item(
            &self,
            id: &str,
            media_type: &str,
            video_id: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.discover
                    .activate_item(id.to_owned(), media_type.to_owned(), video_id.to_owned());
            })
        }

        fn discover_play_preview(&self) -> Result<(), String> {
            self.with_controllers(|c| c.discover.play_preview())
        }

        fn discover_toggle_library_preview(&self, library_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.discover.toggle_library_preview_for(library_id))
        }

        fn library_load_next_page(&self) -> Result<(), String> {
            self.with_controllers(|c| c.library.load_next_page())
        }

        fn library_type_changed(&self, label: &str) -> Result<(), String> {
            self.with_controllers(|c| c.library.type_changed(label))
        }

        fn library_sort_changed(&self, label: &str) -> Result<(), String> {
            self.with_controllers(|c| c.library.sort_changed(label))
        }

        fn library_search_changed(&self, query: &str) -> Result<(), String> {
            self.with_controllers(|c| c.library.search_changed(query))
        }

        fn library_select_item(
            &self,
            id: &str,
            media_type: &str,
            video_id: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.library
                    .select_item(id.to_owned(), media_type.to_owned(), video_id.to_owned());
            })
        }

        fn library_remove_item(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.library.remove_item(id.to_owned()))
        }

        fn library_set_watched(&self, id: &str, is_watched: bool) -> Result<(), String> {
            self.with_controllers(|c| c.library.set_watched(id.to_owned(), is_watched))
        }

        fn library_dismiss_item(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.library.dismiss_item(id.to_owned()))
        }

        fn library_play_item(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.library.play_item(id))
        }

        fn details_toggle_library(&self) -> Result<(), String> {
            self.with_controllers(|c| c.details.toggle_library())
        }

        fn details_toggle_user_rating(&self, status: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.toggle_user_rating(status))
        }

        fn details_toggle_watched(&self) -> Result<(), String> {
            self.with_controllers(|c| c.details.toggle_watched())
        }

        fn details_open_link(&self, category: &str, name: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.open_link(category, name))
        }

        fn details_notifications_changed(&self, enabled: bool) -> Result<(), String> {
            self.with_controllers(|c| c.details.notifications_changed(enabled))
        }

        fn details_season_changed(&self, season: i32) -> Result<(), String> {
            self.with_controllers(|c| c.details.season_changed(season))
        }

        fn details_season_step(&self, direction: i32) -> Result<(), String> {
            self.with_controllers(|c| c.details.season_step(direction))
        }

        fn details_episode_changed(&self, video_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.episode_changed(video_id.to_owned()))
        }

        fn details_manual_episode_selected(&self, season: i32, episode: i32) -> Result<(), String> {
            self.with_controllers(|c| c.details.manual_episode_selected(season, episode))
        }

        fn details_episode_search_changed(&self, query: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.episode_search_changed(query))
        }

        fn details_toggle_episode_watched(&self, video_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.toggle_episode_watched(video_id.to_owned()))
        }

        fn details_toggle_season_watched(&self, season: i32) -> Result<(), String> {
            self.with_controllers(|c| c.details.toggle_season_watched(season))
        }

        fn details_share_copy(&self, share_url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.share_copy(share_url))
        }

        fn details_share_social(&self, platform: &str, share_url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.details.share_social(platform, share_url))
        }

        fn stream_play(&self, selection_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.streams.play_stream(selection_id))
        }

        fn stream_ranking_mode_changed(&self, mode: &str) -> Result<(), String> {
            self.with_controllers(|c| c.streams.ranking_mode_changed(mode))
        }

        fn stream_show_filtered_changed(&self, show: bool) -> Result<(), String> {
            self.with_controllers(|c| c.streams.show_filtered_changed(show))
        }

        fn stream_copy_link(&self, selection_id: &str) -> bool {
            self.with_controllers(|c| c.streams.copy_stream_link(selection_id))
                .unwrap_or(false)
        }

        fn stream_copy_magnet(&self, selection_id: &str) -> bool {
            self.with_controllers(|c| c.streams.copy_magnet_link(selection_id))
                .unwrap_or(false)
        }

        fn player_attach_media_controls(&self, hwnd: u64) -> Result<(), String> {
            let hwnd = (hwnd != 0).then(|| usize::try_from(hwnd).ok()).flatten();
            self.with_controllers(|c| c.player.attach_media_controls(hwnd))
        }

        fn player_report_position(
            &self,
            generation: u64,
            position_secs: f64,
            duration_secs: f64,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.player
                    .report_position(generation, position_secs, duration_secs);
            })
        }

        fn player_report_seek(
            &self,
            generation: u64,
            position_secs: f64,
            duration_secs: f64,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.player
                    .report_seek(generation, position_secs, duration_secs);
            })
        }

        fn player_report_paused(&self, generation: u64, paused: bool) -> Result<(), String> {
            let status = if paused {
                client_core::media_session::PlaybackStatus::Paused
            } else {
                client_core::media_session::PlaybackStatus::Playing
            };
            self.with_controllers(|c| c.player.report_paused(generation, status))
        }

        fn player_report_ended(&self, generation: u64) -> Result<(), String> {
            self.with_controllers(|c| c.player.report_ended(generation))
        }

        fn player_report_error(&self, generation: u64, message: &str) -> Result<(), String> {
            self.with_controllers(|c| c.player.report_error(generation, message))
        }

        fn player_report_unload(&self) -> Result<(), String> {
            self.with_controllers(|c| c.player.report_unload())
        }

        fn player_skip_active_segment(&self) -> f64 {
            self.with_controllers(|c| c.player.skip_active_segment().unwrap_or(-1.0))
                .unwrap_or(-1.0)
        }

        fn player_play_next_episode(&self) -> Result<(), String> {
            self.with_controllers(|c| c.player.play_next_episode())
        }

        fn player_set_sleep_mode(&self, value: i32) -> Result<(), String> {
            self.with_controllers(|c| c.player.set_sleep_mode(value))
        }

        fn player_prepare_capture_path(&self) -> Result<String, String> {
            self.with_controllers(|c| c.player.prepare_capture_path())?
        }

        fn player_export_diagnostics(&self, snapshot: &str) -> Result<String, String> {
            self.with_controllers(|c| c.player.export_player_diagnostics(snapshot))?
        }

        fn search_query_edited(&self, query: &str, generation: u64) -> Result<(), String> {
            self.with_controllers(|c| c.search.query_edited(query, generation))
        }

        fn search_submit(&self, query: &str, generation: u64) -> Result<(), String> {
            self.with_controllers(|c| c.search.submit_search(query, generation))
        }

        fn search_open_item(
            &self,
            id: &str,
            media_type: &str,
            video_id: &str,
            generation: u64,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.search.open_item(
                    id.to_owned(),
                    media_type.to_owned(),
                    video_id.to_owned(),
                    generation,
                );
            })
        }

        fn addons_load_next_page(&self) -> Result<(), String> {
            self.with_controllers(|c| c.addons.load_next_page())
        }

        fn addons_install(&self, manifest_url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.addons.install_addon(manifest_url.to_owned()))
        }

        fn addons_uninstall(&self, transport_url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.addons.uninstall_addon(transport_url.to_owned()))
        }

        fn addons_upgrade(&self, transport_url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.addons.upgrade_addon(transport_url.to_owned()))
        }

        fn addons_install_all_profiles(&self, manifest_url: &str) -> Result<(), String> {
            self.with_controllers(|c| {
                c.addons.install_addon_all_profiles(manifest_url.to_owned());
            })
        }

        fn addons_uninstall_all_profiles(&self, transport_url: &str) -> Result<(), String> {
            self.with_controllers(|c| {
                c.addons
                    .uninstall_addon_all_profiles(transport_url.to_owned());
            })
        }

        fn addons_open_details(&self, transport_url: &str) -> Result<(), String> {
            self.with_controllers(|c| c.addons.open_details(transport_url))
        }

        fn addons_close_details(&self) -> Result<(), String> {
            self.with_controllers(|c| c.addons.close_details())
        }

        fn addons_configure(&self, configuration_url: &str) -> Result<(), String> {
            self.with_controllers(|_| AddonsController::configure_addon(configuration_url))
        }

        fn addons_share(&self, transport_url: &str) -> Result<(), String> {
            self.with_controllers(|_| AddonsController::share_addon(transport_url))
        }

        fn addons_share_social(&self, platform: &str, transport_url: &str) -> Result<(), String> {
            self.with_controllers(|_| AddonsController::share_social(platform, transport_url))
        }

        fn addons_search_changed(&self, query: &str) -> Result<(), String> {
            self.with_controllers(|c| c.addons.search_changed(query))
        }

        fn addons_community_filters_changed(
            &self,
            media_type: &str,
            sort: &str,
            category: &str,
            query: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.community_addons
                    .filters_changed(&c.ui, media_type, sort, category, query);
            })
        }

        fn addons_community_load_next(
            &self,
            media_type: &str,
            sort: &str,
            category: &str,
            query: &str,
            page: i32,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.community_addons
                    .load_next(&c.ui, media_type, sort, category, query, page);
            })
        }

        fn addons_community_unlock_adult(
            &self,
            pin: &str,
            media_type: &str,
            sort: &str,
            category: &str,
            query: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.community_addons
                    .unlock_adult(&c.ui, pin, media_type, sort, category, query);
            })
        }

        fn addons_community_open_directory(&self) -> Result<(), String> {
            self.with_controllers(|_| CommunityAddonsController::open_directory())
        }

        fn search_catalog_visible(&self, index: i32) -> Result<(), String> {
            self.with_controllers(|c| c.search.catalog_visible(index))
        }

        fn search_catalog_load_next_page(&self, index: i32) -> Result<(), String> {
            self.with_controllers(|c| c.search.catalog_load_next_page(index))
        }

        fn search_catalog_retry(&self, index: i32) -> Result<(), String> {
            self.with_controllers(|c| c.search.catalog_retry(index))
        }

        fn move_content_item(&self, key: &str, target_position: u32) -> Result<(), String> {
            self.with_controllers(|c| {
                c.content_settings
                    .move_item(key, usize::try_from(target_position).unwrap_or(usize::MAX));
            })
        }

        fn set_content_visibility(&self, key: &str, visible: bool) -> Result<(), String> {
            self.with_controllers(|c| c.content_settings.set_visibility(key, visible))
        }

        fn set_content_title(&self, key: &str, title: &str) -> Result<(), String> {
            self.with_controllers(|c| c.content_settings.set_title(key, title))
        }

        fn retry_content_settings_sync(&self) -> Result<(), String> {
            self.with_controllers(|c| c.content_settings.retry_sync())
        }

        fn set_content_settings_target(&self, profile_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.content_settings.set_target_profile(profile_id))
        }

        fn calendar_previous(&self) -> Result<(), String> {
            self.with_controllers(|c| c.calendar.previous())
        }

        fn calendar_next(&self) -> Result<(), String> {
            self.with_controllers(|c| c.calendar.next())
        }

        fn calendar_select_item(
            &self,
            id: &str,
            media_type: &str,
            video_id: &str,
        ) -> Result<(), String> {
            self.with_controllers(|c| {
                c.calendar
                    .select_item(id.to_owned(), media_type.to_owned(), video_id.to_owned());
            })
        }

        fn downloads_refresh(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.refresh())
        }

        fn downloads_add_selection(&self, selection_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.add_selection(selection_id))
        }

        fn downloads_add_current_player_stream(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.add_current_player_stream())
        }

        fn downloads_add_season_for_selection(&self, selection_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.add_season_for_selection(selection_id))
        }

        fn downloads_estimate_selection(&self, selection_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.estimate_selection(selection_id.to_owned()))
        }

        fn downloads_pause(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.pause(id.to_owned()))
        }

        fn downloads_resume(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.resume(id.to_owned()))
        }

        fn downloads_remove(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.remove(id.to_owned()))
        }

        fn downloads_remove_many(&self, ids: Vec<String>) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.remove_many(ids))
        }

        fn downloads_pause_all(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.pause_all_active())
        }

        fn downloads_resume_all(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.resume_all_paused())
        }

        fn downloads_retry_missing_assets(&self, id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.retry_missing_assets(id.to_owned()))
        }

        fn downloads_play(&self, download_id: &str) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.play_download(download_id))
        }

        fn downloads_switch_to_local_server(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.switch_to_local_server())
        }

        fn downloads_active_count(&self) -> u32 {
            self.with_controllers(|c| c.downloads.active_transfer_count_blocking())
                .unwrap_or(0)
        }

        fn downloads_notify_player_buffering(&self, buffering: bool) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.notify_player_buffering(buffering))
        }

        fn downloads_notify_system_sleep(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.notify_system_sleep())
        }

        fn downloads_notify_system_wake(&self) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.notify_system_wake())
        }

        fn downloads_set_online(&self, online: bool) -> Result<(), String> {
            self.with_controllers(|c| c.downloads.set_online(online))
        }
    }

    /// Whether Qt's bundled image plugins can decode `bytes` directly.
    ///
    /// JPEG, PNG, GIF, BMP, and TIFF are covered by the standard plugins;
    /// WebP additionally requires the `qwebp` plugin to be installed.
    fn qt_can_decode_bytes(bytes: &[u8], qt_supports_webp: bool) -> bool {
        if client_core::image_cache::is_webp_bytes(bytes) {
            return qt_supports_webp;
        }
        if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'] {
            return true; // PNG
        }
        if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
            return true; // JPEG
        }
        if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
            return true; // GIF
        }
        if bytes.len() >= 2 && &bytes[..2] == b"BM" {
            return true; // BMP
        }
        if bytes.len() >= 4 && (&bytes[..4] == b"II\x2A\x00" || &bytes[..4] == b"MM\x00\x2A") {
            return true; // TIFF
        }
        false
    }

    /// Removes the in-flight entry for `request_id` only when it still
    /// belongs to the finishing task identified by `own`. A fetch that
    /// reused the request id after this task was superseded keeps its
    /// entry (and thus its cancellability) when the stale task's cleanup
    /// runs late. Returns whether an entry was removed.
    fn remove_image_task_if_current(
        tasks: &mut HashMap<u64, AbortHandle>,
        request_id: u64,
        own: &AbortHandle,
    ) -> bool {
        if tasks
            .get(&request_id)
            .is_some_and(|current| current.id() == own.id())
        {
            tasks.remove(&request_id);
            true
        } else {
            false
        }
    }

    /// Fetches compressed bytes for `url` and shapes the FFI result: raw
    /// encoded bytes when Qt can decode them natively, otherwise RGBA
    /// decoded (bounded) on a blocking thread via the Rust `image` crate.
    async fn fetch_image_result(
        request_id: u64,
        url: String,
        max_width: u32,
        max_height: u32,
        qt_supports_webp: bool,
        downloads: Option<DownloadsController>,
    ) -> ffi::ImageResultData {
        let failure = |error: String| ffi::ImageResultData {
            request_id,
            ok: false,
            encoded: false,
            width: 0,
            height: 0,
            data: Vec::new(),
            error,
        };
        let is_local_download =
            client_core::models::downloads::parse_local_download_image_url(&url).is_some();
        let bytes = if let Some((download_id, asset_key)) =
            client_core::models::downloads::parse_local_download_image_url(&url)
        {
            let Some(downloads) = downloads else {
                return failure("session is not active".to_owned());
            };
            match downloads
                .read_local_image_bytes(download_id, asset_key)
                .await
            {
                Ok(bytes) => bytes.into(),
                Err(error) => return failure(error),
            }
        } else {
            match client_core::image_cache::request_image_bytes_async(url.clone()).await {
                Ok(bytes) => bytes,
                Err(error) => return failure(error),
            }
        };
        if qt_can_decode_bytes(&bytes, qt_supports_webp) {
            return ffi::ImageResultData {
                request_id,
                ok: true,
                encoded: true,
                width: 0,
                height: 0,
                data: bytes.to_vec(),
                error: String::new(),
            };
        }
        // Bounded by client-core's shared decode semaphore, with the
        // permit held inside the blocking closure so an aborted request
        // cannot free the slot while its decode is still running.
        match client_core::image_cache::decode_bytes_to_rgba_async(bytes, max_width, max_height)
            .await
        {
            Ok(image) => ffi::ImageResultData {
                request_id,
                ok: true,
                encoded: false,
                width: image.width,
                height: image.height,
                data: image.pixels.to_vec(),
                error: String::new(),
            },
            Err(error) => {
                // The decoder rejected bytes the fetch layer admitted to
                // the shared caches; do not keep serving them.
                if !is_local_download {
                    client_core::image_cache::invalidate_cached_image_bytes(&url);
                }
                failure(error)
            }
        }
    }

    impl Drop for SessionHandle {
        fn drop(&mut self) {
            self.abort_image_tasks();
            if self.startup_task.is_some() {
                let _ = self.shutdown_inner();
            }
        }
    }

    /// [`UiSink`] implementation forwarding `client-core` events up to Qt C++.
    #[derive(Clone)]
    pub(super) struct QtUiSink {
        // Receives the event by value so the dispatch/convert stage can
        // move each view's strings into the FFI structs instead of
        // cloning every field of every card on every sync.
        on_event: Arc<dyn Fn(UiEvent) + Send + Sync>,
        on_quit: Arc<dyn Fn() + Send + Sync>,
    }

    impl QtUiSink {
        pub(super) fn new(
            on_event: impl Fn(UiEvent) + Send + Sync + 'static,
            on_quit: impl Fn() + Send + Sync + 'static,
        ) -> Self {
            Self {
                on_event: Arc::new(on_event),
                on_quit: Arc::new(on_quit),
            }
        }
    }

    impl UiSink for QtUiSink {
        fn send(&self, event: UiEvent) {
            (self.on_event)(event);
        }

        fn quit(&self) {
            (self.on_quit)();
        }
    }

    fn build_tokio_runtime() -> Result<Runtime, String> {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("stremio-qt-tokio")
            .build()
            .map_err(|error| format!("failed to start Tokio runtime: {error}"))
    }

    fn dispatch_session_started(receiver: usize, result: Result<(), &str>) {
        #[cfg(not(test))]
        match result {
            Ok(()) => ffi::on_session_started(receiver, true, ""),
            Err(error) => ffi::on_session_started(receiver, false, error),
        }
        #[cfg(test)]
        let _ = (receiver, result);
    }

    fn dispatch_ui_quit(receiver: usize) {
        #[cfg(not(test))]
        ffi::on_ui_quit(receiver);
        #[cfg(test)]
        let _ = receiver;
    }

    pub(super) fn bridge_info() -> ffi::BridgeInfo {
        ffi::BridgeInfo {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            target: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            greeting: "Connected to Rust via CXX".to_owned(),
        }
    }

    pub(super) fn run_crash_reporter_from_args() -> Result<bool, String> {
        client_core::crash_handler::run_helper_from_args(None).map_err(|error| error.to_string())
    }

    pub(super) fn community_addons_revision_is_current(revision: u64) -> bool {
        client_core::community_addons::is_revision_current(revision)
    }

    pub(super) fn ping(message: &str) -> String {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            "Rust pong (empty message)".to_owned()
        } else {
            format!("Rust pong: {trimmed}")
        }
    }

    enum LoggerState {
        Uninitialized,
        Active {
            _guards: Box<client_core::logger::LoggerGuards>,
        },
        Finalized,
    }

    static LOGGER_GUARDS: Mutex<LoggerState> = Mutex::new(LoggerState::Uninitialized);

    /// Outcome of the pre-logging single-instance arbitration. A primary
    /// result owns the Tokio runtime running its command listener, so
    /// both halves must survive until `start_session` takes them over.
    enum EarlyInstance {
        Primary(Runtime, PrimaryInstance),
        Forwarded,
    }

    static EARLY_INSTANCE: Mutex<Option<EarlyInstance>> = Mutex::new(None);

    pub(super) fn acquire_instance_early() -> Result<bool, String> {
        let cell = &EARLY_INSTANCE;
        let mut stored = cell
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = &*stored {
            return Ok(matches!(existing, EarlyInstance::Forwarded));
        }
        let runtime = build_tokio_runtime()?;
        match runtime.block_on(single_instance::acquire(std::env::args_os())) {
            Ok(InstanceStartup::Primary(instance)) => {
                *stored = Some(EarlyInstance::Primary(runtime, instance));
                Ok(false)
            }
            Ok(InstanceStartup::Forwarded) => {
                runtime.shutdown_timeout(Duration::from_secs(2));
                *stored = Some(EarlyInstance::Forwarded);
                Ok(true)
            }
            Err(error) => {
                runtime.shutdown_timeout(Duration::from_secs(2));
                Err(format!("failed to acquire single instance: {error}"))
            }
        }
    }

    /// Take the stored early arbitration result, if `acquire_instance_early`
    /// ran. `None` means no early call happened and the caller should
    /// acquire now (the historical `start_session`-only path).
    fn take_early_instance() -> Option<EarlyInstance> {
        EARLY_INSTANCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    fn retain_logger_guards(paths: &client_core::paths::AppPaths) -> Result<(), String> {
        let guards = &LOGGER_GUARDS;
        let mut guards = guards
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !matches!(*guards, LoggerState::Uninitialized) {
            return Ok(());
        }

        let profile = client_core::performance::ProfileConfig::from_args(std::env::args_os());
        match client_core::logger::init_logger(&profile, paths) {
            Ok(logger_guards) => {
                *guards = LoggerState::Active {
                    _guards: Box::new(logger_guards),
                };
                Ok(())
            }
            Err(error) => {
                #[expect(
                    clippy::print_stderr,
                    reason = "Fallback when logger initialization itself fails"
                )]
                {
                    eprintln!("failed to initialize logger: {error}");
                }
                Err(error.to_string())
            }
        }
    }

    fn logger_is_active() -> bool {
        matches!(
            *LOGGER_GUARDS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            LoggerState::Active { .. }
        )
    }

    fn write_fatal_qt_message_sync(category: &str, message: &str) {
        let guards = LOGGER_GUARDS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let LoggerState::Active { _guards: active } = &*guards {
            active.append_emergency_log_line(&format!("FATAL qt[{category}]: {message}"));
        }
    }

    pub(super) fn finalize_logger_guards() {
        let guards = &LOGGER_GUARDS;
        let mut guards = guards
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = std::mem::replace(&mut *guards, LoggerState::Finalized);
        drop(previous);
    }

    pub(super) fn init_logging_early() -> Result<(), String> {
        let app_paths = paths::initialize().map_err(|error| error.to_string())?;
        retain_logger_guards(app_paths)
    }

    pub(super) fn log_level() -> String {
        let guards = &LOGGER_GUARDS;
        let guards = guards
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*guards {
            LoggerState::Active { _guards: guards } => guards.log_spec(),
            _ => "info".to_owned(),
        }
    }

    pub(super) fn set_log_level(spec: &str) -> Result<(), String> {
        let guards = &LOGGER_GUARDS;
        let guards = guards
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*guards {
            LoggerState::Active { _guards: guards } => guards.set_log_level(spec),
            LoggerState::Uninitialized => Err("logger is not initialized".to_owned()),
            LoggerState::Finalized => Err("logger has been finalized".to_owned()),
        }
    }

    /// Basename of a local path token (query/fragment dropped), for the
    /// shared `path_for_log` policy applied inside Qt-originated text.
    fn qt_path_basename(path: &str) -> String {
        let without_query = path.split(['?', '#']).next().unwrap_or(path);
        let windows = without_query.len() >= 3
            && without_query.as_bytes()[1] == b':'
            && (without_query.as_bytes()[2] == b'/' || without_query.as_bytes()[2] == b'\\');
        if windows {
            without_query
                .split(['/', '\\'])
                .rfind(|part| !part.is_empty())
                .unwrap_or("<path>")
                .to_owned()
        } else {
            std::path::Path::new(without_query).file_name().map_or_else(
                || "<path>".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
        }
    }

    fn sanitize_qt_token(token: &str) -> String {
        let prefix_len = token.len()
            - token
                .trim_start_matches(['"', '\'', '(', '[', '{', '<'])
                .len();
        let suffix_len = token[prefix_len..].len()
            - token[prefix_len..]
                .trim_end_matches(['"', '\'', ')', ']', '}', '>', ',', ';'])
                .len();
        let (prefix, core, suffix) = (
            &token[..prefix_len],
            &token[prefix_len..token.len() - suffix_len],
            &token[token.len() - suffix_len..],
        );
        // URL check comes first: a query `?token=...` must not be
        // mistaken for a `key=value` token. The scheme-start scan in
        // the URL branch preserves a `key=` prefix when one precedes it.
        let redacted = if let Some(scheme_end) = core.find("://") {
            // URLs collapse to the shared origin-only policy: userinfo,
            // path segments (addon keys / b64 payloads) and queries go.
            let scheme_start = core[..scheme_end]
                .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')))
                .map_or(0, |idx| idx + 1);
            format!(
                "{}{}",
                &core[..scheme_start],
                core_env::sanitized_url_for_log(&core[scheme_start..])
            )
        } else if let Some((head, rest)) = core
            .split_once('=')
            .filter(|(head, _)| !head.contains(['/', '?', ':', '\\']))
        {
            if rest.starts_with('/') || rest.starts_with('\\') {
                format!("{head}={}", sanitize_qt_token(rest))
            } else {
                core.to_owned()
            }
        } else if core.starts_with('/')
            || core.starts_with('\\')
            || core.starts_with("~/")
            || (core.len() >= 3
                && core.as_bytes()[1] == b':'
                && (core.as_bytes()[2] == b'/' || core.as_bytes()[2] == b'\\'))
        {
            qt_path_basename(core)
        } else if let Some(idx) = core.find(":/") {
            // `label:/absolute/path` prose embeddings.
            format!("{}:{}", &core[..idx], qt_path_basename(&core[idx + 1..]))
        } else if core.contains('/') && core.contains('?') {
            // Relative path with a query: the query is where tokens live.
            core.split('?').next().unwrap_or(core).to_owned()
        } else {
            core.to_owned()
        };
        format!("{prefix}{redacted}{suffix}")
    }

    /// Sanitize a Qt-originated message with the shared log policy before
    /// it enters the shared log: URLs become origin-only (no queries,
    /// credentials or key-bearing paths), and full local paths become
    /// basenames, including paths the HOME substitution never covered.
    fn sanitize_qt_message(message: &str) -> String {
        message
            .split_whitespace()
            .map(sanitize_qt_token)
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn sanitize_qt_category(category: &str) -> String {
        let cleaned: String = category
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '-'))
            .take(80)
            .collect();
        if cleaned.is_empty() {
            "qt".to_owned()
        } else {
            cleaned
        }
    }

    pub(super) fn log_from_qt(level: i32, category: &str, message: &str) {
        let target = sanitize_qt_category(category);
        let message = sanitize_qt_message(message);
        if !logger_is_active() {
            // No subscriber owns this process (logger failed to init or
            // was finalized): forwarding to tracing would silently drop
            // the record, so keep the stderr fallback.
            #[expect(
                clippy::print_stderr,
                reason = "Fallback when the shared logger is unavailable"
            )]
            {
                eprintln!("[qt:{target}] {message}");
            }
            return;
        }
        // Qt 6 QtMsgType discriminants are NOT declaration order across
        // versions: QtInfoMsg sits after QtFatalMsg (`QT6_ONLY`), giving
        // 0 debug, 1 warning, 2 critical, 3 fatal, 4 info. QtSystemMsg
        // is a deprecated alias of critical where it exists at all.
        let is_fatal = level == 3;
        if is_fatal {
            // The C++ handler aborts immediately after this call
            // returns; land the fatal record synchronously first.
            write_fatal_qt_message_sync(&target, &message);
        }
        // Emit under the Rust tracing target matching the Qt category
        // (`stremio.bridge` -> `stremio::bridge`) so category-specific
        // STREMIO_LOG directives actually filter forwarded events.
        // tracing callsites need literal targets, hence one arm per
        // known category. Categories without a known target keep this
        // module's target and fall under the global threshold.
        macro_rules! qt_event {
            ($target:literal, $level:ident) => {
                tracing::$level!(target: $target, qt_category = %target, qt_message = %message, "qt log")
            };
        }
        match target.as_str() {
            "stremio.bridge" => match level {
                0 => qt_event!("stremio::bridge", debug),
                4 => qt_event!("stremio::bridge", info),
                2 | 3 => qt_event!("stremio::bridge", error),
                _ => qt_event!("stremio::bridge", warn),
            },
            "stremio.main" => match level {
                0 => qt_event!("stremio::main", debug),
                4 => qt_event!("stremio::main", info),
                2 | 3 => qt_event!("stremio::main", error),
                _ => qt_event!("stremio::main", warn),
            },
            "stremio" => match level {
                0 => qt_event!("stremio", debug),
                4 => qt_event!("stremio", info),
                2 | 3 => qt_event!("stremio", error),
                _ => qt_event!("stremio", warn),
            },
            _ => match level {
                0 => tracing::debug!(qt_category = %target, qt_message = %message, "qt log"),
                4 => tracing::info!(qt_category = %target, qt_message = %message, "qt log"),
                2 | 3 => tracing::error!(qt_category = %target, qt_message = %message, "qt log"),
                _ => tracing::warn!(qt_category = %target, qt_message = %message, "qt log"),
            },
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Session startup: instance arbitration, logger retention, and controller wiring share one flow"
    )]
    pub(super) fn start_session(receiver: usize) -> Result<Box<SessionHandle>, String> {
        // Reuse the pre-logging arbitration when it ran: this process is
        // already the primary (its listener is bound), and acquiring
        // again would forward to itself. Without an early call, acquire
        // here exactly as before.
        let (runtime, primary) = match take_early_instance() {
            Some(EarlyInstance::Primary(runtime, instance)) => (runtime, instance),
            Some(EarlyInstance::Forwarded) => {
                dispatch_ui_quit(receiver);
                return Ok(Box::new(SessionHandle {
                    runtime: None,
                    startup_task: None,
                    ui_state: None,
                    controllers: Arc::new(Mutex::new(None)),
                    image_tasks: Arc::new(Mutex::new(HashMap::new())),
                }));
            }
            None => {
                let runtime = build_tokio_runtime()?;
                let instance = match runtime.block_on(single_instance::acquire(std::env::args_os()))
                {
                    Ok(InstanceStartup::Primary(instance)) => instance,
                    Ok(InstanceStartup::Forwarded) => {
                        runtime.shutdown_timeout(Duration::from_secs(2));
                        dispatch_ui_quit(receiver);
                        return Ok(Box::new(SessionHandle {
                            runtime: None,
                            startup_task: None,
                            ui_state: None,
                            controllers: Arc::new(Mutex::new(None)),
                            image_tasks: Arc::new(Mutex::new(HashMap::new())),
                        }));
                    }
                    Err(error) => {
                        runtime.shutdown_timeout(Duration::from_secs(2));
                        return Err(format!("failed to acquire single instance: {error}"));
                    }
                };
                (runtime, instance)
            }
        };
        let PrimaryInstance {
            initial_command,
            commands,
            ..
        } = primary;

        let app_paths = match paths::initialize() {
            Ok(paths) => paths,
            Err(error) => {
                runtime.shutdown_timeout(Duration::from_secs(2));
                return Err(format!("failed to initialize paths: {error}"));
            }
        };
        if let Err(error) = retain_logger_guards(app_paths) {
            #[expect(
                clippy::print_stderr,
                reason = "Logger unavailable; the session runs on the stderr fallback"
            )]
            {
                eprintln!("failed to initialize logger: {error}");
            }
        }

        let navigation = NavigationController::new(0);
        let ui_state = Arc::new(AppUiState::default());
        let handle_ui_state = Arc::clone(&ui_state);
        let controllers = Arc::new(Mutex::new(None));

        let ui = UiHandle::new(QtUiSink::new(
            {
                let ui_state = Arc::clone(&ui_state);
                let controllers = Arc::downgrade(&controllers);
                move |event| {
                    dispatch_ui_event(receiver, &ui_state, &controllers, event);
                }
            },
            move || dispatch_ui_quit(receiver),
        ));
        ui.emit(UiEvent::Loading(true));

        let runtime_handle = runtime.handle().clone();
        let controllers_for_startup = Arc::clone(&controllers);
        let controllers_for_media = Arc::downgrade(&controllers);
        let startup_task = runtime.spawn(async move {
            let media_session = Arc::new(MediaSession::new(Box::new(move |event| {
                let Some(controllers_arc) = controllers_for_media.upgrade() else {
                    return;
                };
                let player = controllers_arc
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref()
                    .map(|active| active.player.clone());
                if let Some(player) = player {
                    player.handle_media_control_event(&event);
                }
            })));

            match AppSession::start(SessionStartOptions {
                ui,
                navigation,
                ui_state,
                initial_command,
                commands,
                media_session,
            })
            .await
            {
                Ok(session) => {
                    let active = Arc::new(ActiveControllers::from_session(&session, runtime_handle));
                    *controllers_for_startup
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(Arc::clone(&active));
                    dispatch_initial_state(receiver, &active);
                    dispatch_session_started(receiver, Ok(()));
                    Ok(session)
                }
                Err(error) => {
                    // The splash screen tells the user to check the log
                    // file, so the full cause chain must land there: the
                    // UI only ever shows a sanitized summary.
                    tracing::error!(error = %format!("{error:#}"), "application session startup failed");
                    let mut message = format!("{error:#}");
                    if let Err(checkpoint_error) = client_core::db::close_and_checkpoint_db().await
                    {
                        message = format!(
                            "{message} (database WAL checkpoint failed: {checkpoint_error})"
                        );
                    }
                    client_core::app_session::clear_runtime_handle();
                    dispatch_session_started(receiver, Err(&message));
                    Err(message)
                }
            }
        });

        Ok(Box::new(SessionHandle {
            runtime: Some(runtime),
            startup_task: Some(startup_task),
            ui_state: Some(handle_ui_state),
            controllers,
            image_tasks: Arc::new(Mutex::new(HashMap::new())),
        }))
    }

    #[expect(
        clippy::boxed_local,
        reason = "The CXX interface transfers the session handle as a Box"
    )]
    pub(super) fn shutdown_session(mut handle: Box<SessionHandle>) -> Result<(), String> {
        handle.shutdown_inner()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn qt_messages_are_sanitized_before_entering_the_shared_log() {
            let sanitized = sanitize_qt_message(
                "failed https://addons.example/KEY/manifest.json?token=sekrit at /x",
            );
            assert!(!sanitized.contains("sekrit"), "{sanitized}");
            assert!(!sanitized.contains("token="), "{sanitized}");
            assert!(!sanitized.contains("KEY"), "{sanitized}");
            assert!(sanitized.contains("https://addons.example"), "{sanitized}");

            let sanitized = sanitize_qt_message(
                "https://user:pw@addons.example/KEY/manifest.json?token=sekrit \
                 /home/alice/Movies/Film.mkv /var/lib/private/secret.mkv \
                 C:\\Users\\alice\\secret.mkv image://stremio/b64/QUJDZA==?sig=sekrit",
            );
            assert!(!sanitized.contains("sekrit"), "{sanitized}");
            assert!(!sanitized.contains("pw"), "{sanitized}");
            assert!(!sanitized.contains("KEY"), "{sanitized}");
            assert!(!sanitized.contains("/home/alice"), "{sanitized}");
            assert!(!sanitized.contains("/var/lib"), "{sanitized}");
            assert!(!sanitized.contains("Users\\alice"), "{sanitized}");
            assert!(!sanitized.contains("QUJDZA"), "{sanitized}");
            assert!(sanitized.contains("Film.mkv"), "{sanitized}");
            assert!(sanitized.contains("secret.mkv"), "{sanitized}");
            assert_eq!(sanitize_qt_category("stremio.bridge"), "stremio.bridge");
            assert_eq!(sanitize_qt_category(""), "qt");
            assert_eq!(sanitize_qt_category("bad\ncategory!"), "badcategory");
        }

        #[test]
        fn qt_can_decode_bytes_matches_plugin_coverage() {
            // WebP is only decodable by Qt when the qwebp plugin is present.
            let webp = [b'R', b'I', b'F', b'F', 0, 0, 0, 0, b'W', b'E', b'B', b'P'];
            assert!(qt_can_decode_bytes(&webp, true));
            assert!(!qt_can_decode_bytes(&webp, false));

            // Standard plugin formats are always handed to Qt encoded.
            assert!(qt_can_decode_bytes(
                &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'],
                false
            ));
            assert!(qt_can_decode_bytes(&[0xFF, 0xD8, 0xFF, 0xE0], false));
            assert!(qt_can_decode_bytes(b"GIF89a", false));
            assert!(qt_can_decode_bytes(b"BM....", false));
            assert!(qt_can_decode_bytes(b"II\x2A\x00", false));
            assert!(qt_can_decode_bytes(b"MM\x00\x2A", false));

            // Unknown payloads fall back to the Rust decoder.
            assert!(!qt_can_decode_bytes(b"not an image", true));
            assert!(!qt_can_decode_bytes(&[], true));
        }

        #[test]
        fn qt_can_decode_bytes_rejects_truncated_headers() {
            // Truncated magics must not be handed to Qt as if decodable:
            // they fall back to the Rust decoder, which fails cleanly.
            assert!(!qt_can_decode_bytes(&[0x89, b'P', b'N'], false));
            assert!(!qt_can_decode_bytes(&[0xFF, 0xD8], false));
            assert!(!qt_can_decode_bytes(b"GIF89", false));
            assert!(!qt_can_decode_bytes(b"B", false));
            assert!(!qt_can_decode_bytes(b"RIFF\x00\x00\x00\x00WEB", true));
            assert!(!qt_can_decode_bytes(b"II\x2A", false));
        }

        #[test]
        fn image_task_cleanup_only_removes_its_own_entry() {
            let runtime = build_tokio_runtime().expect("runtime");
            let (current, stale) = runtime.block_on(async {
                let current = tokio::spawn(std::future::pending::<()>()).abort_handle();
                let stale = tokio::spawn(std::future::pending::<()>()).abort_handle();
                (current, stale)
            });

            let mut tasks: HashMap<u64, AbortHandle> = HashMap::new();
            tasks.insert(7, current.clone());

            // The superseded fetch finishing late with the same request
            // id must not evict the live fetch's entry: cancel_image
            // would lose its handle.
            assert!(!remove_image_task_if_current(&mut tasks, 7, &stale));
            assert!(tasks.contains_key(&7));

            // The owning fetch's own cleanup removes exactly its entry.
            assert!(remove_image_task_if_current(&mut tasks, 7, &current));
            assert!(tasks.is_empty());

            // Cleanup for an unknown id (already cancelled or replaced)
            // is a no-op, not a panic.
            assert!(!remove_image_task_if_current(&mut tasks, 7, &current));
            assert!(!remove_image_task_if_current(&mut tasks, 99, &stale));
        }
    }
}

pub use bridge_impl::ffi::BridgeInfo;
