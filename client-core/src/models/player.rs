use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Instant,
};

use chrono::{DateTime, Utc};
use core_env::DesktopEnv;
use stremio_core::{
    constants::CREDITS_THRESHOLD_COEF,
    models::{
        common::Loadable,
        player::{Player, Selected},
    },
    runtime::{
        Runtime, RuntimeAction,
        msg::{Action, ActionLoad, ActionPlayer, ActionStreamingServer},
    },
    types::{
        player::{IntroOutro, VideoParams},
        profile::Settings as ProfileSettings,
        resource::{MetaItem, SeriesInfo, StreamSource, Subtitles},
        streaming_server::StatisticsRequest,
        streams::ConvertedStreamSource,
    },
};
use url::Url;

use crate::{
    app_model::{AppModel, AppModelField},
    config,
    media_session::{MediaControlEvent, MediaSession, PlaybackStatus, SeekDirection},
    navigation::{NavigationController, NavigationIntent},
    player_features::{self, SleepMode},
    secure_settings,
    theintrodb::{self, TidbSegment},
    ui::{
        EpisodeItemView, PlayerEpisodeSelectorView, PlayerHttpHeaderView, PlayerLoadMediaView,
        PlayerMediaCommand, PlayerOpeningView, PlayerSkipSegmentView, PlayerSubtitleStyleView,
        PlayerSubtitleView, UiEvent, UiHandle,
    },
};

const DEVICE_NAME: &str = "desktop";
const PROGRESS_REPORT_INTERVAL_MS: u64 = 1_000;
const TIDB_MIN_DURATION_SECS: i64 = 10;
const DEFAULT_MEDIA_SEEK_SECS: f64 = 10.0;

/// Resolved media URL and sanitized direct request headers ready for `libmpv`.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedStream {
    pub url: String,
    pub http_headers: Vec<PlayerHttpHeaderView>,
    pub is_local: bool,
}

impl std::fmt::Debug for ResolvedStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedStream")
            .field("url", &core_env::sanitized_url_for_log(&self.url))
            .field("http_header_count", &self.http_headers.len())
            .field("is_local", &self.is_local)
            .finish()
    }
}

/// Errors produced when a selected stream cannot be launched in the built-in player.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamResolveError {
    message: String,
}

impl StreamResolveError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for StreamResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StreamResolveError {}

fn statistics_request_for_selected(selected: &Selected) -> Option<StatisticsRequest> {
    match &selected.stream.source {
        StreamSource::Torrent {
            info_hash,
            file_idx,
            ..
        } => Some(StatisticsRequest {
            info_hash: hex::encode(info_hash),
            file_idx: *file_idx,
        }),
        _ => None,
    }
}

const NON_PUBLIC_IPV4_NETWORKS: [([u8; 4], u8); 15] = [
    ([0, 0, 0, 0], 8),
    ([10, 0, 0, 0], 8),
    ([100, 64, 0, 0], 10),
    ([127, 0, 0, 0], 8),
    ([169, 254, 0, 0], 16),
    ([172, 16, 0, 0], 12),
    ([192, 0, 0, 0], 24),
    ([192, 0, 2, 0], 24),
    ([192, 88, 99, 0], 24),
    ([192, 168, 0, 0], 16),
    ([198, 18, 0, 0], 15),
    ([198, 51, 100, 0], 24),
    ([203, 0, 113, 0], 24),
    ([224, 0, 0, 0], 4),
    ([240, 0, 0, 0], 4),
];

fn ipv4_in_network(ip: std::net::Ipv4Addr, network: [u8; 4], prefix: u8) -> bool {
    let mask = u32::MAX << (32 - u32::from(prefix));
    (u32::from_be_bytes(ip.octets()) & mask) == (u32::from_be_bytes(network) & mask)
}

fn is_non_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || NON_PUBLIC_IPV4_NETWORKS
            .iter()
            .any(|&(network, prefix)| ipv4_in_network(ip, network, prefix))
}

fn is_non_public_ipv6(ip: std::net::Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(v4);
    }
    let segments = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xff00) == 0xff00
        || (segments[0] == 0x2001 && segments[1] == 0x0db8)
}

fn is_non_public_host(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => is_non_public_ipv4(ip),
        Some(url::Host::Ipv6(ip)) => is_non_public_ipv6(ip),
        Some(url::Host::Domain(domain)) => {
            domain.eq_ignore_ascii_case("localhost")
                || domain.to_ascii_lowercase().ends_with(".localhost")
        }
        None => true,
    }
}

fn is_allowed_addon_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|h| !h.is_empty())
        && !is_non_public_host(url)
}

/// Resolves the selected stream into a playable URL and request headers.
/// Direct HTTP(S)/Debrid streams bypass `/proxy/` so `libmpv` keeps native HTTP/2 and
/// HTTP/3 transport and `proxyStreamsEnabled` can remain disabled by default; any
/// `behavior_hints.proxy_headers.request` headers are passed directly to `libmpv`.
/// Torrents, archives, FTP(S), NZB, and `YouTube` sources resolve through the embedded
/// streaming server via `stremio-core`.
///
/// # Errors
///
/// Returns [`StreamResolveError`] when the stream source is unsupported (external
/// browser/player links, bare magnet URIs, or empty sources) or requires a running
/// streaming server that is unavailable.
pub fn resolve_stream(
    selected: &Selected,
    streaming_server_url: Option<&Url>,
) -> Result<ResolvedStream, StreamResolveError> {
    resolve_stream_with_local(selected, streaming_server_url, None)
}

/// Like [`resolve_stream`], but additionally permits the exact verified local
/// offline download URL matching `local_ctx` without relaxing public-host rules
/// for addon or imported deep-link streams.
///
/// # Errors
///
/// Returns [`StreamResolveError`] when the source is unsupported or disallowed.
pub fn resolve_stream_with_local(
    selected: &Selected,
    streaming_server_url: Option<&Url>,
    local_ctx: Option<&crate::models::downloads::VerifiedLocalPlayback>,
) -> Result<ResolvedStream, StreamResolveError> {
    match &selected.stream.source {
        StreamSource::Url { url } if local_ctx.is_some_and(|ctx| ctx.matches_media_url(url)) => {
            Ok(ResolvedStream {
                url: url.to_string(),
                http_headers: Vec::new(),
                is_local: true,
            })
        }
        StreamSource::Url { url } if url.scheme() == "magnet" => Err(StreamResolveError::new(
            "Bare magnet links cannot be streamed without an info hash.",
        )),
        StreamSource::Url { url } if matches!(url.scheme(), "ftp" | "ftps") => {
            convert_via_server(selected, streaming_server_url)
        }
        StreamSource::Url { url } if !is_allowed_addon_url(url) => Err(StreamResolveError::new(
            "This stream URL scheme is not allowed in the built-in player.",
        )),
        StreamSource::Url { url } => {
            let http_headers = if url.scheme() == "https" {
                extract_request_headers(
                    selected
                        .stream
                        .behavior_hints
                        .proxy_headers
                        .as_ref()
                        .map(|headers| &headers.request),
                )
            } else {
                Vec::new()
            };
            Ok(ResolvedStream {
                url: url.to_string(),
                http_headers,
                is_local: false,
            })
        }
        StreamSource::Torrent { .. }
        | StreamSource::Rar { .. }
        | StreamSource::Zip { .. }
        | StreamSource::Zip7 { .. }
        | StreamSource::Tgz { .. }
        | StreamSource::Tar { .. }
        | StreamSource::Nzb { .. }
        | StreamSource::YouTube { .. } => convert_via_server(selected, streaming_server_url),
        StreamSource::External { .. } => Err(StreamResolveError::new(
            "This stream opens in an external app or browser and cannot play in the built-in player.",
        )),
        StreamSource::PlayerFrame { .. } => Err(StreamResolveError::new(
            "Embedded web frame streams are not supported by the built-in player.",
        )),
        StreamSource::None => Err(StreamResolveError::new(
            "This stream has no playable media source.",
        )),
    }
}

fn convert_via_server(
    selected: &Selected,
    streaming_server_url: Option<&Url>,
) -> Result<ResolvedStream, StreamResolveError> {
    let server_url = streaming_server_url.ok_or_else(|| {
        StreamResolveError::new(
            "The local streaming server is not ready yet. Try again in a moment.",
        )
    })?;
    let converted = selected
        .stream
        .convert(Some(server_url))
        .map_err(|error| StreamResolveError::new(error.message()))?;
    let url = match converted.source {
        ConvertedStreamSource::Url { url }
        | ConvertedStreamSource::Torrent { url, .. }
        | ConvertedStreamSource::YouTube { url, .. } => url,
        ConvertedStreamSource::External { .. } => {
            return Err(StreamResolveError::new(
                "This stream opens externally and cannot play in the built-in player.",
            ));
        }
        ConvertedStreamSource::PlayerFrame { .. } => {
            return Err(StreamResolveError::new(
                "Embedded web frame streams are not supported by the built-in player.",
            ));
        }
    };
    Ok(ResolvedStream {
        url: url.to_string(),
        http_headers: Vec::new(),
        is_local: false,
    })
}

fn extract_request_headers(
    headers: Option<&std::collections::HashMap<String, String>>,
) -> Vec<PlayerHttpHeaderView> {
    let Some(headers) = headers else {
        return Vec::new();
    };
    let mut entries: Vec<PlayerHttpHeaderView> = headers
        .iter()
        .filter_map(|(name, value)| {
            let clean_name = name.trim();
            let clean_value = value.trim();
            if clean_name.is_empty()
                || clean_name.contains(['\r', '\n', ':'])
                || clean_value.contains(['\r', '\n'])
            {
                tracing::warn!(
                    header = %clean_name,
                    "dropped invalid HTTP request header from stream behavior hints"
                );
                return None;
            }
            Some(PlayerHttpHeaderView {
                name: clean_name.to_owned(),
                value: clean_value.to_owned(),
            })
        })
        .collect();
    entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    entries
}

/// Converts seconds to clamped non-negative milliseconds for `stremio-core` player actions.
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "finite non-negative seconds clamped below u64::MAX convert losslessly to millisecond counters"
)]
pub fn secs_to_millis(seconds: f64) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    let millis = (seconds * 1_000.0).round();
    if millis >= u64::MAX as f64 {
        u64::MAX
    } else {
        millis as u64
    }
}

/// Returns the resume start offset in seconds for `selected`, if the active library
/// item points at the same video and has not crossed the credits threshold.
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "seek offset precision in seconds is well within f64 mantissa range"
)]
pub fn resolve_resume_offset_secs(player: &Player, selected: &Selected) -> f64 {
    let Some(video_id) = selected
        .stream_request
        .as_ref()
        .map(|req| req.path.id.as_str())
    else {
        return 0.0;
    };
    let Some(library_item) = player.library_item.as_ref() else {
        return 0.0;
    };
    if library_item.is_live() || library_item.state.video_id.as_deref() != Some(video_id) {
        return 0.0;
    }
    let offset_ms = library_item.state.time_offset;
    let duration_ms = library_item.state.duration;
    if offset_ms == 0 {
        return 0.0;
    }
    if duration_ms > 0 && (offset_ms as f64) > (duration_ms as f64) * CREDITS_THRESHOLD_COEF {
        return 0.0;
    }
    offset_ms as f64 / 1_000.0
}

/// Collects and deduplicates external subtitles from the selected stream and loaded
/// subtitle addons.
#[must_use]
pub fn collect_subtitles(player: &Player) -> Vec<PlayerSubtitleView> {
    collect_subtitles_with_local(player, None)
}

/// Like [`collect_subtitles`], but additionally admits verified finished local
/// subtitle assets matching `local_ctx` with `is_local: true`.
#[must_use]
pub fn collect_subtitles_with_local(
    player: &Player,
    local_ctx: Option<&crate::models::downloads::VerifiedLocalPlayback>,
) -> Vec<PlayerSubtitleView> {
    let mut seen_urls = HashSet::new();
    let mut out = Vec::new();
    let mut push_sub = |sub: &Subtitles, idx: usize| {
        let is_local = local_ctx.is_some_and(|ctx| ctx.matches_subtitle_url(&sub.url));
        if !is_local && !is_allowed_addon_url(&sub.url) {
            return;
        }
        let url_str = sub.url.to_string();
        if url_str.is_empty() || !seen_urls.insert(url_str.clone()) {
            return;
        }
        let label = sub
            .label
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map_or_else(
                || {
                    if sub.lang.trim().is_empty() {
                        format!("Subtitle {}", idx + 1)
                    } else {
                        sub.lang.trim().to_owned()
                    }
                },
                str::to_owned,
            );
        out.push(PlayerSubtitleView {
            id: sub.id.clone(),
            lang: sub.lang.trim().to_owned(),
            label,
            url: url_str,
            is_local,
        });
    };

    if let Some(selected) = player.selected.as_ref() {
        for (idx, sub) in selected.stream.subtitles.iter().enumerate() {
            push_sub(sub, idx);
        }
    }
    for resource in &player.subtitles {
        if let Some(Loadable::Ready(subs)) = resource.content.as_ref() {
            for (idx, sub) in subs.iter().enumerate() {
                push_sub(sub, idx);
            }
        }
    }
    out
}

/// Projects series episode selector and next-episode metadata from `player`.
#[must_use]
pub fn build_episode_selector(
    player: &Player,
    now: DateTime<Utc>,
) -> Option<PlayerEpisodeSelectorView> {
    let selected = player.selected.as_ref()?;
    let meta_item = player
        .meta_item
        .as_ref()
        .and_then(|res| res.content.as_ref())
        .and_then(Loadable::ready)?;
    if meta_item.preview.r#type != "series" || meta_item.videos.is_empty() {
        return None;
    }

    let active_video_id = selected
        .stream_request
        .as_ref()
        .map_or_else(String::new, |req| req.path.id.clone());

    let mut seasons: Vec<i32> = meta_item
        .videos
        .iter()
        .filter_map(|video| video.series_info.as_ref())
        .filter_map(|info| i32::try_from(info.season).ok())
        .collect();
    seasons.sort_unstable();
    seasons.dedup();

    let active_season = player
        .series_info
        .as_ref()
        .and_then(|info| i32::try_from(info.season).ok())
        .or_else(|| seasons.iter().copied().find(|&season| season > 0))
        .or_else(|| seasons.first().copied())
        .unwrap_or(-1);

    let (episodes, active_episode_idx, active_season_watched) =
        project_season_episodes(player, meta_item, active_season, &active_video_id, now);

    let next_episode_title = player.next_video.as_ref().map_or_else(String::new, |next| {
        if let Some(info) = next.series_info.as_ref() {
            if next.title.trim().is_empty() {
                format!("S{}E{}", info.season, info.episode)
            } else {
                format!("S{}E{} — {}", info.season, info.episode, next.title.trim())
            }
        } else {
            next.title.clone()
        }
    });

    Some(PlayerEpisodeSelectorView {
        meta_id: meta_item.preview.id.clone(),
        seasons,
        active_season,
        episodes,
        active_episode_idx,
        active_video_id,
        has_next_episode: player.next_video.is_some(),
        next_episode_title,
        series_name: meta_item.preview.name.clone(),
        series_runtime: meta_item.preview.runtime.clone().unwrap_or_default(),
        series_release_year: meta_item.preview.release_info.clone().unwrap_or_default(),
        series_description: meta_item.preview.description.clone().unwrap_or_default(),
        series_logo_url: meta_item
            .preview
            .logo
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        active_season_watched,
    })
}

fn project_season_episodes(
    player: &Player,
    meta_item: &MetaItem,
    active_season: i32,
    active_video_id: &str,
    now: DateTime<Utc>,
) -> (Vec<EpisodeItemView>, i32, bool) {
    let mut episodes = Vec::new();
    let mut active_episode_idx: i32 = -1;
    let mut watched_in_season = 0usize;
    let mut aired_in_season = 0usize;

    for video in &meta_item.videos {
        let Some(info) = video.series_info.as_ref() else {
            continue;
        };
        let Ok(season) = i32::try_from(info.season) else {
            continue;
        };
        if active_season >= 0 && season != active_season {
            continue;
        }
        let episode_num = i32::try_from(info.episode).unwrap_or(0);
        let is_watched = player
            .watched
            .as_ref()
            .is_some_and(|watched| watched.get_video(&video.id));
        let is_upcoming = video.released.is_some_and(|released| released > now);
        if !is_upcoming {
            aired_in_season += 1;
            if is_watched {
                watched_in_season += 1;
            }
        }
        if video.id == active_video_id {
            active_episode_idx = i32::try_from(episodes.len()).unwrap_or(-1);
        }
        episodes.push(EpisodeItemView {
            id: video.id.clone(),
            title: video.title.clone(),
            released: video
                .released
                .map_or_else(String::new, |date| date.format("%Y-%m-%d").to_string()),
            thumbnail_url: video
                .thumbnail
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            season,
            episode_num,
            is_upcoming,
            is_watched,
            is_scheduled: video.released.is_some(),
            progress: 0.0,
            can_play: !is_upcoming,
        });
    }

    let active_season_watched = aired_in_season > 0 && watched_in_season >= aired_in_season;
    (episodes, active_episode_idx, active_season_watched)
}

/// Projects subtitle styling, language, and seek preferences from profile settings.
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "seek step seconds are approximate UI values derived from millisecond settings"
)]
pub fn build_subtitle_style(settings: &ProfileSettings) -> PlayerSubtitleStyleView {
    PlayerSubtitleStyleView {
        language: settings.subtitles_language.clone().unwrap_or_default(),
        auto_select: settings.subtitles_auto_select,
        font: settings.subtitles_font.clone(),
        size_percent: settings.subtitles_size,
        bold: settings.subtitles_bold,
        offset_percent: settings.subtitles_offset,
        ass_styling: settings.ass_subtitles_styling,
        text_color_hex: settings.subtitles_text_color.clone(),
        background_color_hex: settings.subtitles_background_color.clone(),
        outline_color_hex: settings.subtitles_outline_color.clone(),
        seek_step_seconds: settings.seek_time_duration as f32 / 1_000.0,
        short_seek_step_seconds: settings.seek_short_time_duration as f32 / 1_000.0,
        next_video_popup_seconds: if settings.binge_watching {
            settings.next_video_notification_duration / 1_000
        } else {
            0
        },
        audio_language: settings.audio_language.clone().unwrap_or_default(),
    }
}

/// Metadata required to query `TheIntroDB` for the active media item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TidbTarget {
    pub id_type: &'static str,
    pub media_id: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

/// Extracts the `TheIntroDB` query target from `selected` and optional `series_info`.
#[must_use]
pub fn extract_tidb_target(
    selected: &Selected,
    series_info: Option<&SeriesInfo>,
) -> Option<TidbTarget> {
    let meta_id = selected.meta_request.as_ref()?.path.id.trim();
    let (id_type, raw_id) = if meta_id.starts_with("tt") {
        ("imdb_id", meta_id)
    } else {
        let rest = meta_id.strip_prefix("tmdb:")?;
        ("tmdb_id", rest)
    };
    if raw_id.is_empty() {
        return None;
    }
    Some(TidbTarget {
        id_type,
        media_id: raw_id.to_owned(),
        season: series_info.map(|info| info.season),
        episode: series_info.map(|info| info.episode),
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the four independent tidb_show_* user preferences from AppConfig"
)]
struct TidbVisibility {
    intro: bool,
    recap: bool,
    credits: bool,
    preview: bool,
}

impl TidbVisibility {
    fn from_config(cfg: &config::AppConfig) -> Self {
        Self {
            intro: cfg.tidb_show_intro,
            recap: cfg.tidb_show_recap,
            credits: cfg.tidb_show_credits,
            preview: cfg.tidb_show_preview,
        }
    }

    fn current() -> Self {
        config::with_config(Self::from_config)
    }

    fn is_enabled(self, segment_type: &str) -> bool {
        match segment_type {
            "intro" => self.intro,
            "recap" => self.recap,
            "credits" => self.credits,
            "preview" => self.preview,
            _ => false,
        }
    }
}

/// Returns whether a `TheIntroDB` segment type is enabled in local app config.
#[must_use]
pub fn is_tidb_segment_enabled(segment_type: &str, cfg: &config::AppConfig) -> bool {
    TidbVisibility::from_config(cfg).is_enabled(segment_type)
}

/// Human-readable label for a skip-segment button.
#[must_use]
pub fn skip_segment_label(segment_type: &str) -> &'static str {
    match segment_type {
        "intro" => "Skip Intro",
        "recap" => "Skip Recap",
        "credits" => "Skip Credits",
        "preview" => "Skip Preview",
        _ => "Skip",
    }
}

/// Short human-readable label for a timeline skip-segment marker or hover preview.
#[must_use]
pub fn timeline_segment_label(segment_type: &str) -> &'static str {
    match segment_type {
        "intro" => "Intro",
        "recap" => "Recap",
        "credits" => "Credits",
        "preview" => "Preview",
        _ => "Skip",
    }
}

/// Converts upstream `stremio-core` [`IntroOutro`] timings (milliseconds) into
/// [`TidbSegment`] entries (seconds).
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "millisecond segment boundaries convert cleanly to floating-point seconds"
)]
pub fn intro_outro_to_segments(intro_outro: &IntroOutro, duration_secs: f64) -> Vec<TidbSegment> {
    let mut out = Vec::new();
    if let Some(intro) = intro_outro.intro.as_ref() {
        out.push(TidbSegment {
            segment_type: "intro".to_owned(),
            start_secs: intro.from as f64 / 1_000.0,
            end_secs: intro.to as f64 / 1_000.0,
        });
    }
    if let Some(outro_ms) = intro_outro.outro
        && duration_secs.is_finite()
        && duration_secs > 0.0
    {
        out.push(TidbSegment {
            segment_type: "credits".to_owned(),
            start_secs: outro_ms as f64 / 1_000.0,
            end_secs: duration_secs,
        });
    }
    out
}

/// Clamps segment bounds to `[0, duration_secs]` (when duration is known), drops
/// non-finite or degenerate (`end <= start`) ranges, and orders chronologically.
fn sanitize_skip_segments(segments: &[TidbSegment], duration_secs: f64) -> Vec<TidbSegment> {
    let has_duration = duration_secs.is_finite() && duration_secs > 0.0;
    let mut out: Vec<TidbSegment> = segments
        .iter()
        .filter_map(|seg| {
            if !seg.start_secs.is_finite() || !seg.end_secs.is_finite() {
                return None;
            }
            let max_bound = if has_duration {
                duration_secs
            } else {
                f64::INFINITY
            };
            let start_secs = seg.start_secs.clamp(0.0, max_bound);
            let end_secs = seg.end_secs.clamp(0.0, max_bound);
            if end_secs <= start_secs {
                return None;
            }
            Some(TidbSegment {
                segment_type: seg.segment_type.clone(),
                start_secs,
                end_secs,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.start_secs
            .total_cmp(&b.start_secs)
            .then_with(|| a.end_secs.total_cmp(&b.end_secs))
    });
    out
}

/// Resolves the effective, visibility-filtered skip segments for the active stream.
///
/// `TheIntroDB` is always the primary source: when it yields any valid
/// (non-degenerate, clamped) segment, upstream `stremio-core` `Player::intro_outro`
/// is ignored — even if the user toggled that category off — so both sources are
/// never merged or swapped back in unexpectedly. Upstream `intro_outro` activates
/// strictly as a fallback when `TheIntroDB` yielded no valid segments.
#[must_use]
pub fn resolve_effective_skip_segments(
    tidb_segments: &[TidbSegment],
    upstream_intro_outro: Option<&IntroOutro>,
    duration_secs: f64,
    cfg: &config::AppConfig,
) -> Vec<TidbSegment> {
    resolve_effective_skip_segments_with_visibility(
        tidb_segments,
        upstream_intro_outro,
        duration_secs,
        TidbVisibility::from_config(cfg),
    )
}

fn resolve_effective_skip_segments_with_visibility(
    tidb_segments: &[TidbSegment],
    upstream_intro_outro: Option<&IntroOutro>,
    duration_secs: f64,
    visibility: TidbVisibility,
) -> Vec<TidbSegment> {
    let primary = sanitize_skip_segments(tidb_segments, duration_secs);
    let chosen = if !primary.is_empty() {
        primary
    } else if let Some(intro_outro) = upstream_intro_outro {
        sanitize_skip_segments(
            &intro_outro_to_segments(intro_outro, duration_secs),
            duration_secs,
        )
    } else {
        Vec::new()
    };
    chosen
        .into_iter()
        .filter(|segment| visibility.is_enabled(&segment.segment_type))
        .collect()
}

/// Projects resolved skip segments into UI-agnostic timeline marker views.
#[must_use]
pub fn build_timeline_segment_views(segments: &[TidbSegment]) -> Vec<PlayerSkipSegmentView> {
    segments
        .iter()
        .map(|seg| PlayerSkipSegmentView {
            kind: seg.segment_type.clone(),
            label: timeline_segment_label(&seg.segment_type).to_owned(),
            start_secs: seg.start_secs,
            end_secs: seg.end_secs,
        })
        .collect()
}

/// Builds initial `stremio-core` [`VideoParams`] from the selected stream metadata.
#[must_use]
pub fn build_video_params(selected: &Selected, os_hash: Option<String>) -> VideoParams {
    let hints = &selected.stream.behavior_hints;
    VideoParams {
        hash: os_hash.filter(|h| !h.trim().is_empty()),
        size: hints.video_size,
        filename: hints
            .filename
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        fps_milli: None,
        embedded_subtitle_signature: None,
    }
}

/// Enforces `stremio-core`'s `TimeChanged` forward-monotonicity vs `Seek` reset contract.
#[derive(Clone, Debug, Default)]
pub struct PlaybackProgressTracker {
    last_time_ms: Option<u64>,
}

impl PlaybackProgressTracker {
    pub fn reset(&mut self) {
        self.last_time_ms = None;
    }

    /// Evaluates a normal forward playback update; returns `Some(time_ms)` only when
    /// it advances past the last reported position by at least the throttle interval.
    #[must_use]
    pub fn record_time_changed(&mut self, time_ms: u64) -> Option<u64> {
        match self.last_time_ms {
            None => {
                self.last_time_ms = Some(time_ms);
                Some(time_ms)
            }
            Some(prev) if time_ms >= prev.saturating_add(PROGRESS_REPORT_INTERVAL_MS) => {
                self.last_time_ms = Some(time_ms);
                Some(time_ms)
            }
            Some(_) => None,
        }
    }

    /// Records an explicit seek, immediately resetting the baseline so subsequent
    /// `TimeChanged` reports after a backward seek continue advancing accurately.
    pub fn record_seek(&mut self, time_ms: u64) {
        self.last_time_ms = Some(time_ms);
    }
}

/// Computed `PlayerController` state held under a single mutex.
struct PlayerSessionState {
    generation: u64,
    last_selected: Option<Selected>,
    active_video_id: String,
    active_title: String,
    active_cover_url: Option<String>,
    active_fallback_cover_url: Option<String>,
    last_emitted_meta_key: Option<(String, Option<String>, i64)>,
    last_emitted_subtitles: Vec<PlayerSubtitleView>,
    last_emitted_style: Option<PlayerSubtitleStyleView>,
    last_emitted_episode_key: Option<(String, i32, i32, bool, String, usize, bool)>,
    last_duration_secs: f64,
    last_position_secs: f64,
    last_paused: bool,
    progress: PlaybackProgressTracker,
    tidb_target: Option<TidbTarget>,
    tidb_fetched_key: Option<(u64, TidbTarget, i64)>,
    tidb_segments: Vec<TidbSegment>,
    tidb_task: Option<tokio::task::JoinHandle<()>>,
    upstream_intro_outro: Option<IntroOutro>,
    effective_skip_segments: Vec<TidbSegment>,
    last_skip_inputs: Option<(u64, TidbVisibility)>,
    skip_inputs_dirty: bool,
    last_emitted_timeline_segments: Vec<PlayerSkipSegmentView>,
    active_skip_segment: Option<TidbSegment>,
    video_params_dispatched: bool,
    active_os_hash: Option<String>,
    active_server_url: Option<Url>,
    opensub_hash_task: Option<tokio::task::JoinHandle<()>>,
    sleep_mode: Option<SleepMode>,
    sleep_task: Option<tokio::task::JoinHandle<()>>,
    sleep_deadline: Option<Instant>,
    capture_seq: u64,
    diagnostics_seq: u64,
}

impl Default for PlayerSessionState {
    fn default() -> Self {
        Self {
            generation: 0,
            last_selected: None,
            active_video_id: String::new(),
            active_title: String::new(),
            active_cover_url: None,
            active_fallback_cover_url: None,
            last_emitted_meta_key: None,
            last_emitted_subtitles: Vec::new(),
            last_emitted_style: None,
            last_emitted_episode_key: None,
            last_duration_secs: 0.0,
            last_position_secs: 0.0,
            last_paused: false,
            progress: PlaybackProgressTracker::default(),
            tidb_target: None,
            tidb_fetched_key: None,
            tidb_segments: Vec::new(),
            tidb_task: None,
            upstream_intro_outro: None,
            effective_skip_segments: Vec::new(),
            last_skip_inputs: None,
            skip_inputs_dirty: true,
            last_emitted_timeline_segments: Vec::new(),
            active_skip_segment: None,
            video_params_dispatched: false,
            active_os_hash: None,
            active_server_url: None,
            opensub_hash_task: None,
            sleep_mode: None,
            sleep_task: None,
            sleep_deadline: None,
            capture_seq: 0,
            diagnostics_seq: 0,
        }
    }
}

const MAX_DIAGNOSTICS_REPORT_BYTES: usize = 65_536;

fn is_sensitive_diagnostics_key(raw_key: &str) -> bool {
    let key = raw_key.trim().to_ascii_lowercase();
    matches!(
        key.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "x-auth-token"
            | "api-key"
            | "token"
            | "password"
            | "tidb_api_key"
            | "http-header-fields"
            | "http_headers"
    )
}

fn split_trailing_punct(token: &str) -> (&str, &str) {
    let trimmed = token.trim_end_matches([',', ';', ')', ']', '}', '"', '\'']);
    (trimmed, &token[trimmed.len()..])
}

fn is_windows_abs_path(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

fn sanitize_diagnostics_token(token: &str) -> String {
    let leading_len = token.len() - token.trim_start_matches(['(', '[', '{', '"', '\'']).len();
    let (leading, rest) = token.split_at(leading_len);
    let (core, trailing) = split_trailing_punct(rest);
    if core.is_empty() {
        return token.to_owned();
    }
    let lower = core.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return format!(
            "{leading}{}{trailing}",
            core_env::sanitized_url_for_log(core)
        );
    }
    if lower.starts_with("file://") {
        return format!("{leading}file://<redacted>{trailing}");
    }
    if lower.starts_with("magnet:") {
        return format!("{leading}magnet:<redacted>{trailing}");
    }
    if is_windows_abs_path(core) {
        let leaf = core
            .rsplit(['\\', '/'])
            .find(|segment| !segment.is_empty())
            .unwrap_or("<redacted>");
        return format!("{leading}<path>/{leaf}{trailing}");
    }
    if core.starts_with('/') && core.matches('/').count() >= 2 {
        let redacted = core_env::path_for_log(std::path::Path::new(core));
        return format!("{leading}<path>/{redacted}{trailing}");
    }
    token.to_owned()
}

/// Scrubs URLs, query strings, credentials, header lines, and full local paths
/// from a player/GPU diagnostic snapshot before copying or exporting to disk.
#[must_use]
pub fn sanitize_player_diagnostics_report(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_DIAGNOSTICS_REPORT_BYTES));
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        let sanitized_line = if let Some((key, value)) = line.split_once(':')
            && is_sensitive_diagnostics_key(key)
            && !value.trim().is_empty()
        {
            format!("{key}: <redacted>")
        } else {
            line.split_whitespace()
                .map(sanitize_diagnostics_token)
                .collect::<Vec<_>>()
                .join(" ")
        };
        if out.len().saturating_add(sanitized_line.len()) + 1 > MAX_DIAGNOSTICS_REPORT_BYTES {
            out.push_str("\n<truncated>\n");
            break;
        }
        out.push_str(&sanitized_line);
        out.push('\n');
    }
    out
}

fn write_diagnostics_report(
    dir: &std::path::Path,
    snapshot: &str,
    now: chrono::DateTime<Utc>,
    seq: u64,
) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("Could not prepare logs folder: {error}"))?;
    let filename = format!(
        "player-diagnostics-{}-{seq}.txt",
        now.format("%Y%m%dT%H%M%SZ")
    );
    let path = dir.join(filename);
    let sanitized = sanitize_player_diagnostics_report(snapshot);
    std::fs::write(&path, sanitized)
        .map_err(|error| format!("Could not write diagnostics report: {error}"))?;
    Ok(path)
}

/// Domain coordinator connecting `stremio-core`'s `Player` model, OS media controls,
/// wake-lock, `TheIntroDB` skip segments, sleep timer, and frame capture paths.
#[derive(Clone)]
pub struct PlayerController {
    runtime: Arc<Runtime<DesktopEnv, AppModel>>,
    navigation: NavigationController,
    ui: UiHandle,
    media_session: Arc<MediaSession>,
    state: Arc<Mutex<PlayerSessionState>>,
    local_playback: crate::models::downloads::LocalPlaybackRegistry,
    downloads: Option<crate::models::downloads::DownloadsController>,
}

impl_opaque_debug!(PlayerController);

impl PlayerController {
    #[must_use]
    pub fn new(
        runtime: Arc<Runtime<DesktopEnv, AppModel>>,
        navigation: NavigationController,
        ui: UiHandle,
        media_session: Arc<MediaSession>,
    ) -> Self {
        Self {
            runtime,
            navigation,
            ui,
            media_session,
            state: Arc::new(Mutex::new(PlayerSessionState::default())),
            local_playback: crate::models::downloads::LocalPlaybackRegistry::default(),
            downloads: None,
        }
    }

    #[must_use]
    pub fn with_downloads(
        mut self,
        local_playback: crate::models::downloads::LocalPlaybackRegistry,
        downloads: crate::models::downloads::DownloadsController,
    ) -> Self {
        self.local_playback = local_playback;
        self.downloads = Some(downloads);
        self
    }

    /// Attaches OS media controls (MPRIS on Linux, SMTC on Windows).
    pub fn attach_media_controls(&self, hwnd: Option<usize>) {
        self.media_session.attach(hwnd);
    }

    /// Projects `AppModelField::Player` state changes into UI events and OS media controls.
    #[expect(
        clippy::too_many_lines,
        reason = "coordinates new-load resolution, subtitles, episode selector, and metadata projection atomically under one state snapshot"
    )]
    pub fn sync_from_model(
        &self,
        player: &Player,
        streaming_server_url: Option<&Url>,
        settings: &ProfileSettings,
    ) {
        self.sync_subtitle_style(settings);

        let Some(selected) = player.selected.as_ref() else {
            self.reset_active_session();
            return;
        };

        let server_fallback = streaming_server_url
            .cloned()
            .or_else(|| config::with_config(|cfg| Url::parse(&cfg.server_url).ok()));
        let active_local_ctx = self.local_playback.get().filter(|ctx| {
            matches!(&selected.stream.source, StreamSource::Url { url } if ctx.matches_media_url(url))
        });
        if active_local_ctx.is_none() && self.local_playback.get().is_some() {
            self.local_playback.clear();
        }
        let subtitles = collect_subtitles_with_local(player, active_local_ctx.as_ref());
        let episode_selector = build_episode_selector(player, Utc::now());
        let meta_preview = player
            .meta_item
            .as_ref()
            .and_then(|res| res.content.as_ref())
            .and_then(Loadable::ready)
            .map(|meta| &meta.preview);
        let title = resolve_display_title(player, selected);
        let stream_label = selected
            .stream
            .description
            .as_deref()
            .or(selected.stream.name.as_deref())
            .unwrap_or("")
            .trim()
            .to_owned();
        let cover_url = meta_preview
            .and_then(|preview| preview.poster.as_ref())
            .map(ToString::to_string)
            .or_else(|| {
                active_local_ctx
                    .as_ref()
                    .and_then(|ctx| ctx.local_poster_url.clone())
            });
        let fallback_cover_url = meta_preview
            .and_then(|preview| preview.background.as_ref())
            .map(ToString::to_string)
            .or_else(|| {
                active_local_ctx
                    .as_ref()
                    .and_then(|ctx| ctx.local_background_url.clone())
            });
        let active_video_id = selected
            .stream_request
            .as_ref()
            .map_or_else(String::new, |req| req.path.id.clone());
        let is_series = meta_preview.is_some_and(|preview| preview.r#type == "series")
            || selected
                .meta_request
                .as_ref()
                .is_some_and(|req| req.path.r#type == "series");
        let tidb_target = extract_tidb_target(selected, player.series_info.as_ref());
        let visibility = TidbVisibility::current();

        let (
            new_load_event,
            resolve_error,
            emit_subtitles,
            emit_episode_selector,
            emit_meta_update,
            clear_skip,
            timeline_segments_update,
            skip_update,
            initial_stats_request,
            opensub_hash_request,
        ) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let is_new_load = state.last_selected.as_ref() != Some(selected);
            let mut new_load_event = None;
            let mut resolve_error = None;
            let mut clear_skip = false;
            let mut opensub_hash_request = None;

            if is_new_load {
                if let Some(task) = state.tidb_task.take() {
                    task.abort();
                }
                if let Some(task) = state.opensub_hash_task.take() {
                    task.abort();
                }
                state.generation = state.generation.saturating_add(1);
                state.last_selected = Some(selected.clone());
                state.active_video_id.clone_from(&active_video_id);
                state.active_title.clone_from(&title);
                state.active_cover_url.clone_from(&cover_url);
                state
                    .active_fallback_cover_url
                    .clone_from(&fallback_cover_url);
                state.last_duration_secs = 0.0;
                state.last_position_secs = 0.0;
                state.last_paused = false;
                state.progress.reset();
                state.tidb_fetched_key = None;
                state.tidb_segments.clear();
                state.upstream_intro_outro = None;
                state.effective_skip_segments.clear();
                state.last_skip_inputs = None;
                state.skip_inputs_dirty = true;
                state.last_emitted_timeline_segments.clear();
                state.active_skip_segment = None;
                state.video_params_dispatched = false;
                state.active_os_hash = None;
                state.active_server_url.clone_from(&server_fallback);
                state.last_emitted_meta_key = None;
                state.last_emitted_subtitles.clear();
                clear_skip = true;
                opensub_hash_request =
                    opensub_hash_target(state.generation, selected, server_fallback.as_ref());

                let resume_offset_secs = resolve_resume_offset_secs(player, selected);
                if resume_offset_secs > 0.0 {
                    state
                        .progress
                        .record_seek(secs_to_millis(resume_offset_secs));
                    state.last_position_secs = resume_offset_secs;
                }

                match resolve_stream_with_local(
                    selected,
                    server_fallback.as_ref(),
                    active_local_ctx.as_ref(),
                ) {
                    Ok(resolved) => {
                        tracing::info!(
                            generation = state.generation,
                            url = %core_env::sanitized_url_for_log(&resolved.url),
                            headers = resolved.http_headers.len(),
                            start_offset_secs = resume_offset_secs,
                            subtitles = subtitles.len(),
                            "resolved stream for playback"
                        );
                        new_load_event = Some(PlayerLoadMediaView {
                            generation: state.generation,
                            url: resolved.url,
                            http_headers: resolved.http_headers,
                            title,
                            stream_label,
                            start_offset_secs: resume_offset_secs,
                            is_series,
                            active_video_id,
                            subtitles: subtitles.clone(),
                            is_local: resolved.is_local,
                        });
                    }
                    Err(error) => {
                        tracing::warn!(error = %error, "could not resolve stream for playback");
                        resolve_error = Some(error.message().to_owned());
                    }
                }
            } else {
                if !title.is_empty() {
                    state.active_title.clone_from(&title);
                }
                if cover_url.is_some() {
                    state.active_cover_url.clone_from(&cover_url);
                }
                if fallback_cover_url.is_some() {
                    state
                        .active_fallback_cover_url
                        .clone_from(&fallback_cover_url);
                }
            }

            state.tidb_target = tidb_target;
            let (timeline_segments_update, skip_update) = if is_new_load {
                (None, SkipSegmentChange::Unchanged)
            } else {
                if state.upstream_intro_outro != player.intro_outro {
                    state.upstream_intro_outro.clone_from(&player.intro_outro);
                    state.skip_inputs_dirty = true;
                }
                let pos = state.last_position_secs;
                recompute_skip_state(&mut state, pos, visibility)
            };

            let emit_subtitles = if !is_new_load && state.last_emitted_subtitles != subtitles {
                state.last_emitted_subtitles.clone_from(&subtitles);
                Some(subtitles)
            } else {
                if is_new_load {
                    state.last_emitted_subtitles = subtitles;
                }
                None
            };

            let episode_key = episode_selector.as_ref().map(|view| {
                (
                    view.meta_id.clone(),
                    view.active_season,
                    view.active_episode_idx,
                    view.has_next_episode,
                    view.next_episode_title.clone(),
                    view.episodes.len(),
                    view.active_season_watched,
                )
            });
            let emit_episode_selector = if state.last_emitted_episode_key == episode_key {
                None
            } else {
                state.last_emitted_episode_key = episode_key;
                Some(episode_selector)
            };

            let duration_secs_i64 = duration_to_i64(state.last_duration_secs);
            let meta_key = (
                state.active_title.clone(),
                state.active_cover_url.clone(),
                duration_secs_i64,
            );
            let emit_meta_update = if !state.active_title.is_empty()
                && state.last_emitted_meta_key.as_ref() != Some(&meta_key)
            {
                state.last_emitted_meta_key = Some(meta_key);
                Some((
                    state.active_title.clone(),
                    state.active_cover_url.clone(),
                    state.active_fallback_cover_url.clone(),
                    duration_secs_i64,
                ))
            } else {
                None
            };

            let initial_stats_request = if is_new_load {
                statistics_request_for_selected(selected)
            } else {
                None
            };

            (
                new_load_event,
                resolve_error,
                emit_subtitles,
                emit_episode_selector,
                emit_meta_update,
                clear_skip,
                timeline_segments_update,
                skip_update,
                initial_stats_request,
                opensub_hash_request,
            )
        };

        if clear_skip {
            self.ui.emit(UiEvent::PlayerSkipSegment {
                visible: false,
                label: String::new(),
            });
            self.ui.emit(UiEvent::PlayerSkipSegmentsUpdated(Vec::new()));
        }
        if let Some(segments) = timeline_segments_update {
            self.ui.emit(UiEvent::PlayerSkipSegmentsUpdated(segments));
        }
        if skip_update != SkipSegmentChange::Unchanged {
            emit_skip_segment(&self.ui, skip_update);
        }
        if let Some(load) = new_load_event {
            let start_position_secs = load.start_offset_secs;
            self.ui.emit(UiEvent::PlayerLoadMedia(load));
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Player),
                action: Action::Player(ActionPlayer::PausedChanged { paused: false }),
            });
            self.media_session.set_playback(
                PlaybackStatus::Playing,
                duration_to_i64(start_position_secs),
            );
        }
        if let Some(request) = initial_stats_request {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::StreamingServer),
                action: Action::StreamingServer(ActionStreamingServer::GetStatistics(request)),
            });
        }
        if let Some((req_gen, url)) = opensub_hash_request {
            self.spawn_opensub_hash_fetch(req_gen, url);
        }
        if let Some(error) = resolve_error {
            self.ui.emit(UiEvent::PlayerError(error));
        }
        if let Some(subtitles) = emit_subtitles {
            self.ui.emit(UiEvent::PlayerSubtitlesUpdated(subtitles));
        }
        if let Some(selector) = emit_episode_selector {
            self.ui.emit(UiEvent::PlayerEpisodeSelectorUpdated(
                selector.map(Box::new),
            ));
        }
        if let Some((title, cover, fallback_cover, duration_secs)) = emit_meta_update {
            self.media_session.set_metadata(
                &title,
                cover.as_deref(),
                fallback_cover.as_deref(),
                duration_secs,
            );
        }
        self.emit_player_download_state(selected, active_local_ctx.is_some());
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "reports whether the current player session uses a verified local download"
    )]
    fn emit_player_download_state(&self, selected: &Selected, is_local_playback: bool) {
        let Ok(model) = self.runtime.model() else {
            return;
        };
        let can_download = !is_local_playback
            && model.ctx.profile.has_feature::<DesktopEnv>(|f| f.downloads)
            && crate::models::downloads::is_downloadable_stream(&selected.stream)
            && selected.stream_request.is_some()
            && selected.meta_request.is_some();
        let matched = crate::models::downloads::find_matching_download(
            &model,
            &selected.stream,
            selected.stream_request.as_ref(),
        );
        let (download_id, status, progress) = if is_local_playback {
            let id = self
                .local_playback
                .get()
                .map_or_else(String::new, |c| c.download_id);
            (id, "finished".to_owned(), 1.0_f32)
        } else if let Some(d) = matched {
            let status = match d.status {
                stremio_core::types::downloads::DownloadStatus::Running => "running",
                stremio_core::types::downloads::DownloadStatus::Paused => "paused",
                stremio_core::types::downloads::DownloadStatus::Finished => "finished",
                stremio_core::types::downloads::DownloadStatus::Error => "error",
            };
            (
                d.id.clone(),
                status.to_owned(),
                (crate::models::progress_to_f32(d.progress) / 100.0_f32).clamp(0.0, 1.0),
            )
        } else {
            (String::new(), String::new(), 0.0_f32)
        };
        drop(model);
        self.ui.emit(UiEvent::PlayerDownloadStateUpdated {
            download_id,
            status,
            progress,
            can_download,
            is_local_playback,
        });
    }

    /// Emits deduplicated subtitle styling, language, and seek preferences to the UI.
    pub fn sync_subtitle_style(&self, settings: &ProfileSettings) {
        let style = build_subtitle_style(settings);
        let should_emit = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.last_emitted_style.as_ref() == Some(&style) {
                false
            } else {
                state.last_emitted_style = Some(style.clone());
                true
            }
        };
        if should_emit {
            self.ui.emit(UiEvent::PlayerSubtitleStyleSynced(style));
        }
    }

    /// Handles periodic playback position updates from `libmpv`.
    pub fn report_position(&self, generation: u64, position_secs: f64, duration_secs: f64) {
        if !position_secs.is_finite() || position_secs < 0.0 {
            return;
        }
        let duration_clean = sanitize_duration_secs(duration_secs);
        let time_ms = secs_to_millis(position_secs);
        let duration_ms = secs_to_millis(duration_clean);
        let visibility = TidbVisibility::current();

        let (
            dispatch_time_ms,
            video_params_dispatch,
            stats_request,
            tidb_request,
            timeline_segments_update,
            skip_update,
            meta_update,
        ) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !is_active_generation(&state, generation) {
                return;
            }
            state.last_position_secs = position_secs;
            let duration_changed =
                duration_clean > 0.0 && (duration_clean - state.last_duration_secs).abs() >= 1.0;
            if duration_clean > 0.0 {
                state.last_duration_secs = duration_clean;
            }

            let dispatch_time_ms = state.progress.record_time_changed(time_ms);
            let video_params_dispatch = next_video_params_dispatch(&mut state, duration_clean);
            let stats_request = dispatch_time_ms
                .and_then(|_| state.last_selected.as_ref())
                .and_then(statistics_request_for_selected);
            let duration_i64 = duration_to_i64(state.last_duration_secs);
            let tidb_request = next_tidb_request(&mut state, duration_i64);
            let (timeline_segments_update, skip_update) =
                recompute_skip_state(&mut state, position_secs, visibility);
            let meta_update = duration_changed
                .then(|| refresh_meta_update(&mut state, duration_i64))
                .flatten();

            (
                dispatch_time_ms,
                video_params_dispatch,
                stats_request,
                tidb_request,
                timeline_segments_update,
                skip_update,
                meta_update,
            )
        };

        if let Some(reported_ms) = dispatch_time_ms {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Player),
                action: Action::Player(ActionPlayer::TimeChanged {
                    time: reported_ms,
                    duration: duration_ms,
                    device: DEVICE_NAME.to_owned(),
                }),
            });
        }
        if let Some(video_params) = video_params_dispatch {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::Player),
                action: Action::Player(ActionPlayer::VideoParamsChanged {
                    video_params: Some(video_params),
                }),
            });
        }
        if let Some(request) = stats_request {
            self.runtime.dispatch(RuntimeAction {
                field: Some(AppModelField::StreamingServer),
                action: Action::StreamingServer(ActionStreamingServer::GetStatistics(request)),
            });
        }
        if let Some((title, cover, fallback_cover, duration_i64)) = meta_update {
            self.media_session.set_metadata(
                &title,
                cover.as_deref(),
                fallback_cover.as_deref(),
                duration_i64,
            );
        }
        if let Some(segments) = timeline_segments_update {
            self.ui.emit(UiEvent::PlayerSkipSegmentsUpdated(segments));
        }
        if skip_update != SkipSegmentChange::Unchanged {
            emit_skip_segment(&self.ui, skip_update);
        }
        if let Some((req_gen, target, duration_i64)) = tidb_request {
            self.spawn_tidb_fetch(req_gen, target, duration_i64);
        }
    }

    /// Handles an explicit user seek, resetting `TimeChanged` monotonicity immediately.
    pub fn report_seek(&self, generation: u64, position_secs: f64, duration_secs: f64) {
        if !position_secs.is_finite() || position_secs < 0.0 {
            return;
        }
        let duration_clean = sanitize_duration_secs(duration_secs);
        let time_ms = secs_to_millis(position_secs);
        let duration_ms = secs_to_millis(duration_clean);
        let cfg = TidbVisibility::current();

        let (paused, timeline_segments_update, skip_update) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !is_active_generation(&state, generation) {
                return;
            }
            state.last_position_secs = position_secs;
            if duration_clean > 0.0 {
                state.last_duration_secs = duration_clean;
            }
            state.progress.record_seek(time_ms);
            let (timeline_segments_update, skip_update) =
                recompute_skip_state(&mut state, position_secs, cfg);
            (state.last_paused, timeline_segments_update, skip_update)
        };

        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Player),
            action: Action::Player(ActionPlayer::Seek {
                time: time_ms,
                duration: duration_ms,
                device: DEVICE_NAME.to_owned(),
            }),
        });
        let status = if paused {
            PlaybackStatus::Paused
        } else {
            PlaybackStatus::Playing
        };
        self.media_session
            .set_playback(status, duration_to_i64(position_secs));
        if let Some(segments) = timeline_segments_update {
            self.ui.emit(UiEvent::PlayerSkipSegmentsUpdated(segments));
        }
        if skip_update != SkipSegmentChange::Unchanged {
            emit_skip_segment(&self.ui, skip_update);
        }
    }

    /// Handles pause/resume state changes and updates the OS wake lock / media controls.
    pub fn report_paused(&self, generation: u64, status: PlaybackStatus) {
        let paused = status == PlaybackStatus::Paused;
        let position_secs = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !is_active_generation(&state, generation) {
                return;
            }
            state.last_paused = paused;
            state.last_position_secs
        };

        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Player),
            action: Action::Player(ActionPlayer::PausedChanged { paused }),
        });
        self.media_session
            .set_playback(status, duration_to_i64(position_secs));
    }

    /// Handles playback reaching EOF, enforcing sleep timers and binge-watching next-episode.
    pub fn report_ended(&self, generation: u64) {
        let (active, sleep_action) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.last_selected.is_none() || (generation != 0 && generation != state.generation)
            {
                return;
            }
            let sleep_action = match state.sleep_mode {
                Some(SleepMode::EndOfCurrent) => {
                    state.sleep_mode = None;
                    state.sleep_deadline = None;
                    if let Some(task) = state.sleep_task.take() {
                        task.abort();
                    }
                    Some(SleepEofAction::StopAndClose)
                }
                Some(SleepMode::EndOfNext) => {
                    state.sleep_mode = Some(SleepMode::EndOfCurrent);
                    Some(SleepEofAction::AdvanceToLastEpisode)
                }
                Some(SleepMode::After(_)) | None => None,
            };
            (true, sleep_action)
        };
        if !active {
            return;
        }

        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Player),
            action: Action::Player(ActionPlayer::Ended),
        });
        self.media_session.clear();

        match sleep_action {
            Some(SleepEofAction::StopAndClose) => {
                self.ui.emit(UiEvent::PlayerSleepTimerLabel(String::new()));
                self.ui.emit(UiEvent::PlayerExitPip);
                self.ui.emit(UiEvent::PlayerCloseRequested {
                    clear_details_stream_view: false,
                });
                return;
            }
            Some(SleepEofAction::AdvanceToLastEpisode) => {
                self.ui.emit(UiEvent::PlayerSleepTimerLabel(
                    SleepMode::EndOfCurrent.label(),
                ));
            }
            None => {}
        }

        let should_auto_next = self.runtime.model().is_ok_and(|model| {
            model.ctx.profile.settings.binge_watching && model.player.next_video.is_some()
        });
        if should_auto_next {
            self.play_next_episode();
        }
    }

    /// Handles a fatal playback failure from `libmpv`, keeping resume progress intact.
    pub fn report_error(&self, generation: u64, message: &str) {
        let should_dispatch = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.last_selected.is_some() && (generation == 0 || generation == state.generation)
        };
        if !should_dispatch {
            return;
        }
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Player),
            action: Action::Player(ActionPlayer::PlaybackFailed),
        });
        self.media_session.clear();
        let trimmed = message.trim();
        if !trimmed.is_empty() {
            self.ui.emit(UiEvent::PlayerError(trimmed.to_owned()));
        }
    }

    /// Unloads player state, cancels timers/tasks, and releases OS wake locks.
    pub fn report_unload(&self) {
        self.reset_active_session();
        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Player),
            action: Action::Unload,
        });
    }

    /// Returns the end timestamp of the currently active skip segment, if any.
    #[must_use]
    pub fn skip_active_segment(&self) -> Option<f64> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let segment = state.active_skip_segment.take()?;
        let end_secs = segment.end_secs;
        drop(state);
        self.ui.emit(UiEvent::PlayerSkipSegment {
            visible: false,
            label: String::new(),
        });
        Some(end_secs)
    }

    /// Advances playback to `player.next_video` / `player.next_stream`, or returns to
    /// details when no matching stream is available yet.
    #[expect(
        clippy::too_many_lines,
        reason = "handles offline-only autoplay, binge stream launch, and remote Details fallback in one transition"
    )]
    pub fn play_next_episode(&self) {
        let next_info = self.runtime.model().ok().and_then(|model| {
            let next_video = model.player.next_video.clone()?;
            let prev_selected = model.player.selected.clone()?;
            let meta_id = prev_selected
                .meta_request
                .as_ref()
                .map(|req| req.path.id.clone())
                .unwrap_or_default();
            let series_name = model
                .player
                .meta_item
                .as_ref()
                .and_then(|res| res.content.as_ref())
                .and_then(Loadable::ready)
                .map(|meta| meta.preview.name.clone())
                .unwrap_or_default();
            let next_stream = model.player.next_stream.clone();
            Some((next_video, prev_selected, meta_id, series_name, next_stream))
        });

        let Some((next_video, prev_selected, meta_id, series_name, next_stream)) = next_info else {
            return;
        };

        // During verified offline playback, autoplay MUST only advance to an
        // eligible finished next episode download — never jump to remote Details.
        if self.local_playback.get().is_some() {
            if let Some(downloads) = &self.downloads
                && downloads.try_play_offline_for_video(&meta_id, &next_video.id)
            {
                return;
            }
            self.ui.emit(UiEvent::PlayerStatusMessage(
                "Next episode is not downloaded for offline playback.".to_owned(),
            ));
            return;
        }

        self.runtime.dispatch(RuntimeAction {
            field: Some(AppModelField::Player),
            action: Action::Player(ActionPlayer::NextVideo),
        });

        let Some(stream) = next_stream else {
            tracing::info!(
                meta_id = %meta_id,
                video_id = %next_video.id,
                "no binge-matched stream for next episode; falling back to details"
            );
            if !meta_id.is_empty() {
                let media_type = prev_selected
                    .meta_request
                    .as_ref()
                    .map(|req| req.path.r#type.clone());
                crate::models::details::load_meta_details_for_video(
                    &self.runtime,
                    meta_id,
                    media_type,
                    Some(next_video.id),
                );
            }
            self.ui.emit(UiEvent::PlayerEpisodeFallbackToDetails {
                episode_idx: -1,
                clear_episode_selector: true,
            });
            let _ = self.navigation.dispatch(NavigationIntent::Back);
            self.ui
                .emit(UiEvent::NavigationChanged(self.navigation.snapshot()));
            return;
        };

        let mut stream_request = prev_selected.stream_request.clone();
        if let Some(req) = stream_request.as_mut() {
            req.path.id.clone_from(&next_video.id);
        }
        let mut subtitles_path = prev_selected.subtitles_path.clone();
        if let Some(path) = subtitles_path.as_mut() {
            path.id.clone_from(&next_video.id);
        }
        let title = if let Some(info) = next_video.series_info.as_ref() {
            if next_video.title.trim().is_empty() {
                format!("{series_name} ({}x{})", info.season, info.episode)
            } else {
                format!(
                    "{series_name} - {} ({}x{})",
                    next_video.title.trim(),
                    info.season,
                    info.episode
                )
            }
        } else {
            next_video.title.clone()
        };
        let stream_name = stream
            .description
            .as_deref()
            .or(stream.name.as_deref())
            .unwrap_or("")
            .to_owned();
        let next_selected = Selected {
            stream,
            stream_request,
            meta_request: prev_selected.meta_request,
            subtitles_path,
        };
        self.ui.emit(UiEvent::PlayerOpening(PlayerOpeningView {
            title,
            stream_name,
            is_series: true,
            active_video_id: next_video.id,
            clear_menus: true,
        }));
        self.runtime.dispatch(RuntimeAction {
            field: None,
            action: Action::Load(ActionLoad::Player(Box::new(next_selected))),
        });
    }

    /// Configures or cancels the playback sleep timer.
    pub fn set_sleep_mode(&self, value: i32) {
        let mode = SleepMode::from_ui_value(value);
        let label = mode.map_or_else(String::new, SleepMode::label);

        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(task) = state.sleep_task.take() {
                task.abort();
            }
            state.sleep_mode = mode;
            state.sleep_deadline = None;

            if let Some(SleepMode::After(duration)) = mode
                && let Ok(handle) = tokio::runtime::Handle::try_current()
            {
                state.sleep_deadline = Some(Instant::now() + duration);
                let ui = self.ui.clone();
                let state_ref = Arc::clone(&self.state);
                let media_session = Arc::clone(&self.media_session);
                state.sleep_task = Some(handle.spawn(async move {
                    tokio::time::sleep(duration).await;
                    {
                        let mut guard = state_ref
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.sleep_mode = None;
                        guard.sleep_deadline = None;
                        guard.sleep_task = None;
                    }
                    media_session.clear();
                    ui.emit(UiEvent::PlayerSleepTimerLabel(String::new()));
                    ui.emit(UiEvent::PlayerExitPip);
                    ui.emit(UiEvent::PlayerCloseRequested {
                        clear_details_stream_view: false,
                    });
                }));
            }
        }

        self.ui.emit(UiEvent::PlayerSleepTimerLabel(label));
    }

    /// Creates a unique PNG capture path for `screenshot-to-file`.
    ///
    /// # Errors
    ///
    /// Returns a human-readable error if the captures directory cannot be created.
    pub fn prepare_capture_path(&self) -> Result<String, String> {
        let dir = player_features::prepare_capture_directory()
            .map_err(|error| format!("Could not prepare capture folder: {error}"))?;
        let (title, episode, seq) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.capture_seq = state.capture_seq.saturating_add(1);
            let title = if state.active_title.is_empty() {
                "Stremio".to_owned()
            } else {
                state.active_title.clone()
            };
            let episode =
                (!state.active_video_id.is_empty()).then(|| state.active_video_id.clone());
            (title, episode, state.capture_seq)
        };
        let format = crate::config::with_config(|cfg| cfg.screenshot_format.clone());
        let path = player_features::capture_path_with_format(
            &dir,
            &title,
            episode.as_deref(),
            Utc::now(),
            seq,
            &format,
        );
        let path_str = path.to_string_lossy().into_owned();
        tracing::info!(path = %core_env::path_for_log(&path), "prepared frame capture path");
        self.ui
            .emit(UiEvent::PlayerLastCapturePath(path_str.clone()));
        Ok(path_str)
    }

    /// Writes a redacted player/GPU diagnostic snapshot into the app logs folder.
    ///
    /// # Errors
    ///
    /// Returns a human-readable error if the logs directory is unavailable or writing fails.
    pub fn export_player_diagnostics(&self, snapshot: &str) -> Result<String, String> {
        let dir = crate::paths::try_get()
            .ok_or_else(|| "Application logs folder is not initialized.".to_owned())?
            .logs()
            .to_path_buf();
        let seq = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.diagnostics_seq = state.diagnostics_seq.saturating_add(1);
            state.diagnostics_seq
        };
        let path = write_diagnostics_report(&dir, snapshot, Utc::now(), seq)?;
        let file_label = core_env::path_for_log(&path);
        tracing::info!(path = %file_label, "exported redacted player diagnostics report");
        Ok(path.to_string_lossy().into_owned())
    }

    /// Translates an OS media-control event (MPRIS/SMTC) into a frontend playback command.
    pub fn handle_media_control_event(&self, event: &MediaControlEvent) {
        let command = match event {
            MediaControlEvent::Play => Some(PlayerMediaCommand::Play),
            MediaControlEvent::Pause => Some(PlayerMediaCommand::Pause),
            MediaControlEvent::Toggle => Some(PlayerMediaCommand::TogglePause),
            MediaControlEvent::Stop => Some(PlayerMediaCommand::Stop),
            MediaControlEvent::Next => Some(PlayerMediaCommand::Next),
            MediaControlEvent::Seek(SeekDirection::Forward) => Some(
                PlayerMediaCommand::SeekRelativeSecs(DEFAULT_MEDIA_SEEK_SECS),
            ),
            MediaControlEvent::Seek(SeekDirection::Backward) => Some(
                PlayerMediaCommand::SeekRelativeSecs(-DEFAULT_MEDIA_SEEK_SECS),
            ),
            MediaControlEvent::SeekBy(direction, offset) => {
                let delta = offset.as_secs_f64();
                let signed = match direction {
                    SeekDirection::Forward => delta,
                    SeekDirection::Backward => -delta,
                };
                Some(PlayerMediaCommand::SeekRelativeSecs(signed))
            }
            MediaControlEvent::SetPosition(position) => Some(PlayerMediaCommand::SeekAbsoluteSecs(
                position.0.as_secs_f64(),
            )),
            _ => None,
        };
        if let Some(cmd) = command {
            self.ui.emit(UiEvent::PlayerMediaCommand(cmd));
        }
    }

    fn reset_active_session(&self) {
        self.local_playback.clear();
        let had_active = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(task) = state.tidb_task.take() {
                task.abort();
            }
            if let Some(task) = state.opensub_hash_task.take() {
                task.abort();
            }
            if let Some(task) = state.sleep_task.take() {
                task.abort();
            }
            let had_active = state.last_selected.is_some();
            state.last_selected = None;
            state.active_video_id.clear();
            state.active_title.clear();
            state.active_cover_url = None;
            state.active_fallback_cover_url = None;
            state.last_emitted_meta_key = None;
            state.last_emitted_subtitles.clear();
            state.last_emitted_episode_key = None;
            state.last_duration_secs = 0.0;
            state.last_position_secs = 0.0;
            state.last_paused = false;
            state.progress.reset();
            state.tidb_target = None;
            state.tidb_fetched_key = None;
            state.tidb_segments.clear();
            state.upstream_intro_outro = None;
            state.effective_skip_segments.clear();
            state.last_skip_inputs = None;
            state.skip_inputs_dirty = true;
            state.last_emitted_timeline_segments.clear();
            state.active_skip_segment = None;
            state.video_params_dispatched = false;
            state.active_os_hash = None;
            state.active_server_url = None;
            state.sleep_mode = None;
            state.sleep_deadline = None;
            had_active
        };
        self.media_session.clear();
        if had_active {
            self.ui.emit(UiEvent::PlayerSkipSegment {
                visible: false,
                label: String::new(),
            });
            self.ui.emit(UiEvent::PlayerSkipSegmentsUpdated(Vec::new()));
            self.ui.emit(UiEvent::PlayerSleepTimerLabel(String::new()));
            self.ui.emit(UiEvent::PlayerEpisodeSelectorUpdated(None));
        }
    }

    fn spawn_opensub_hash_fetch(&self, generation: u64, url: Url) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let state_ref = Arc::clone(&self.state);
        let runtime = Arc::clone(&self.runtime);
        let task = handle.spawn(async move {
            let hash = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                for attempt in 0..4 {
                    if let Some(hash) = fetch_opensub_hash(&url).await {
                        return Some(hash);
                    }
                    if attempt < 3 {
                        let delay_ms = 250 * (attempt + 1);
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                    }
                }
                None
            })
            .await
            .ok()
            .flatten();
            let Some(hash) = hash else {
                return;
            };
            let video_params_dispatch = {
                let mut state = state_ref
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.generation != generation || state.last_selected.is_none() {
                    return;
                }
                state.active_os_hash = Some(hash.clone());
                if state.video_params_dispatched {
                    state
                        .last_selected
                        .as_ref()
                        .map(|selected| build_video_params(selected, Some(hash)))
                } else {
                    None
                }
            };
            if let Some(video_params) = video_params_dispatch {
                runtime.dispatch(RuntimeAction {
                    field: Some(AppModelField::Player),
                    action: Action::Player(ActionPlayer::VideoParamsChanged {
                        video_params: Some(video_params),
                    }),
                });
            }
        });
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.generation == generation {
            if let Some(prev) = state.opensub_hash_task.replace(task) {
                prev.abort();
            }
        } else {
            task.abort();
        }
    }

    fn spawn_tidb_fetch(&self, generation: u64, target: TidbTarget, duration_secs: i64) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let api_key = secure_settings::tidb_api_key();
        let state_ref = Arc::clone(&self.state);
        let ui = self.ui.clone();
        let task = theintrodb::fetch_segments(
            &handle,
            api_key,
            target.id_type,
            target.media_id,
            target.season,
            target.episode,
            duration_secs,
            move |segments| {
                let visibility = TidbVisibility::current();
                let (timeline_update, skip_update) = {
                    let mut state = state_ref
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if state.generation != generation || state.last_selected.is_none() {
                        return;
                    }
                    let pos = state.last_position_secs;
                    state.tidb_segments = segments;
                    state.skip_inputs_dirty = true;
                    recompute_skip_state(&mut state, pos, visibility)
                };
                if let Some(timeline) = timeline_update {
                    ui.emit(UiEvent::PlayerSkipSegmentsUpdated(timeline));
                }
                if skip_update != SkipSegmentChange::Unchanged {
                    emit_skip_segment(&ui, skip_update);
                }
            },
        );
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.generation == generation {
            if let Some(prev) = state.tidb_task.replace(task) {
                prev.abort();
            }
        } else {
            task.abort();
        }
    }
}

fn sanitize_duration_secs(duration_secs: f64) -> f64 {
    if duration_secs.is_finite() && duration_secs > 0.0 {
        duration_secs
    } else {
        0.0
    }
}

fn is_active_generation(state: &PlayerSessionState, generation: u64) -> bool {
    state.last_selected.is_some() && (generation == 0 || generation == state.generation)
}

fn next_video_params_dispatch(
    state: &mut PlayerSessionState,
    duration_clean: f64,
) -> Option<VideoParams> {
    if state.video_params_dispatched || duration_clean <= 0.0 {
        return None;
    }
    state.video_params_dispatched = true;
    let os_hash = state.active_os_hash.clone();
    state
        .last_selected
        .as_ref()
        .map(|selected| build_video_params(selected, os_hash))
}

fn next_tidb_request(
    state: &mut PlayerSessionState,
    duration_i64: i64,
) -> Option<(u64, TidbTarget, i64)> {
    if duration_i64 < TIDB_MIN_DURATION_SECS {
        return None;
    }
    let target = state.tidb_target.as_ref()?;
    if let Some((prev_gen, prev_target, prev_duration)) = state.tidb_fetched_key.as_ref()
        && *prev_gen == state.generation
        && prev_target == target
        && prev_duration.abs_diff(duration_i64) <= 5
    {
        return None;
    }
    let target = target.clone();
    state.tidb_fetched_key = Some((state.generation, target.clone(), duration_i64));
    Some((state.generation, target, duration_i64))
}

fn opensub_hash_target(
    generation: u64,
    selected: &Selected,
    streaming_server_url: Option<&Url>,
) -> Option<(u64, Url)> {
    let StreamSource::Torrent {
        info_hash,
        file_idx: Some(file_idx),
        ..
    } = &selected.stream.source
    else {
        return None;
    };
    let mut url = streaming_server_url?.clone();
    let hex_hash = hex::encode(info_hash);
    if let Ok(mut segments) = url.path_segments_mut() {
        segments.pop_if_empty();
        segments.push("opensubHash");
        segments.push(&hex_hash);
        segments.push(&file_idx.to_string());
    } else {
        return None;
    }
    Some((generation, url))
}

#[derive(serde::Deserialize)]
struct OpensubHashRpcResponse {
    result: Option<OpensubHashRpcResult>,
}

#[derive(serde::Deserialize)]
struct OpensubHashRpcResult {
    hash: String,
}

fn opensub_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|error| {
                tracing::debug!(%error, "could not configure opensubHash HTTP client; using defaults");
                reqwest::Client::new()
            })
    })
}

async fn fetch_opensub_hash(url: &Url) -> Option<String> {
    let response = match opensub_http_client().get(url.clone()).send().await {
        Ok(resp) => resp,
        Err(error) => {
            tracing::debug!(
                url = %core_env::sanitized_url_for_log(url.as_str()),
                %error,
                "optional opensubHash request failed"
            );
            return None;
        }
    };
    if !response.status().is_success() {
        return None;
    }
    let payload = response.json::<OpensubHashRpcResponse>().await.ok()?;
    let hash = payload.result?.hash.trim().to_owned();
    (!hash.is_empty()).then_some(hash)
}

#[derive(PartialEq)]
enum SkipSegmentChange {
    Unchanged,
    Hidden,
    Shown(TidbSegment),
}

fn recompute_skip_state(
    state: &mut PlayerSessionState,
    position_secs: f64,
    visibility: TidbVisibility,
) -> (Option<Vec<PlayerSkipSegmentView>>, SkipSegmentChange) {
    let inputs = (state.last_duration_secs.to_bits(), visibility);
    let timeline_update = if !state.skip_inputs_dirty && state.last_skip_inputs == Some(inputs) {
        None
    } else {
        let effective = resolve_effective_skip_segments_with_visibility(
            &state.tidb_segments,
            state.upstream_intro_outro.as_ref(),
            state.last_duration_secs,
            visibility,
        );
        let views = build_timeline_segment_views(&effective);
        let update = if state.last_emitted_timeline_segments == views {
            None
        } else {
            state.last_emitted_timeline_segments.clone_from(&views);
            Some(views)
        };
        state.effective_skip_segments = effective;
        state.last_skip_inputs = Some(inputs);
        state.skip_inputs_dirty = false;
        update
    };
    let next_skip =
        theintrodb::check_active_segment(position_secs, &state.effective_skip_segments).cloned();
    let skip_change = if next_skip == state.active_skip_segment {
        SkipSegmentChange::Unchanged
    } else {
        state.active_skip_segment.clone_from(&next_skip);
        next_skip.map_or(SkipSegmentChange::Hidden, SkipSegmentChange::Shown)
    };
    (timeline_update, skip_change)
}

fn refresh_meta_update(
    state: &mut PlayerSessionState,
    duration_i64: i64,
) -> Option<(String, Option<String>, Option<String>, i64)> {
    if state.active_title.is_empty() {
        return None;
    }
    let meta_key = (
        state.active_title.clone(),
        state.active_cover_url.clone(),
        duration_i64,
    );
    state.last_emitted_meta_key = Some(meta_key);
    Some((
        state.active_title.clone(),
        state.active_cover_url.clone(),
        state.active_fallback_cover_url.clone(),
        duration_i64,
    ))
}

fn emit_skip_segment(ui: &UiHandle, change: SkipSegmentChange) {
    match change {
        SkipSegmentChange::Unchanged => {}
        SkipSegmentChange::Shown(seg) => ui.emit(UiEvent::PlayerSkipSegment {
            visible: true,
            label: skip_segment_label(&seg.segment_type).to_owned(),
        }),
        SkipSegmentChange::Hidden => ui.emit(UiEvent::PlayerSkipSegment {
            visible: false,
            label: String::new(),
        }),
    }
}

enum SleepEofAction {
    StopAndClose,
    AdvanceToLastEpisode,
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "media duration in whole seconds fits comfortably inside i64"
)]
fn duration_to_i64(seconds: f64) -> i64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        0
    } else if seconds >= i64::MAX as f64 {
        i64::MAX
    } else {
        seconds.round() as i64
    }
}

fn resolve_display_title(player: &Player, selected: &Selected) -> String {
    let meta_item = player
        .meta_item
        .as_ref()
        .and_then(|res| res.content.as_ref())
        .and_then(Loadable::ready);
    if let Some(meta) = meta_item {
        let base = meta.preview.name.trim();
        if let Some(info) = player.series_info.as_ref() {
            let video_id = selected
                .stream_request
                .as_ref()
                .map(|req| req.path.id.as_str());
            let ep_title = video_id
                .and_then(|id| meta.videos.iter().find(|v| v.id == id))
                .map(|v| v.title.trim())
                .filter(|t| !t.is_empty() && *t != base);
            if let Some(ep_title) = ep_title {
                return format!("{base} - {ep_title} ({}x{})", info.season, info.episode);
            }
            return format!("{base} ({}x{})", info.season, info.episode);
        }
        if !base.is_empty() {
            return base.to_owned();
        }
    }
    selected
        .stream
        .name
        .as_deref()
        .or_else(|| player.library_item.as_ref().map(|item| item.name.as_str()))
        .unwrap_or("")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use stremio_core::types::{
        addon::{ResourcePath, ResourceRequest},
        library::{LibraryItem, LibraryItemState},
        resource::{
            MetaItemBehaviorHints, SeriesInfo, Stream, StreamBehaviorHints, StreamProxyHeaders,
            StreamSource,
        },
    };

    use super::*;

    #[test]
    fn next_episode_prompt_timing_follows_the_active_profile() {
        let mut settings = ProfileSettings {
            binge_watching: true,
            next_video_notification_duration: 45_000,
            ..Default::default()
        };
        assert_eq!(build_subtitle_style(&settings).next_video_popup_seconds, 45);
        settings.binge_watching = false;
        assert_eq!(build_subtitle_style(&settings).next_video_popup_seconds, 0);
    }

    fn http_selected(url: &str, headers: Option<HashMap<String, String>>) -> Selected {
        Selected {
            stream: Stream {
                source: StreamSource::Url {
                    url: Url::parse(url).expect("valid url"),
                },
                behavior_hints: StreamBehaviorHints {
                    proxy_headers: headers.map(|request| StreamProxyHeaders {
                        request,
                        response: HashMap::new(),
                    }),
                    ..Default::default()
                },
                ..Default::default()
            },
            stream_request: None,
            meta_request: None,
            subtitles_path: None,
        }
    }

    #[test]
    fn resolve_direct_http_keeps_url_off_proxy_and_forwards_valid_headers() {
        let mut headers = HashMap::new();
        headers.insert("Authorization".to_owned(), "Bearer sekrit".to_owned());
        headers.insert("Bad\r\nHeader".to_owned(), "nope".to_owned());
        headers.insert("X-Inject".to_owned(), "a\nb".to_owned());
        headers.insert("Referer".to_owned(), "https://example.com".to_owned());

        let selected = http_selected(
            "https://cdn.example/video.mkv?token=topsecret",
            Some(headers),
        );
        let server_url = Url::parse("http://127.0.0.1:11470").expect("valid server url");
        let resolved = resolve_stream(&selected, Some(&server_url)).expect("direct url resolves");

        assert_eq!(
            resolved.url,
            "https://cdn.example/video.mkv?token=topsecret"
        );
        assert_eq!(resolved.http_headers.len(), 2);
        assert_eq!(resolved.http_headers[0].name, "Authorization");
        assert_eq!(resolved.http_headers[1].name, "Referer");

        let debug_str = format!("{resolved:?}");
        assert!(!debug_str.contains("topsecret"), "{debug_str}");
        assert!(!debug_str.contains("sekrit"), "{debug_str}");
    }

    #[test]
    fn resolve_direct_plain_http_does_not_forward_origin_credentials() {
        let mut headers = HashMap::new();
        headers.insert("Authorization".to_owned(), "Bearer sekrit".to_owned());
        headers.insert("Referer".to_owned(), "https://example.com".to_owned());
        let selected = http_selected("http://cdn.example/video.mkv", Some(headers));
        let resolved = resolve_stream(&selected, None).expect("plain http resolves");
        assert_eq!(resolved.http_headers.len(), 0);
    }

    #[test]
    fn addon_urls_reject_non_public_hosts_for_media_and_subtitles() {
        for blocked in [
            "http://127.0.0.1:11470/video.mkv",
            "http://localhost:8080/video.mkv",
            "http://sub.localhost/video.mkv",
            "http://10.0.0.5/video.mkv",
            "http://192.168.1.10/video.mkv",
            "http://169.254.169.254/latest/meta-data",
            "http://[::1]/video.mkv",
            "http://[fd00::1]/video.mkv",
        ] {
            let selected = http_selected(blocked, None);
            assert!(
                resolve_stream(&selected, None).is_err(),
                "{blocked} should be rejected"
            );
        }

        let private_sub = Subtitles {
            id: "bad-host".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("http://127.0.0.1/secret.srt").expect("valid url"),
            label: None,
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let public_sub = Subtitles {
            id: "ok-public".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("https://subs.example/ok.srt").expect("valid url"),
            label: None,
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let player = Player {
            selected: Some(Selected {
                stream: Stream {
                    subtitles: vec![private_sub, public_sub],
                    ..Default::default()
                },
                stream_request: None,
                meta_request: None,
                subtitles_path: None,
            }),
            ..Default::default()
        };
        let collected = collect_subtitles(&player);
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].url, "https://subs.example/ok.srt");
    }

    #[test]
    fn resolve_torrent_uses_local_server_and_requires_server_url() {
        let selected = Selected {
            stream: Stream {
                source: StreamSource::Torrent {
                    info_hash: [0xAB; 20],
                    file_idx: Some(2),
                    announce: vec!["tracker:udp://tracker.example:80".to_owned()],
                    file_must_include: vec![],
                },
                ..Default::default()
            },
            stream_request: None,
            meta_request: None,
            subtitles_path: None,
        };
        assert!(resolve_stream(&selected, None).is_err());

        let server_url = Url::parse("http://127.0.0.1:11470").expect("valid server url");
        let resolved = resolve_stream(&selected, Some(&server_url)).expect("torrent resolves");
        assert!(resolved.url.starts_with("http://127.0.0.1:11470/"));
        assert!(resolved.url.contains("/2"));
        assert_eq!(resolved.http_headers, []);
    }

    #[test]
    fn resolve_rejects_external_frame_magnet_and_empty_sources() {
        let server_url = Url::parse("http://127.0.0.1:11470").expect("valid server url");
        let cases = [
            StreamSource::Url {
                url: Url::parse("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567")
                    .expect("valid magnet"),
            },
            StreamSource::External {
                external_url: Some(Url::parse("https://example.com").expect("valid url")),
                android_tv_url: None,
                tizen_url: None,
                webos_url: None,
            },
            StreamSource::PlayerFrame {
                player_frame_url: Url::parse("https://example.com/embed").expect("valid url"),
            },
            StreamSource::None,
        ];
        for source in cases {
            let selected = Selected {
                stream: Stream {
                    source,
                    ..Default::default()
                },
                stream_request: None,
                meta_request: None,
                subtitles_path: None,
            };
            assert!(resolve_stream(&selected, Some(&server_url)).is_err());
        }
    }

    #[test]
    fn resume_offset_matches_video_id_and_skips_completed_items() {
        let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("valid url");
        let selected = Selected {
            stream: Stream::default(),
            stream_request: Some(ResourceRequest::new(
                base,
                ResourcePath::without_extra("stream", "series", "tt123:1:2"),
            )),
            meta_request: None,
            subtitles_path: None,
        };
        let mut player = Player {
            library_item: Some(LibraryItem {
                id: "tt123".to_owned(),
                name: "Show".to_owned(),
                r#type: "series".to_owned(),
                poster: None,
                poster_shape: stremio_core::types::resource::PosterShape::default(),
                removed: false,
                temp: false,
                ctime: None,
                mtime: Utc::now(),
                state: LibraryItemState {
                    video_id: Some("tt123:1:2".to_owned()),
                    time_offset: 120_000,
                    duration: 2_400_000,
                    ..Default::default()
                },
                behavior_hints: MetaItemBehaviorHints::default(),
            }),
            ..Default::default()
        };
        assert!((resolve_resume_offset_secs(&player, &selected) - 120.0).abs() < 0.001);

        // Wrong episode must start at 0.
        player.library_item.as_mut().expect("item").state.video_id = Some("tt123:1:1".to_owned());
        assert_eq!(resolve_resume_offset_secs(&player, &selected), 0.0);

        // Completed item past credits threshold must restart at 0.
        let state = &mut player.library_item.as_mut().expect("item").state;
        state.video_id = Some("tt123:1:2".to_owned());
        state.time_offset = 2_350_000;
        assert_eq!(resolve_resume_offset_secs(&player, &selected), 0.0);
    }

    #[test]
    fn progress_tracker_enforces_forward_monotonicity_and_seek_reset() {
        let mut tracker = PlaybackProgressTracker::default();
        assert_eq!(tracker.record_time_changed(0), Some(0));
        assert_eq!(tracker.record_time_changed(500), None);
        assert_eq!(tracker.record_time_changed(1_000), Some(1_000));
        // Backward glitch without seek is ignored.
        assert_eq!(tracker.record_time_changed(800), None);
        // Explicit seek resets the floor so forward playback after seeking back reports cleanly.
        tracker.record_seek(200);
        assert_eq!(tracker.record_time_changed(700), None);
        assert_eq!(tracker.record_time_changed(1_200), Some(1_200));
    }

    #[test]
    fn collect_subtitles_deduplicates_by_url_and_formats_labels() {
        let sub_a = Subtitles {
            id: "1".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("https://subs.example/a.srt").expect("valid url"),
            label: Some("English SDH".to_owned()),
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let sub_dup = Subtitles {
            id: "2".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("https://subs.example/a.srt").expect("valid url"),
            label: Some("Duplicate".to_owned()),
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let sub_b = Subtitles {
            id: "3".to_owned(),
            lang: "spa".to_owned(),
            url: Url::parse("https://subs.example/b.srt").expect("valid url"),
            label: None,
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let base = Url::parse("https://example.com/manifest.json").expect("valid url");
        let player = Player {
            selected: Some(Selected {
                stream: Stream {
                    subtitles: vec![sub_a],
                    ..Default::default()
                },
                stream_request: None,
                meta_request: None,
                subtitles_path: None,
            }),
            subtitles: vec![stremio_core::models::common::ResourceLoadable {
                request: ResourceRequest::new(
                    base,
                    ResourcePath::without_extra("subtitles", "movie", "tt1"),
                ),
                content: Some(Loadable::Ready(vec![sub_dup, sub_b])),
            }],
            ..Default::default()
        };

        let collected = collect_subtitles(&player);
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0].label, "English SDH");
        assert_eq!(collected[1].label, "spa");
    }

    #[test]
    fn addon_urls_reject_non_http_schemes_for_media_and_subtitles() {
        let disallowed_media = Selected {
            stream: Stream {
                source: StreamSource::Url {
                    url: Url::parse("file:///etc/passwd").expect("valid file url"),
                },
                ..Default::default()
            },
            stream_request: None,
            meta_request: None,
            subtitles_path: None,
        };
        assert!(resolve_stream(&disallowed_media, None).is_err());

        let file_sub = Subtitles {
            id: "bad-1".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("file:///tmp/secret.srt").expect("valid file url"),
            label: None,
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let http_sub = Subtitles {
            id: "ok-1".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("https://subs.example/ok.srt").expect("valid url"),
            label: Some("English".to_owned()),
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        };
        let player = Player {
            selected: Some(Selected {
                stream: Stream {
                    subtitles: vec![file_sub, http_sub],
                    ..Default::default()
                },
                stream_request: None,
                meta_request: None,
                subtitles_path: None,
            }),
            ..Default::default()
        };
        let collected = collect_subtitles(&player);
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].url, "https://subs.example/ok.srt");
    }

    #[test]
    fn tidb_target_parses_imdb_and_tmdb_ids() {
        let base = Url::parse("https://example.com/manifest.json").expect("valid url");
        let imdb_sel = Selected {
            stream: Stream::default(),
            stream_request: None,
            meta_request: Some(ResourceRequest::new(
                base.clone(),
                ResourcePath::without_extra("meta", "series", "tt0944947"),
            )),
            subtitles_path: None,
        };
        let target = extract_tidb_target(
            &imdb_sel,
            Some(&SeriesInfo {
                season: 1,
                episode: 3,
            }),
        )
        .expect("imdb target");
        assert_eq!(target.id_type, "imdb_id");
        assert_eq!(target.media_id, "tt0944947");
        assert_eq!(target.season, Some(1));
        assert_eq!(target.episode, Some(3));

        let tmdb_sel = Selected {
            stream: Stream::default(),
            stream_request: None,
            meta_request: Some(ResourceRequest::new(
                base,
                ResourcePath::without_extra("meta", "movie", "tmdb:550"),
            )),
            subtitles_path: None,
        };
        let tmdb_target = extract_tidb_target(&tmdb_sel, None).expect("tmdb target");
        assert_eq!(tmdb_target.id_type, "tmdb_id");
        assert_eq!(tmdb_target.media_id, "550");
        assert_eq!(skip_segment_label("credits"), "Skip Credits");
    }

    #[test]
    fn diagnostics_report_redacts_urls_headers_and_local_paths() {
        let raw = concat!(
            "renderer: gpu-next\n",
            "hwdec: vaapi,vaapi-copy\n",
            "stream: https://user:pass@cdn.example.com/private/movie.mkv?token=secret123\n",
            "local: file:///home/alice/Videos/secret.mkv\n",
            "raw_path: /home/alice/Movies/test.mkv\n",
            "win_path: C:\\Users\\Alice\\Videos\\clip.mkv\n",
            "Authorization: Bearer supersecret\n",
            "Cookie: session=abc\n",
            "magnet: magnet:?xt=urn:btih:deadbeef\n",
        );
        let scrubbed = sanitize_player_diagnostics_report(raw);
        assert!(scrubbed.contains("renderer: gpu-next"), "{scrubbed}");
        assert!(scrubbed.contains("hwdec: vaapi,vaapi-copy"), "{scrubbed}");
        assert!(!scrubbed.contains("secret123"), "{scrubbed}");
        assert!(!scrubbed.contains("pass@"), "{scrubbed}");
        assert!(!scrubbed.contains("/home/alice"), "{scrubbed}");
        assert!(!scrubbed.contains("C:\\Users\\Alice"), "{scrubbed}");
        assert!(!scrubbed.contains("supersecret"), "{scrubbed}");
        assert!(!scrubbed.contains("session=abc"), "{scrubbed}");
        assert!(!scrubbed.contains("deadbeef"), "{scrubbed}");
        assert!(
            scrubbed.contains("https://cdn.example.com/<redacted>"),
            "{scrubbed}"
        );
        assert!(scrubbed.contains("file://<redacted>"), "{scrubbed}");
        assert!(scrubbed.contains("Authorization: <redacted>"), "{scrubbed}");
        assert!(scrubbed.contains("Cookie: <redacted>"), "{scrubbed}");
        assert!(scrubbed.contains("magnet:<redacted>"), "{scrubbed}");
    }

    #[test]
    fn write_diagnostics_report_persists_redacted_file() {
        let dir =
            std::env::temp_dir().join(format!("stremio-player-diag-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("valid timestamp");
        let path = write_diagnostics_report(
            &dir,
            "renderer: gpu-next\nurl: https://cdn.example.com/a/b?k=secret\n",
            now,
            1,
        )
        .expect("diagnostics write should succeed");
        let body = std::fs::read_to_string(&path).expect("diagnostics file should be readable");
        assert!(body.contains("renderer: gpu-next"));
        assert!(!body.contains("secret"));
        assert!(
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("player-diagnostics-"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct RecordingSink(Arc<Mutex<Vec<UiEvent>>>);

    impl crate::ui::UiSink for RecordingSink {
        fn send(&self, event: UiEvent) {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(event);
        }

        fn quit(&self) {}
    }

    type TestHarness = (
        PlayerController,
        Arc<Runtime<DesktopEnv, AppModel>>,
        Arc<Mutex<Vec<UiEvent>>>,
        NavigationController,
    );

    fn test_harness(
        profile: stremio_core::types::profile::Profile,
        meta_item: Option<MetaItem>,
        next_video: Option<stremio_core::types::resource::Video>,
        next_stream: Option<Stream>,
        selected: Option<Selected>,
    ) -> TestHarness {
        let uid = profile.uid();
        let bucket = stremio_core::types::content_settings::ContentSettingsBucket::new(uid);
        let mut model = crate::app_model::test_model(profile, bucket);
        model.player.selected = selected;
        if let Some(meta) = meta_item {
            let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("url");
            model.player.meta_item = Some(stremio_core::models::common::ResourceLoadable {
                request: ResourceRequest::new(
                    base,
                    ResourcePath::without_extra("meta", &meta.preview.r#type, &meta.preview.id),
                ),
                content: Some(Loadable::Ready(meta)),
            });
        }
        model.player.next_video = next_video;
        model.player.next_stream = next_stream;

        let (runtime, rx) = Runtime::<DesktopEnv, AppModel>::new(model, vec![], 1_000);
        // Keep the receiver open so runtime emissions do not panic on send.
        std::mem::forget(rx);
        let runtime = Arc::new(runtime);
        let events = Arc::new(Mutex::new(Vec::new()));
        let ui = UiHandle::new(RecordingSink(Arc::clone(&events)));
        let navigation = NavigationController::new(0);
        let media_session = Arc::new(MediaSession::new(Box::new(|_| {})));
        let controller =
            PlayerController::new(Arc::clone(&runtime), navigation.clone(), ui, media_session);
        (controller, runtime, events, navigation)
    }

    fn take_events(events: &Arc<Mutex<Vec<UiEvent>>>) -> Vec<UiEvent> {
        let mut guard = events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *guard)
    }

    fn series_meta(
        id: &str,
        name: &str,
        videos: Vec<stremio_core::types::resource::Video>,
    ) -> MetaItem {
        use stremio_core::types::resource::MetaItemPreview;
        MetaItem {
            preview: MetaItemPreview {
                id: id.to_owned(),
                r#type: "series".to_owned(),
                name: name.to_owned(),
                poster: None,
                background: None,
                logo: None,
                description: None,
                release_info: None,
                runtime: None,
                released: None,
                poster_shape: stremio_core::types::resource::PosterShape::default(),
                links: vec![],
                trailer_streams: vec![],
                behavior_hints: MetaItemBehaviorHints::default(),
            },
            videos,
        }
    }

    fn episode_video(
        id: &str,
        title: &str,
        season: u32,
        episode: u32,
        released: Option<DateTime<Utc>>,
    ) -> stremio_core::types::resource::Video {
        stremio_core::types::resource::Video {
            id: id.to_owned(),
            title: title.to_owned(),
            released,
            overview: None,
            thumbnail: None,
            streams: vec![],
            series_info: Some(SeriesInfo { season, episode }),
            epg_info: None,
            trailer_streams: vec![],
        }
    }

    #[test]
    fn resolve_ftp_routes_through_server_and_header_smuggling_is_dropped() {
        let server_url = Url::parse("http://127.0.0.1:11470").expect("valid server url");
        let ftp = http_selected("ftp://files.example.com/movie.mkv", None);
        assert!(resolve_stream(&ftp, None).is_err());
        let resolved_ftp =
            resolve_stream(&ftp, Some(&server_url)).expect("ftp resolves via server");
        assert!(
            resolved_ftp.url.starts_with("http://127.0.0.1:11470/"),
            "unexpected ftp url: {}",
            resolved_ftp.url
        );

        let ftps = http_selected("ftps://files.example.com/movie.mkv", None);
        assert!(resolve_stream(&ftps, None).is_err());

        let mut headers = HashMap::new();
        headers.insert("X-Colon:Evil".to_owned(), "nope".to_owned());
        headers.insert("   ".to_owned(), "empty-name".to_owned());
        headers.insert(
            "  Referer  ".to_owned(),
            "  https://example.com  ".to_owned(),
        );
        let http = http_selected("https://cdn.example/video.mkv", Some(headers));
        let resolved = resolve_stream(&http, Some(&server_url)).expect("http resolves");
        assert_eq!(
            resolved.http_headers,
            vec![PlayerHttpHeaderView {
                name: "Referer".to_owned(),
                value: "https://example.com".to_owned(),
            }]
        );
    }

    #[test]
    fn secs_to_millis_clamps_invalid_negative_and_overflow_values() {
        assert_eq!(secs_to_millis(f64::NAN), 0);
        assert_eq!(secs_to_millis(f64::INFINITY), 0);
        assert_eq!(secs_to_millis(f64::NEG_INFINITY), 0);
        assert_eq!(secs_to_millis(-0.0), 0);
        assert_eq!(secs_to_millis(-2.5), 0);
        assert_eq!(secs_to_millis(12.3456), 12_346);
        assert_eq!(secs_to_millis(f64::MAX), u64::MAX);
    }

    #[test]
    fn resume_offset_skips_live_resumes_unknown_duration_and_respects_exact_threshold() {
        let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("valid url");
        let selected = Selected {
            stream: Stream::default(),
            stream_request: Some(ResourceRequest::new(
                base,
                ResourcePath::without_extra("stream", "series", "tt123:1:2"),
            )),
            meta_request: None,
            subtitles_path: None,
        };
        let make_player = |r#type: &str, time_offset: u64, duration: u64| Player {
            library_item: Some(LibraryItem {
                id: "tt123".to_owned(),
                name: "Item".to_owned(),
                r#type: r#type.to_owned(),
                poster: None,
                poster_shape: stremio_core::types::resource::PosterShape::default(),
                removed: false,
                temp: false,
                ctime: None,
                mtime: Utc::now(),
                state: LibraryItemState {
                    video_id: Some("tt123:1:2".to_owned()),
                    time_offset,
                    duration,
                    ..Default::default()
                },
                behavior_hints: MetaItemBehaviorHints::default(),
            }),
            ..Default::default()
        };

        // Live channels must never resume from a stored offset.
        assert_eq!(
            resolve_resume_offset_secs(&make_player("tv", 90_000, 3_600_000), &selected),
            0.0
        );
        // Unknown duration (0) must still resume rather than being treated as finished.
        assert_eq!(
            resolve_resume_offset_secs(&make_player("series", 90_000, 0), &selected),
            90.0
        );
        // Exact credits threshold boundary: equal still resumes, +1ms resets to 0.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::as_conversions,
            reason = "Positive finite threshold derived from constant duration in tests"
        )]
        let threshold_ms = (1_000_000.0 * CREDITS_THRESHOLD_COEF) as u64;
        #[expect(
            clippy::cast_precision_loss,
            clippy::as_conversions,
            reason = "Converting small millisecond test value to seconds"
        )]
        let threshold_secs = threshold_ms as f64 / 1_000.0;
        assert_eq!(
            resolve_resume_offset_secs(&make_player("series", threshold_ms, 1_000_000), &selected),
            threshold_secs
        );
        assert_eq!(
            resolve_resume_offset_secs(
                &make_player("series", threshold_ms + 1, 1_000_000),
                &selected
            ),
            0.0
        );
    }

    #[test]
    fn episode_selector_handles_specials_upcoming_and_filtered_index() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).expect("ts");
        let past = DateTime::from_timestamp(1_600_000_000, 0);
        let future = DateTime::from_timestamp(1_800_000_000, 0);
        let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("url");
        let selected = Selected {
            stream: Stream::default(),
            stream_request: Some(ResourceRequest::new(
                base.clone(),
                ResourcePath::without_extra("stream", "series", "tt10:1:2"),
            )),
            meta_request: Some(ResourceRequest::new(
                base.clone(),
                ResourcePath::without_extra("meta", "series", "tt10"),
            )),
            subtitles_path: None,
        };
        let meta = series_meta(
            "tt10",
            "Show",
            vec![
                episode_video("tt10:0:1", "Special", 0, 1, past),
                episode_video("tt10:1:1", "Ep 1", 1, 1, past),
                episode_video("tt10:1:2", "Ep 2", 1, 2, past),
                episode_video("tt10:1:3", "Future", 1, 3, future),
            ],
        );
        let mut watched = LibraryItemState::default().watched_bitfield(&meta.videos);
        watched.set_video("tt10:1:1", true);
        watched.set_video("tt10:1:2", true);

        let player = Player {
            selected: Some(selected),
            meta_item: Some(stremio_core::models::common::ResourceLoadable {
                request: ResourceRequest::new(
                    base,
                    ResourcePath::without_extra("meta", "series", "tt10"),
                ),
                content: Some(Loadable::Ready(meta)),
            }),
            next_video: Some(episode_video("tt10:1:3", "   ", 1, 3, future)),
            watched: Some(watched),
            ..Default::default()
        };

        let view = build_episode_selector(&player, now).expect("selector");
        // Default season skips specials (0) when season 1 exists.
        assert_eq!(view.active_season, 1);
        assert_eq!(view.seasons, vec![0, 1]);
        // Index is relative to season 1 (Ep 2 is index 1, not index 2).
        assert_eq!(view.active_episode_idx, 1);
        // Future episode is not playable and does not prevent season from counting as watched.
        assert!(view.active_season_watched);
        assert!(!view.episodes[2].can_play);
        assert!(view.episodes[2].is_upcoming);
        // Blank next-episode title omits the separator dash.
        assert_eq!(view.next_episode_title, "S1E3");
    }

    #[test]
    fn diagnostics_report_truncates_redacts_case_insensitively_and_keeps_empty_keys() {
        let raw = concat!(
            "X-API-KEY: topsecretkey\n",
            "TIDB_API_KEY: anothersecret\n",
            "Proxy-Authorization: Basic abc123\n",
            "Authorization: \n",
            "hint: (\"https://cdn.example.com/a/b?token=xyz\",)\n",
        );
        let scrubbed = sanitize_player_diagnostics_report(raw);
        assert!(scrubbed.contains("X-API-KEY: <redacted>"), "{scrubbed}");
        assert!(scrubbed.contains("TIDB_API_KEY: <redacted>"), "{scrubbed}");
        assert!(
            scrubbed.contains("Proxy-Authorization: <redacted>"),
            "{scrubbed}"
        );
        assert!(!scrubbed.contains("topsecretkey"));
        assert!(!scrubbed.contains("anothersecret"));
        assert!(!scrubbed.contains("abc123"));
        assert!(!scrubbed.contains("token=xyz"));
        assert!(scrubbed.contains("(\"https://cdn.example.com/<redacted>\",)"));
        assert!(
            scrubbed.lines().any(|line| line == "Authorization:"),
            "{scrubbed}"
        );

        let oversized = "line=ok\n".repeat(10_000);
        let truncated = sanitize_player_diagnostics_report(&oversized);
        assert!(truncated.ends_with("\n<truncated>\n"));
        assert!(truncated.len() <= MAX_DIAGNOSTICS_REPORT_BYTES + 32);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Exercises stale generation, resync, and unload transitions on one controller"
    )]
    fn player_controller_ignores_stale_generations_and_handles_resync_and_unload() {
        let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("url");
        let sel_a = http_selected("https://cdn.example/a.mkv", None);
        let mut sel_b = http_selected("https://cdn.example/b.mkv", None);
        sel_b.stream.subtitles.push(Subtitles {
            id: "sub1".to_owned(),
            lang: "eng".to_owned(),
            url: Url::parse("https://subs.example/en.srt").expect("url"),
            label: Some("English".to_owned()),
            sub_group: None,
            sub_group_offset: None,
            fonts: vec![],
        });
        let settings = ProfileSettings::default();
        let (controller, _runtime, events, _nav) = test_harness(
            stremio_core::types::profile::Profile::default(),
            None,
            None,
            None,
            None,
        );

        // Idle calls with generation 0 must be ignored and must not emit clear events.
        controller.report_position(0, 10.0, 100.0);
        controller.report_error(0, "should ignore");
        controller.report_ended(0);
        controller.sync_from_model(&Player::default(), None, &settings);
        let idle_events = take_events(&events);
        assert!(
            !idle_events.iter().any(|e| matches!(
                e,
                UiEvent::PlayerError(_) | UiEvent::PlayerSkipSegment { .. }
            )),
            "unexpected idle events: {idle_events:?}"
        );

        // First load -> generation 1.
        let mut player = Player {
            selected: Some(sel_a),
            ..Default::default()
        };
        controller.sync_from_model(&player, None, &settings);
        let first_events = take_events(&events);
        let gen_a = first_events
            .iter()
            .find_map(|e| match e {
                UiEvent::PlayerLoadMedia(view) => Some(view.generation),
                _ => None,
            })
            .expect("initial load media event");
        assert_eq!(gen_a, 1);

        // Same selected re-sync with added subtitle updates subtitles without reloading.
        let mut player_resync = player.clone();
        player_resync.subtitles = vec![stremio_core::models::common::ResourceLoadable {
            request: ResourceRequest::new(
                base,
                ResourcePath::without_extra("subtitles", "movie", "tt1"),
            ),
            content: Some(Loadable::Ready(vec![Subtitles {
                id: "s1".to_owned(),
                lang: "spa".to_owned(),
                url: Url::parse("https://subs.example/es.srt").expect("url"),
                label: None,
                sub_group: None,
                sub_group_offset: None,
                fonts: vec![],
            }])),
        }];
        controller.sync_from_model(&player_resync, None, &settings);
        let resync_events = take_events(&events);
        assert!(
            !resync_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerLoadMedia(_)))
        );
        assert!(
            resync_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSubtitlesUpdated(subs) if subs.len() == 1))
        );

        // Second load -> generation 2; stale reports for gen 1 must not mutate state or emit errors.
        player.selected = Some(sel_b);
        controller.sync_from_model(&player, None, &settings);
        let second_events = take_events(&events);
        let gen_b = second_events
            .iter()
            .find_map(|e| match e {
                UiEvent::PlayerLoadMedia(view) => Some(view.generation),
                _ => None,
            })
            .expect("second load media event");
        assert_eq!(gen_b, 2);

        controller.report_position(gen_a, 50.0, 200.0);
        controller.report_seek(gen_a, 60.0, 200.0);
        controller.report_paused(gen_a, PlaybackStatus::Paused);
        controller.report_error(gen_a, "stale boom");
        controller.report_ended(gen_a);
        let stale_events = take_events(&events);
        assert!(
            stale_events.is_empty(),
            "stale generation emitted events: {stale_events:?}"
        );
        {
            let state = controller
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert_eq!(state.last_position_secs, 0.0);
            assert_eq!(state.last_duration_secs, 0.0);
            assert!(!state.last_paused);
        }

        // Valid gen 2 position followed by invalid NaN/negative values keeps valid duration.
        controller.report_position(gen_b, 12.0, 300.0);
        controller.report_position(gen_b, f64::NAN, 100.0);
        controller.report_position(gen_b, -5.0, 100.0);
        controller.report_position(gen_b, 15.0, f64::NAN);
        {
            let state = controller
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert_eq!(state.last_position_secs, 15.0);
            assert_eq!(state.last_duration_secs, 300.0);
        }

        // Unload emits clear events once; second unload is silent.
        controller.report_unload();
        let unload_events = take_events(&events);
        assert!(
            unload_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSkipSegment { visible: false, .. }))
        );
        assert!(
            unload_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSleepTimerLabel(l) if l.is_empty()))
        );
        controller.report_unload();
        assert!(take_events(&events).is_empty());
    }

    #[test]
    fn report_ended_respects_end_of_current_and_end_of_next_sleep_timers() {
        let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("url");
        let sel = Selected {
            stream: http_selected("https://cdn.example/e1.mkv", None).stream,
            stream_request: Some(ResourceRequest::new(
                base.clone(),
                ResourcePath::without_extra("stream", "series", "tt99:1:1"),
            )),
            meta_request: Some(ResourceRequest::new(
                base,
                ResourcePath::without_extra("meta", "series", "tt99"),
            )),
            subtitles_path: Some(ResourcePath::without_extra(
                "subtitles",
                "series",
                "tt99:1:1",
            )),
        };
        let next_video = episode_video("tt99:1:2", "Second", 1, 2, None);
        let next_stream = http_selected("https://cdn.example/e2.mkv", None).stream;
        let meta = series_meta(
            "tt99",
            "MyShow",
            vec![
                episode_video("tt99:1:1", "First", 1, 1, None),
                next_video.clone(),
            ],
        );
        let mut profile = stremio_core::types::profile::Profile::default();
        profile.settings.binge_watching = true;

        // EndOfCurrent must stop and close WITHOUT advancing to next episode.
        {
            let (controller, _runtime, events, _nav) = test_harness(
                profile.clone(),
                Some(meta.clone()),
                Some(next_video.clone()),
                Some(next_stream.clone()),
                Some(sel.clone()),
            );
            let player = Player {
                selected: Some(sel.clone()),
                ..Default::default()
            };
            controller.sync_from_model(&player, None, &profile.settings);
            controller.set_sleep_mode(-1);
            let _ = take_events(&events);

            controller.report_ended(1);
            let eof_events = take_events(&events);
            assert!(
                eof_events
                    .iter()
                    .any(|e| matches!(e, UiEvent::PlayerExitPip))
            );
            assert!(
                eof_events
                    .iter()
                    .any(|e| matches!(e, UiEvent::PlayerCloseRequested { .. }))
            );
            assert!(
                eof_events
                    .iter()
                    .any(|e| matches!(e, UiEvent::PlayerSleepTimerLabel(l) if l.is_empty()))
            );
            assert!(
                !eof_events
                    .iter()
                    .any(|e| matches!(e, UiEvent::PlayerOpening(_))),
                "EndOfCurrent must not auto-advance: {eof_events:?}"
            );
        }

        // EndOfNext must step down to EndOfCurrent label AND open the next episode.
        {
            let (controller, _runtime, events, _nav) = test_harness(
                profile.clone(),
                Some(meta),
                Some(next_video),
                Some(next_stream),
                Some(sel.clone()),
            );
            let player = Player {
                selected: Some(sel),
                ..Default::default()
            };
            controller.sync_from_model(&player, None, &profile.settings);
            controller.set_sleep_mode(-2);
            let _ = take_events(&events);

            controller.report_ended(1);
            let eof_events = take_events(&events);
            assert!(eof_events.iter().any(|e| matches!(
                e,
                UiEvent::PlayerSleepTimerLabel(l) if *l == SleepMode::EndOfCurrent.label()
            )));
            assert!(eof_events.iter().any(|e| matches!(
                e,
                UiEvent::PlayerOpening(open) if open.active_video_id == "tt99:1:2" && open.clear_menus
            )));
        }
    }

    #[test]
    fn play_next_without_stream_falls_back_to_details_and_skip_segment_clears_once() {
        let base = Url::parse("https://v3-cinemeta.strem.io/manifest.json").expect("url");
        let sel = Selected {
            stream: http_selected("https://cdn.example/e1.mkv", None).stream,
            stream_request: Some(ResourceRequest::new(
                base.clone(),
                ResourcePath::without_extra("stream", "series", "tt77:1:1"),
            )),
            meta_request: Some(ResourceRequest::new(
                base,
                ResourcePath::without_extra("meta", "series", "tt77"),
            )),
            subtitles_path: None,
        };
        let next_video = episode_video("tt77:1:2", "Next", 1, 2, None);
        let (controller, _runtime, events, navigation) = test_harness(
            stremio_core::types::profile::Profile::default(),
            None,
            Some(next_video),
            None,
            Some(sel),
        );
        let _ = navigation.dispatch(NavigationIntent::OpenDetails {
            media_id: "tt77".to_owned(),
        });
        let _ = navigation.dispatch(NavigationIntent::OpenPlayer);

        controller.play_next_episode();
        let next_events = take_events(&events);
        assert!(next_events.iter().any(|e| matches!(
            e,
            UiEvent::PlayerEpisodeFallbackToDetails {
                episode_idx: -1,
                clear_episode_selector: true
            }
        )));
        assert!(!navigation.snapshot().show_player());

        // Skip segment returns end time once, emits hide, and clears so double-skip is a no-op.
        {
            let mut state = controller
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.active_skip_segment = Some(TidbSegment {
                segment_type: "intro".to_owned(),
                start_secs: 10.0,
                end_secs: 92.5,
            });
        }
        let _ = take_events(&events);
        assert_eq!(controller.skip_active_segment(), Some(92.5));
        assert_eq!(controller.skip_active_segment(), None);
        let skip_events = take_events(&events);
        assert!(
            skip_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSkipSegment { visible: false, .. }))
        );
    }

    #[test]
    fn media_control_events_map_seek_directions_and_absolute_position() {
        let (controller, _runtime, events, _nav) = test_harness(
            stremio_core::types::profile::Profile::default(),
            None,
            None,
            None,
            None,
        );
        controller.handle_media_control_event(&MediaControlEvent::Seek(SeekDirection::Backward));
        controller.handle_media_control_event(&MediaControlEvent::SeekBy(
            SeekDirection::Backward,
            std::time::Duration::from_secs(30),
        ));
        controller.handle_media_control_event(&MediaControlEvent::SetPosition(
            crate::media_session::MediaPosition(std::time::Duration::from_secs(42)),
        ));
        let recorded = take_events(&events);
        assert!(recorded.iter().any(|e| matches!(
            e,
            UiEvent::PlayerMediaCommand(PlayerMediaCommand::SeekRelativeSecs(d)) if (*d - (-10.0)).abs() < 0.001
        )));
        assert!(recorded.iter().any(|e| matches!(
            e,
            UiEvent::PlayerMediaCommand(PlayerMediaCommand::SeekRelativeSecs(d)) if (*d - (-30.0)).abs() < 0.001
        )));
        assert!(recorded.iter().any(|e| matches!(
            e,
            UiEvent::PlayerMediaCommand(PlayerMediaCommand::SeekAbsoluteSecs(p)) if (*p - 42.0).abs() < 0.001
        )));
    }

    #[test]
    fn tidb_precedence_and_upstream_intro_outro_fallback() {
        use stremio_core::types::player::IntroData;

        let cfg = config::AppConfig {
            tidb_show_intro: true,
            tidb_show_recap: true,
            tidb_show_credits: true,
            tidb_show_preview: true,
            ..config::AppConfig::default()
        };
        let upstream = IntroOutro {
            intro: Some(IntroData {
                from: 15_000,
                to: 95_000,
                duration: None,
            }),
            outro: Some(2_400_000),
        };
        let tidb = vec![TidbSegment {
            segment_type: "intro".to_owned(),
            start_secs: 10.0,
            end_secs: 90.0,
        }];

        // Primary source wins; upstream intro/outro is NOT merged.
        let primary = resolve_effective_skip_segments(&tidb, Some(&upstream), 2_500.0, &cfg);
        assert_eq!(primary.len(), 1);
        assert_eq!(primary[0].segment_type, "intro");
        assert!((primary[0].start_secs - 10.0).abs() < 0.001);

        // Even when the user hides TheIntroDB's returned category, upstream does not sneak in.
        let mut hide_intro = cfg.clone();
        hide_intro.tidb_show_intro = false;
        assert_eq!(
            resolve_effective_skip_segments(&tidb, Some(&upstream), 2_500.0, &hide_intro),
            []
        );

        // When TheIntroDB is empty, upstream activates cleanly as fallback.
        let fallback = resolve_effective_skip_segments(&[], Some(&upstream), 2_500.0, &cfg);
        assert_eq!(fallback.len(), 2);
        assert_eq!(fallback[0].segment_type, "intro");
        assert!((fallback[0].start_secs - 15.0).abs() < 0.001);
        assert!((fallback[0].end_secs - 95.0).abs() < 0.001);
        assert_eq!(fallback[1].segment_type, "credits");
        assert!((fallback[1].start_secs - 2_400.0).abs() < 0.001);
        assert!((fallback[1].end_secs - 2_500.0).abs() < 0.001);

        // When TheIntroDB contains only invalid/degenerate segments, upstream fallback activates.
        let bad_tidb = vec![
            TidbSegment {
                segment_type: "intro".to_owned(),
                start_secs: f64::NAN,
                end_secs: 30.0,
            },
            TidbSegment {
                segment_type: "recap".to_owned(),
                start_secs: 50.0,
                end_secs: 50.0,
            },
            TidbSegment {
                segment_type: "credits".to_owned(),
                start_secs: 2_600.0,
                end_secs: 2_700.0,
            },
        ];
        let fallback_after_bad =
            resolve_effective_skip_segments(&bad_tidb, Some(&upstream), 2_500.0, &cfg);
        assert_eq!(fallback_after_bad.len(), 2);
        assert_eq!(fallback_after_bad[0].segment_type, "intro");

        // Unknown duration drops outro (no valid end bound) while keeping finite intro.
        let unknown_dur = resolve_effective_skip_segments(&[], Some(&upstream), 0.0, &cfg);
        assert_eq!(unknown_dur.len(), 1);
        assert_eq!(unknown_dur[0].segment_type, "intro");

        // Per-category toggle filters upstream fallback consistently.
        let mut hide_credits = cfg;
        hide_credits.tidb_show_credits = false;
        let filtered =
            resolve_effective_skip_segments(&[], Some(&upstream), 2_500.0, &hide_credits);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].segment_type, "intro");
    }

    #[test]
    fn skip_segment_clamping_filtering_and_timeline_views() {
        let cfg = config::AppConfig {
            tidb_show_intro: true,
            tidb_show_recap: false,
            tidb_show_credits: true,
            tidb_show_preview: true,
            ..config::AppConfig::default()
        };
        let raw = vec![
            TidbSegment {
                segment_type: "credits".to_owned(),
                start_secs: 90.0,
                end_secs: 150.0,
            },
            TidbSegment {
                segment_type: "intro".to_owned(),
                start_secs: -5.0,
                end_secs: 25.0,
            },
            TidbSegment {
                segment_type: "recap".to_owned(),
                start_secs: 0.0,
                end_secs: 15.0,
            },
            TidbSegment {
                segment_type: "preview".to_owned(),
                start_secs: 30.0,
                end_secs: 20.0,
            },
            TidbSegment {
                segment_type: "preview".to_owned(),
                start_secs: f64::NEG_INFINITY,
                end_secs: 40.0,
            },
            TidbSegment {
                segment_type: "preview".to_owned(),
                start_secs: 40.0,
                end_secs: f64::INFINITY,
            },
        ];
        let resolved = resolve_effective_skip_segments(&raw, None, 100.0, &cfg);
        let views = build_timeline_segment_views(&resolved);
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].kind, "intro");
        assert_eq!(views[0].label, "Intro");
        assert_eq!(views[0].start_secs, 0.0);
        assert_eq!(views[0].end_secs, 25.0);
        assert_eq!(views[1].kind, "credits");
        assert_eq!(views[1].label, "Credits");
        assert_eq!(views[1].start_secs, 90.0);
        assert_eq!(views[1].end_secs, 100.0);
    }

    #[test]
    fn opensub_hash_target_matches_server_route_and_video_params_builder() {
        let server_url = Url::parse("http://127.0.0.1:11470/").expect("valid server url");
        let torrent = Selected {
            stream: Stream {
                source: StreamSource::Torrent {
                    info_hash: [0xAB; 20],
                    file_idx: Some(3),
                    announce: vec![],
                    file_must_include: vec![],
                },
                behavior_hints: StreamBehaviorHints {
                    filename: Some("  Episode.01.mkv  ".to_owned()),
                    video_size: Some(1_234_567),
                    ..Default::default()
                },
                ..Default::default()
            },
            stream_request: None,
            meta_request: None,
            subtitles_path: None,
        };
        let (_gen, url) =
            opensub_hash_target(7, &torrent, Some(&server_url)).expect("torrent hash URL");
        // Matches server/src/lib.rs route: /opensubHash/{infoHash}/{fileIdx}
        assert_eq!(
            url.as_str(),
            format!("http://127.0.0.1:11470/opensubHash/{}/3", "ab".repeat(20))
        );

        let params = build_video_params(&torrent, Some("deadbeef".to_owned()));
        assert_eq!(params.hash.as_deref(), Some("deadbeef"));
        assert_eq!(params.size, Some(1_234_567));
        assert_eq!(params.filename.as_deref(), Some("Episode.01.mkv"));

        // Whitespace-only hash and filename normalize to None.
        let mut blank_hints = torrent.clone();
        blank_hints.stream.behavior_hints.filename = Some("   \t  ".to_owned());
        let blank_params = build_video_params(&blank_hints, Some("   ".to_owned()));
        assert_eq!(blank_params.hash, None);
        assert_eq!(blank_params.filename, None);

        // Missing file_idx, non-torrent source, and missing server URL return None.
        let mut no_file_idx = torrent;
        no_file_idx.stream.source = StreamSource::Torrent {
            info_hash: [0xAB; 20],
            file_idx: None,
            announce: vec![],
            file_must_include: vec![],
        };
        assert!(opensub_hash_target(1, &no_file_idx, Some(&server_url)).is_none());

        let http = http_selected("https://cdn.example/video.mkv", None);
        assert!(opensub_hash_target(1, &http, Some(&server_url)).is_none());
        assert!(opensub_hash_target(1, &no_file_idx, None).is_none());
    }

    #[test]
    fn controller_emits_and_clears_timeline_skip_segments_on_sync_and_unload() {
        use stremio_core::types::player::IntroData;

        let sel = http_selected("https://cdn.example/ep1.mkv", None);
        let settings = ProfileSettings::default();
        let (controller, _runtime, events, _nav) = test_harness(
            stremio_core::types::profile::Profile::default(),
            None,
            None,
            None,
            Some(sel.clone()),
        );
        let mut player = Player {
            selected: Some(sel),
            ..Default::default()
        };
        controller.sync_from_model(&player, None, &settings);
        let load_events = take_events(&events);
        assert!(
            load_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSkipSegmentsUpdated(segs) if segs.is_empty()))
        );

        // Duration arrives -> VideoParamsChanged dispatched once, timeline remains empty.
        controller.report_position(1, 20.0, 1_800.0);
        assert!(
            controller
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .video_params_dispatched
        );
        let _ = take_events(&events);

        // Upstream intro_outro arrives while TheIntroDB has no segments -> fallback emits both
        // the timeline list and the active Skip Intro prompt (since position=20 is inside 10..90).
        player.intro_outro = Some(IntroOutro {
            intro: Some(IntroData {
                from: 10_000,
                to: 90_000,
                duration: None,
            }),
            outro: Some(1_700_000),
        });
        controller.sync_from_model(&player, None, &settings);
        let fallback_events = take_events(&events);
        assert!(fallback_events.iter().any(|e| matches!(
            e,
            UiEvent::PlayerSkipSegmentsUpdated(segs) if segs.len() == 2 && segs[0].kind == "intro" && segs[1].kind == "credits"
        )));
        assert!(fallback_events.iter().any(|e| matches!(
            e,
            UiEvent::PlayerSkipSegment { visible: true, label } if label == "Skip Intro"
        )));

        // Unload clears both the prompt and timeline markers.
        controller.report_unload();
        let unload_events = take_events(&events);
        assert!(unload_events.iter().any(|e| matches!(
            e,
            UiEvent::PlayerSkipSegmentsUpdated(segs) if segs.is_empty()
        )));
        assert!(
            unload_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSkipSegment { visible: false, .. }))
        );
    }

    #[test]
    fn controller_clears_skip_state_on_stream_change_and_deduplicates_updates() {
        use stremio_core::types::player::IntroData;

        let sel_a = http_selected("https://cdn.example/ep1.mkv", None);
        let sel_b = http_selected("https://cdn.example/ep2.mkv", None);
        let settings = ProfileSettings::default();
        let (controller, _runtime, events, _nav) = test_harness(
            stremio_core::types::profile::Profile::default(),
            None,
            None,
            None,
            Some(sel_a.clone()),
        );
        let mut player = Player {
            selected: Some(sel_a),
            ..Default::default()
        };
        controller.sync_from_model(&player, None, &settings);
        controller.report_position(1, 20.0, 1_800.0);
        let _ = take_events(&events);

        // Upstream fallback sets intro (10..90) and credits (1700..1800); position=20 shows Skip Intro.
        player.intro_outro = Some(IntroOutro {
            intro: Some(IntroData {
                from: 10_000,
                to: 90_000,
                duration: None,
            }),
            outro: Some(1_700_000),
        });
        controller.sync_from_model(&player, None, &settings);
        let _ = take_events(&events);

        // Repeated report_position inside the same segment does NOT re-emit timeline segments or prompt.
        controller.report_position(1, 25.0, 1_800.0);
        let dup_events = take_events(&events);
        assert!(
            !dup_events.iter().any(|e| matches!(
                e,
                UiEvent::PlayerSkipSegmentsUpdated(_) | UiEvent::PlayerSkipSegment { .. }
            )),
            "expected no duplicate skip events, got: {dup_events:?}"
        );

        // Seeking out of intro hides the prompt; seeking into credits shows Skip Credits.
        controller.report_seek(1, 120.0, 1_800.0);
        let hide_events = take_events(&events);
        assert!(
            hide_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSkipSegment { visible: false, .. }))
        );
        controller.report_seek(1, 1_710.0, 1_800.0);
        let credits_events = take_events(&events);
        assert!(credits_events.iter().any(|e| matches!(
            e,
            UiEvent::PlayerSkipSegment { visible: true, label } if label == "Skip Credits"
        )));

        // Switching directly to stream B while player.intro_outro still holds stale data from A
        // must clear segments/prompt, ignore the stale intro_outro on load, and reset video_params_dispatched.
        player.selected = Some(sel_b);
        controller.sync_from_model(&player, None, &settings);
        let switch_events = take_events(&events);
        assert!(switch_events.iter().any(|e| matches!(
            e,
            UiEvent::PlayerSkipSegmentsUpdated(segs) if segs.is_empty()
        )));
        assert!(
            switch_events
                .iter()
                .any(|e| matches!(e, UiEvent::PlayerSkipSegment { visible: false, .. }))
        );
        assert!(
            !switch_events.iter().any(|e| matches!(
                e,
                UiEvent::PlayerSkipSegmentsUpdated(segs) if !segs.is_empty()
            )),
            "stale intro_outro leaked onto new stream: {switch_events:?}"
        );
        assert!(
            !controller
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .video_params_dispatched
        );

        // When TheIntroDB supplies a non-matching segment over an active upstream prompt,
        // recompute_skip_state switches to TheIntroDB and hides the stale upstream Skip button.
        let mut state = controller
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.last_duration_secs = 1_800.0;
        state.upstream_intro_outro = player.intro_outro;
        state.active_skip_segment = Some(TidbSegment {
            segment_type: "intro".to_owned(),
            start_secs: 10.0,
            end_secs: 90.0,
        });
        state.tidb_segments = vec![TidbSegment {
            segment_type: "recap".to_owned(),
            start_secs: 300.0,
            end_secs: 360.0,
        }];
        let visibility = TidbVisibility::from_config(&config::AppConfig::default());
        let (timeline, change) = recompute_skip_state(&mut state, 20.0, visibility);
        drop(state);
        assert_eq!(
            timeline.as_ref().map(|v| (v.len(), v[0].kind.as_str())),
            Some((1, "recap"))
        );
        assert!(matches!(change, SkipSegmentChange::Hidden));
    }
}
