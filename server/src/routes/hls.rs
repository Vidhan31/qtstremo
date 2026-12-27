use crate::error::AppError;
use crate::routes::compat;
use crate::state::AppState;
use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use enginefs::backend::TorrentHandle;
use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;

#[derive(Deserialize)]
pub(crate) struct ProbeQuery {
    #[serde(rename = "mediaURL")]
    pub media_url: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HlsPlaylistType {
    Video,
    Audio(usize),
}

impl HlsPlaylistType {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let name = strip_extension_ci(name, "m3u8")?;
        if let Some(audio) = name.strip_prefix("audio-") {
            audio.parse::<usize>().ok().map(Self::Audio)
        } else {
            Some(Self::Video)
        }
    }

    pub(crate) fn audio_track_idx(&self) -> Option<usize> {
        match self {
            Self::Audio(idx) => Some(*idx),
            Self::Video => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HlsSegmentTarget {
    Video(usize),
    Audio { track_idx: usize, seg_idx: usize },
}

impl HlsSegmentTarget {
    pub(crate) fn parse(segment: &str) -> Result<Self, AppError> {
        let name = strip_extension_ci(segment, "ts").ok_or_else(|| {
            AppError::bad_request(format!("Invalid segment extension: {segment}"))
        })?;

        if let Some(rest) = name.strip_prefix("audio-") {
            let mut parts = rest.split('-');
            let track_idx = parts
                .next()
                .and_then(|p| p.parse::<usize>().ok())
                .ok_or_else(|| AppError::bad_request("Missing audio track index"))?;
            let seg_idx = parts
                .next()
                .and_then(|p| p.parse::<usize>().ok())
                .ok_or_else(|| AppError::bad_request("Missing audio segment index"))?;
            Ok(Self::Audio { track_idx, seg_idx })
        } else {
            let seg_idx = name
                .parse::<usize>()
                .map_err(|_| AppError::bad_request(format!("Invalid segment index: {name}")))?;
            Ok(Self::Video(seg_idx))
        }
    }

    pub(crate) fn seg_index(&self) -> usize {
        match *self {
            Self::Video(idx) => idx,
            Self::Audio { seg_idx, .. } => seg_idx,
        }
    }

    pub(crate) fn audio_track_idx(&self) -> Option<usize> {
        match *self {
            Self::Audio { track_idx, .. } => Some(track_idx),
            Self::Video(_) => None,
        }
    }
}

fn stremio_format_name(container: &str) -> String {
    match container {
        "matroska" | "webm" => "matroska,webm".to_string(),
        other => other.to_string(),
    }
}

fn hls_stream_url(base_url: &str, info_hash: &str, file_idx: usize) -> String {
    format!(
        "{}/stream/{}/{}?enginefs-intent=hls",
        base_url.trim_end_matches('/'),
        info_hash,
        file_idx
    )
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct StremioProbeResponse<'a> {
    #[serde(rename = "infoHash")]
    pub info_hash: &'a str,
    #[serde(rename = "fileIdx")]
    pub file_idx: usize,
    pub format: StremioProbeFormat,
    pub duration: f64,
    pub streams: Vec<StremioProbeStream<'a>>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct StremioProbeFormat {
    pub name: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct StremioProbeStream<'a> {
    pub index: usize,
    pub track: &'a str,
    pub codec: &'a str,
    pub channels: u32,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub bitrate: Option<u64>,
    pub lang: Option<&'a str>,
    pub default: bool,
    pub profile: Option<&'a str>,
}

fn stremio_probe_response<'a>(
    info_hash: &'a str,
    file_idx: usize,
    probe: &'a enginefs::hls::ProbeResult,
) -> StremioProbeResponse<'a> {
    StremioProbeResponse {
        info_hash,
        file_idx,
        format: StremioProbeFormat {
            name: stremio_format_name(&probe.container),
        },
        duration: probe.duration,
        streams: probe
            .streams
            .iter()
            .map(|stream| StremioProbeStream {
                index: stream.index,
                track: &stream.codec_type,
                codec: &stream.codec_name,
                channels: if stream.codec_type == "audio" {
                    stream.channels.map_or(2, u32::from)
                } else {
                    0
                },
                width: stream.width,
                height: stream.height,
                fps: stream.fps,
                bitrate: stream.bitrate,
                lang: stream.lang.as_deref(),
                default: stream.is_default,
                profile: stream.profile.as_deref(),
            })
            .collect(),
    }
}

/// Probe endpoint using mediaURL query parameter (for Stremio compatibility)
/// GET /hlsv2/probe?mediaURL=http://127.0.0.1:11470/{infoHash}/{fileIdx}?
pub(crate) async fn probe_by_url(
    State(state): State<AppState>,
    Query(params): Query<ProbeQuery>,
) -> Response {
    let start = std::time::Instant::now();
    let Some(media_url) = params.media_url.or(params.url) else {
        return (StatusCode::BAD_REQUEST, "Missing mediaURL").into_response();
    };
    let media_url = normalize_media_url(&media_url, &state.base_url);
    let (info_hash, requested_idx) = match compat::parse_media_url(&media_url) {
        Ok(parts) => parts,
        Err(err) => return (StatusCode::BAD_REQUEST, err).into_response(),
    };

    let engine = match state.stream_engine().get_or_add_engine(&info_hash).await {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, error = %e, "failed to load engine for HLS");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to load engine: {e}"),
            )
                .into_response();
        }
    };
    let file_idx = match resolve_hls_file_idx(&engine, &requested_idx, &media_url).await {
        Ok(idx) => idx,
        Err(err) => return (StatusCode::NOT_FOUND, err).into_response(),
    };

    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-probe-url")
        .await;
    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &media_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Probe failed: {e}"),
            )
                .into_response();
        }
    };

    let elapsed = start.elapsed();
    tracing::info!(
        info_hash = %info_hash,
        file_idx,
        elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        "HLS probe request completed"
    );

    Json(stremio_probe_response(&info_hash, file_idx, &probe)).into_response()
}

/// Query params for HLS endpoints
#[derive(Deserialize)]
pub(crate) struct HlsQuery {
    #[serde(rename = "mediaURL")]
    pub media_url: Option<String>,
}

/// Master playlist endpoint using mediaURL query parameter (for Stremio compatibility)
/// GET /hlsv2/{hash}/master.m3u8?mediaURL=http://127.0.0.1:11470/{infoHash}/{fileIdx}?
pub(crate) async fn master_playlist_by_url(
    State(state): State<AppState>,
    Path(_hash): Path<String>,
    _headers: axum::http::HeaderMap,
    axum::extract::Query(params): axum::extract::Query<HlsQuery>,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> Response {
    let Some(media_url) = params.media_url else {
        return (StatusCode::BAD_REQUEST, "Missing mediaURL").into_response();
    };
    let media_url = normalize_media_url(&media_url, &state.base_url);
    let (info_hash, requested_idx) = match compat::parse_media_url(&media_url) {
        Ok(parts) => parts,
        Err(err) => return (StatusCode::BAD_REQUEST, err).into_response(),
    };

    let engine = match state.stream_engine().get_or_add_engine(&info_hash).await {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, error = %e, "failed to load engine for HLS");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to load engine: {e}"),
            )
                .into_response();
        }
    };
    let file_idx = match resolve_hls_file_idx(&engine, &requested_idx, &media_url).await {
        Ok(idx) => idx,
        Err(err) => return (StatusCode::NOT_FOUND, err).into_response(),
    };

    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-master-url")
        .await;
    if !engine.handle.manages_playback_lifecycle() {
        state.stream_engine().focus_torrent(&info_hash).await;
    }

    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &media_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Probe failed: {e}"),
            )
                .into_response();
        }
    };

    // Generate master playlist - use the REAL info_hash from mediaURL, not the path hash
    // This ensures subsequent stream/segment requests use the correct torrent identifier
    // Base URL for segments
    let query_str = raw_query.as_deref().unwrap_or("");

    let playlist = enginefs::hls::HlsEngine::get_master_playlist(
        &probe,
        &info_hash,
        file_idx,
        &state.base_url,
        query_str,
        &[],
    );

    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/vnd.apple.mpegurl",
        )],
        playlist,
    )
        .into_response()
}

pub(crate) async fn get_master_playlist(
    State(state): State<AppState>,
    Path((info_hash, file_idx)): Path<(String, usize)>,
    _headers: axum::http::HeaderMap,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> Response {
    let request_start = std::time::Instant::now();
    let engine = match state.stream_engine().get_or_add_engine(&info_hash).await {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, error = %e, "failed to load engine for HLS");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to load engine: {e}"),
            )
                .into_response();
        }
    };

    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-master")
        .await;
    if !engine.handle.manages_playback_lifecycle() {
        state.stream_engine().focus_torrent(&info_hash).await;
    }

    let stream_url = hls_stream_url(&state.base_url, &info_hash, file_idx);

    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &stream_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    };

    let query_str = raw_query.as_deref().unwrap_or("");
    let subtitle_tracks = engine.find_subtitle_tracks().await;

    let playlist = enginefs::hls::HlsEngine::get_master_playlist(
        &probe,
        &info_hash,
        file_idx,
        &state.base_url,
        query_str,
        &subtitle_tracks,
    );

    tracing::info!(
        "startup: HLS master playlist ready in {:?} (streams={}, subtitles={})",
        request_start.elapsed(),
        probe.streams.len(),
        subtitle_tracks.len()
    );

    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/vnd.apple.mpegurl",
            ),
            (
                axum::http::header::CACHE_CONTROL,
                "no-cache, no-store, must-revalidate",
            ),
        ],
        playlist,
    )
        .into_response()
}

// Dispatcher for stream playlist or segment to avoid route conflict
// {file_idx} can be numeric (0, 1) or text (subtitle4, audio-1)
pub(crate) async fn handle_hls_resource(
    State(state): State<AppState>,
    _headers: axum::http::HeaderMap,
    Path((info_hash, file_idx_str, resource)): Path<(String, String, String)>,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> Response {
    if let Some((real_info_hash, real_file_idx)) = compat::parse_hls_id(&info_hash) {
        if resource == "init.mp4" {
            return compat::unsupported("hlsv2 fMP4 init segments");
        }

        if let Some(segment) = hls_v2_segment_alias(&resource) {
            return get_segment(
                State(state),
                real_info_hash,
                real_file_idx,
                segment,
                raw_query,
            )
            .await;
        }

        if resource.starts_with("segment") {
            return compat::unsupported("hlsv2 fMP4 media segments");
        }

        if has_extension_ci(&resource, "m3u8") {
            return get_stream_playlist(
                State(state),
                real_info_hash,
                real_file_idx,
                resource,
                raw_query,
            )
            .await;
        }

        return compat::unsupported("hlsv2 track resource");
    }

    // Parse file_idx - default to 0 if non-numeric (e.g., "subtitle4", "audio-1")
    let file_idx: usize = file_idx_str.parse().unwrap_or(0);

    if has_extension_ci(&resource, "m3u8") {
        get_stream_playlist(State(state), info_hash, file_idx, resource, raw_query).await
    } else {
        get_segment(State(state), info_hash, file_idx, resource, raw_query).await
    }
}

// Handler for fMP4 nested paths like /hlsv2/{infoHash}/{fileIdx}/video0/init.mp4
pub(crate) async fn handle_hls_fmp4_segment(
    State(state): State<AppState>,
    _headers: axum::http::HeaderMap,
    Path((info_hash, file_idx_str, track, segment)): Path<(String, String, String, String)>,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> Response {
    let file_idx: usize = file_idx_str.parse().unwrap_or(0);
    // Combine track and segment into resource path format expected by get_segment
    let resource = format!("{track}/{segment}");

    get_segment(State(state), info_hash, file_idx, resource, raw_query).await
}

async fn get_stream_playlist(
    State(state): State<AppState>,
    info_hash: String,
    file_idx: usize,
    playlist_name: String,
    raw_query: Option<String>,
) -> Response {
    let engine = match state.stream_engine().get_or_add_engine(&info_hash).await {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, error = %e, "failed to load engine for HLS");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to load engine: {e}"),
            )
                .into_response();
        }
    };

    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-stream-playlist")
        .await;

    let stream_url = hls_stream_url(&state.base_url, &info_hash, file_idx);
    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &stream_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    };

    let segment_base_url = "./";

    let audio_track_idx = HlsPlaylistType::parse(&playlist_name).and_then(|t| t.audio_track_idx());

    let playlist = enginefs::hls::HlsEngine::get_stream_playlist(
        &probe,
        0,
        segment_base_url,
        audio_track_idx,
        raw_query.as_deref().unwrap_or(""),
    );
    if !probe.is_hls_ready() {
        tracing::warn!(
            info_hash = %info_hash,
            file_idx,
            playlist = %playlist_name,
            streams = probe.streams.len(),
            duration = probe.duration,
            "HLS media playlist returned reloadable empty playlist while probe metadata is incomplete"
        );
    }

    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/vnd.apple.mpegurl",
            ),
            (
                axum::http::header::CACHE_CONTROL,
                "no-cache, no-store, must-revalidate",
            ),
        ],
        playlist,
    )
        .into_response()
}

#[expect(
    clippy::too_many_lines,
    reason = "One segment request: engine, probe, transcode spawn, and response in sequence"
)]
async fn get_segment(
    State(state): State<AppState>,
    info_hash: String,
    file_idx: usize,
    segment: String,
    _raw_query: Option<String>,
) -> Response {
    let request_start = std::time::Instant::now();
    let engine = match state.stream_engine().get_or_add_engine(&info_hash).await {
        Ok(e) => e,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, error = %e, "failed to load engine for HLS");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to load engine: {e}"),
            )
                .into_response();
        }
    };

    // Parse segment target from filename
    let target = match HlsSegmentTarget::parse(&segment) {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    let seg_index = target.seg_index();
    let audio_track_idx = target.audio_track_idx();

    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-segment")
        .await;

    let stream_url = hls_stream_url(&state.base_url, &info_hash, file_idx);

    // Use local file path only if the file is fully downloaded.
    // If not fully downloaded, stream via HTTP loopback to trigger piece downloading on demand.
    let is_fully_downloaded = if engine.handle.manages_playback_lifecycle() {
        engine.handle.is_file_complete(file_idx).await
    } else {
        let engine_stats = engine.handle.stats().await;
        engine_stats
            .files
            .get(file_idx)
            .is_some_and(|f| f.progress >= 0.99)
    };

    let transcode_input_path = if is_fully_downloaded {
        engine
            .handle
            .get_file_path(file_idx)
            .await
            .unwrap_or_else(|| stream_url.clone())
    } else {
        stream_url.clone()
    };

    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &stream_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    };

    let segments = enginefs::hls::HlsEngine::get_segments(probe.duration);
    let Some(&(start, duration)) = segments.get(seg_index) else {
        return (StatusCode::NOT_FOUND, "Segment out of bounds").into_response();
    };

    // Get transcode_profile from settings and probe available hardware accelerators
    let transcode_profile = {
        let settings = state.settings.read().await;
        settings.transcode_profile.clone()
    };

    // Probe available hardware accelerators (cached in practice via the system endpoint)
    let available_hwaccels = crate::routes::system::probe_hwaccel().await;
    let mut config = enginefs::hls::TranscodeConfig::with_hwaccel(
        &available_hwaccels,
        transcode_profile.as_deref(),
    );
    config.is_high_bit_depth = probe.has_high_bit_depth_video();

    let (child, prefix) = match spawn_segment_transcode(
        &transcode_input_path,
        start,
        duration,
        seg_index,
        audio_track_idx,
        &mut config,
    )
    .await
    {
        Ok(pair) => pair,
        Err(msg) => {
            if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await
            {
                return refusal;
            }
            tracing::error!(info_hash = %info_hash, file_idx, seg_index, error = %msg, "segment transcode spawn failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, msg).into_response();
        }
    };

    let Some(stdout) = enginefs::hls::TranscodeStream::new(child) else {
        tracing::error!(info_hash = %info_hash, file_idx, seg_index, "segment transcode produced no stdout");
        return (StatusCode::INTERNAL_SERVER_ERROR, "No stdout").into_response();
    };

    // Replay the peeked prefix ahead of the live stream so the response
    // headers are only committed once ffmpeg has actually produced output.
    let stream = ReaderStream::new(std::io::Cursor::new(prefix).chain(stdout));
    let body = Body::from_stream(stream);

    tracing::debug!(
        "startup: HLS segment response ready in {:?} (segment={}, start={:.2}s, duration={:.2}s)",
        request_start.elapsed(),
        seg_index,
        start,
        duration
    );

    // MPEG-TS content type for HLS segments
    (
        [
            (axum::http::header::CONTENT_TYPE, "video/mp2t"),
            (
                axum::http::header::CACHE_CONTROL,
                "public, max-age=3600, immutable",
            ),
        ],
        body,
    )
        .into_response()
}

/// Poll interval for the first-chunk wait below.
const PEEK_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// Overall cap for waiting on the first ffmpeg chunk. This only guards
/// against a wedged encoder: while the child is alive its first output may
/// legitimately be gated on slow torrent pieces arriving through the
/// loopback stream, which routinely takes longer than a few seconds, so
/// silence alone is not a failure. Five minutes is far beyond any sane
/// first-chunk wait while still bounding a truly stuck process.
const PEEK_OVERALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Read (and buffer) the first chunk of ffmpeg stdout. The segment
/// response commits cacheable 200 headers, so an encoder that crashes or
/// exits without output must be detected here, before the caller sees
/// success. While the child is still running we keep waiting (up to
/// [`PEEK_OVERALL_TIMEOUT`]): a slow torrent can take well over five
/// seconds to deliver the pieces ffmpeg needs for its first output, and
/// treating that silence as failure would 500 the segment and kill a
/// healthy ffmpeg. A child that has exited without output yields an
/// empty chunk (EOF), which the caller treats as an error/retry signal.
async fn peek_first_chunk(child: &mut enginefs::hls::TranscodeProcess) -> Result<Vec<u8>, String> {
    let mut stdout = child
        .inner
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg stdout missing".to_string())?;
    let mut buf = vec![0_u8; 65536];
    let deadline = std::time::Instant::now() + PEEK_OVERALL_TIMEOUT;
    let result = loop {
        match tokio::time::timeout(PEEK_POLL_INTERVAL, stdout.read(&mut buf)).await {
            Ok(Ok(n)) => {
                buf.truncate(n);
                break Ok(buf);
            }
            Ok(Err(error)) => break Err(format!("failed reading ffmpeg output: {error}")),
            Err(_) => match child.inner.try_wait() {
                Ok(Some(_status)) => {
                    // The child exited: drain whatever is still buffered
                    // in the pipe (or observe EOF) with one final read.
                    match tokio::time::timeout(PEEK_POLL_INTERVAL, stdout.read(&mut buf)).await {
                        Ok(Ok(n)) => {
                            buf.truncate(n);
                            break Ok(buf);
                        }
                        Ok(Err(error)) => {
                            break Err(format!("failed reading ffmpeg output: {error}"));
                        }
                        Err(_) => break Ok(Vec::new()),
                    }
                }
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        break Err("timed out waiting for ffmpeg output".to_string());
                    }
                }
                Err(error) => {
                    break Err(format!("failed checking ffmpeg status: {error}"));
                }
            },
        }
    };
    child.inner.stdout = Some(stdout);
    result
}

/// Transcode input rendering for logs: URL origin or file basename only.
fn transcode_input_for_log(input: &str) -> String {
    if let Ok(parsed) = url::Url::parse(input) {
        return parsed.origin().ascii_serialization();
    }
    let without_query = input.split('?').next().unwrap_or(input);
    std::path::Path::new(without_query).file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "Segment startup orchestration: hardware fallback and first-output peek share one flow"
)]
async fn spawn_segment_transcode(
    transcode_input_path: &str,
    start: f64,
    duration: f64,
    seg_index: usize,
    audio_track_idx: Option<usize>,
    config: &mut enginefs::hls::TranscodeConfig,
) -> Result<(enginefs::hls::TranscodeProcess, Vec<u8>), String> {
    let mut child = if let Some(audio_idx) = audio_track_idx {
        tracing::debug!(
            "Transcoding audio segment: track={}, segment={}, start={:.2}s, input={}",
            audio_idx,
            seg_index,
            start,
            transcode_input_for_log(transcode_input_path)
        );
        enginefs::hls::HlsEngine::transcode_audio_segment(
            transcode_input_path,
            start,
            duration,
            audio_idx,
            config,
        )
        .map_err(|e| e.to_string())?
    } else {
        tracing::debug!(
            "Transcoding video segment: segment={}, start={:.2}s",
            seg_index,
            start
        );
        match enginefs::hls::HlsEngine::transcode_video_segment(
            transcode_input_path,
            start,
            duration,
            config,
        ) {
            Ok(c) => c,
            Err(e) if config.uses_hardware_encoder() => {
                tracing::warn!(error = %e, "Hardware transcoding spawn failed, falling back to software");
                config.force_software_encoder("hardware spawn failed");
                enginefs::hls::HlsEngine::transcode_video_segment(
                    transcode_input_path,
                    start,
                    duration,
                    config,
                )
                .map_err(|err| err.to_string())?
            }
            Err(e) => return Err(e.to_string()),
        }
    };

    if audio_track_idx.is_none() && config.uses_hardware_encoder() {
        let mut startup_failed = false;
        for _ in 0..10 {
            match child.inner.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        startup_failed = true;
                    }
                    break;
                }
                Ok(None) => {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                Err(error) => {
                    tracing::warn!(error = %error, "hardware transcode startup poll failed");
                    startup_failed = true;
                    break;
                }
            }
        }

        if startup_failed {
            child.log_failure_if_exited().await;
            tracing::warn!("Hardware transcoding crashed on startup, retrying with software");
            config.force_software_encoder("hardware process crashed on startup");
            child = enginefs::hls::HlsEngine::transcode_video_segment(
                transcode_input_path,
                start,
                duration,
                config,
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // The 50ms startup poll above misses encoders that crash later or exit
    // successfully without output. Peek at the first bytes: an empty
    // stream is an error (or one software retry for hardware), never a
    // cacheable empty segment.
    let mut prefix = match peek_first_chunk(&mut child).await {
        Ok(prefix) => prefix,
        Err(error) => {
            child.log_failure_if_exited().await;
            return Err(error);
        }
    };
    if prefix.is_empty() {
        if audio_track_idx.is_none() && config.uses_hardware_encoder() {
            child.log_failure_if_exited().await;
            tracing::warn!("Hardware transcoding produced no output, retrying with software");
            config.force_software_encoder("hardware produced no output");
            child = enginefs::hls::HlsEngine::transcode_video_segment(
                transcode_input_path,
                start,
                duration,
                config,
            )
            .map_err(|e| e.to_string())?;
            prefix = match peek_first_chunk(&mut child).await {
                Ok(prefix) => prefix,
                Err(error) => {
                    child.log_failure_if_exited().await;
                    return Err(error);
                }
            };
        }
        if prefix.is_empty() {
            child.log_failure_if_exited().await;
            return Err("ffmpeg produced no output".to_string());
        }
    }

    Ok((child, prefix))
}

pub(crate) async fn get_probe(
    State(state): State<AppState>,
    Path((info_hash, file_idx)): Path<(String, usize)>,
) -> Response {
    let Some(engine) = state.stream_engine().get_engine(&info_hash).await else {
        return (StatusCode::NOT_FOUND, "Engine not found").into_response();
    };

    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-probe")
        .await;
    let stream_url = hls_stream_url(&state.base_url, &info_hash, file_idx);
    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &stream_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    };
    Json(probe).into_response()
}

fn normalize_media_url(media_url: &str, base_url: &str) -> String {
    if media_url.starts_with('/') {
        format!("{}{}", base_url.trim_end_matches('/'), media_url)
    } else {
        media_url.trim_end_matches('?').to_string()
    }
}

async fn resolve_hls_file_idx<H: TorrentHandle>(
    engine: &std::sync::Arc<enginefs::engine::Engine<H>>,
    requested_idx: &str,
    media_url: &str,
) -> Result<usize, String> {
    let filters = url::Url::parse(media_url)
        .ok()
        .map_or_else(Vec::new, |url| compat::query_values(url.query(), "f"));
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
    compat::resolve_file_idx(requested_idx, &candidates, &filters)
}

pub(crate) async fn get_tracks_by_url(
    State(state): State<AppState>,
    Path(url): Path<String>,
) -> Response {
    let decoded = urlencoding::decode(&url)
        .map(std::borrow::Cow::into_owned)
        .unwrap_or(url);

    if let Some((info_hash, file_idx)) = parse_tracks_path(&decoded) {
        let Some(engine) = state.stream_engine().get_engine(&info_hash).await else {
            return (StatusCode::NOT_FOUND, "Engine not found").into_response();
        };

        state
            .stream_engine()
            .refresh_hls_playback(&info_hash, file_idx, "hls-tracks")
            .await;
        let stream_url = hls_stream_url(&state.base_url, &info_hash, file_idx);
        if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
            return refusal;
        }
        let probe = match engine.get_probe_result(file_idx, &stream_url).await {
            Ok(probe) => probe,
            Err(e) => {
                tracing::error!(info_hash = %info_hash, file_idx, error = %e, "HLS probe failed");
                return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
            }
        };
        return Json(probe.streams).into_response();
    }

    let media_url = normalize_media_url(&decoded, &state.base_url);
    let (info_hash, requested_idx) = match compat::parse_media_url(&media_url) {
        Ok(parts) => parts,
        Err(err) => {
            tracing::warn!(error = %err, path = media_url.split('?').next(), "tracks URL parse failed");
            return Json(Vec::<enginefs::hls::VideoStream>::new()).into_response();
        }
    };

    // Missing engine is a 404 here too, matching the path-form branch
    // above (previously this branch silently returned an empty 200).
    let Some(engine) = state.stream_engine().get_engine(&info_hash).await else {
        return (StatusCode::NOT_FOUND, "Engine not found").into_response();
    };
    let file_idx = match resolve_hls_file_idx(&engine, &requested_idx, &media_url).await {
        Ok(idx) => idx,
        Err(err) => {
            tracing::warn!(error = %err, path = media_url.split('?').next(), "tracks file index resolve failed");
            return Json(Vec::<enginefs::hls::VideoStream>::new()).into_response();
        }
    };
    state
        .stream_engine()
        .refresh_hls_playback(&info_hash, file_idx, "hls-tracks-url")
        .await;
    if let Some(refusal) = super::stream::hls_disk_refusal(&state, &engine, file_idx).await {
        return refusal;
    }
    let probe = match engine.get_probe_result(file_idx, &media_url).await {
        Ok(probe) => probe,
        Err(err) => {
            tracing::warn!(error = %err, path = media_url.split('?').next(), "tracks probe failed");
            return Json(Vec::<enginefs::hls::VideoStream>::new()).into_response();
        }
    };
    Json(probe.streams).into_response()
}

fn parse_tracks_path(path: &str) -> Option<(String, usize)> {
    let path = path.trim_start_matches('/');
    let mut parts = path.split('/');
    let info_hash = parts.next()?;
    let file_idx = parts.next()?;
    if parts.next().is_some() || !compat::is_info_hash(info_hash) {
        return None;
    }
    file_idx
        .parse::<usize>()
        .ok()
        .map(|idx| (info_hash.to_ascii_lowercase(), idx))
}

pub(crate) async fn hls_status() -> Response {
    Json(super::engine::EmptyResponse {}).into_response()
}

pub(crate) async fn hls_destroy(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    // An unparsable id is a client error, not a successful no-op:
    // reporting success made "destroyed" indistinguishable from
    // "never existed".
    let Some((info_hash, file_idx)) = compat::parse_hls_id(&id) else {
        return (StatusCode::BAD_REQUEST, "invalid hls id").into_response();
    };
    state
        .stream_engine()
        .end_hls_playback(&info_hash, file_idx, "hls-destroy")
        .await;
    tracing::info!(id = %id, "hls converter destroy requested; no persistent converter is used");
    compat::empty_ok()
}

pub(crate) async fn hls_burn(Path(id): Path<String>) -> Response {
    if compat::parse_hls_id(&id).is_none() {
        return (StatusCode::BAD_REQUEST, "invalid hls id").into_response();
    }
    tracing::warn!(id = %id, "hls subtitle burn-in is not implemented");
    StatusCode::NO_CONTENT.into_response()
}

pub(crate) async fn hls_v2_resource(
    State(state): State<AppState>,
    Path((id, resource)): Path<(String, String)>,
    headers: axum::http::HeaderMap,
    raw_query: axum::extract::RawQuery,
) -> Response {
    let Some((info_hash, file_idx)) = compat::parse_hls_id(&id) else {
        return compat::unsupported("hlsv2 arbitrary converter playlist");
    };

    if resource == "init.mp4" || resource.starts_with("segment") {
        if let Some(segment) = hls_v2_segment_alias(&resource) {
            return get_segment(State(state), info_hash, file_idx, segment, raw_query.0).await;
        }
        return compat::unsupported("hlsv2 fMP4 media segments");
    }

    let Some(track) = strip_extension_ci(&resource, "m3u8") else {
        return (StatusCode::NOT_FOUND, "HLS resource not found").into_response();
    };

    if track == "master" || track == "hls" {
        get_master_playlist(
            State(state),
            Path((info_hash, file_idx)),
            headers,
            raw_query,
        )
        .await
    } else {
        get_stream_playlist(State(state), info_hash, file_idx, resource, raw_query.0).await
    }
}

pub(crate) async fn legacy_hls_resource(
    State(state): State<AppState>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    crate::state::PeerAddr(peer): crate::state::PeerAddr,
    Path((first, second, resource)): Path<(String, String, String)>,
    headers: axum::http::HeaderMap,
    raw_query: axum::extract::RawQuery,
) -> Response {
    let Some((info_hash, requested_idx)) = legacy_pair(&first, &second) else {
        crate::diagnostics::logging::log_unhandled(
            "matched legacy HLS resource wildcard but not a valid info-hash/idx pair (404)",
            StatusCode::NOT_FOUND.as_u16(),
            peer,
            &method,
            &uri,
            None,
            &headers,
        );
        return (
            StatusCode::NOT_FOUND,
            "legacy file/url HLS resource not found",
        )
            .into_response();
    };
    let file_idx = match resolve_legacy_file_idx(&state, &info_hash, &requested_idx).await {
        Ok(idx) => idx,
        Err(response) => return *response,
    };

    match resource.as_str() {
        "hls.m3u8" | "master.m3u8" => {
            get_master_playlist(
                State(state),
                Path((info_hash, file_idx)),
                headers,
                raw_query,
            )
            .await
        }
        "stream.m3u8" => {
            get_stream_playlist(
                State(state),
                info_hash,
                file_idx,
                "stream-0.m3u8".to_string(),
                raw_query.0,
            )
            .await
        }
        "thumb.jpg" => (StatusCode::NOT_FOUND, "thumbnail not available").into_response(),
        "dlna" => compat::unsupported("legacy HLS DLNA discovery"),
        resource if legacy_stream_playlist(resource) => {
            get_stream_playlist(
                State(state),
                info_hash,
                file_idx,
                resource.to_string(),
                raw_query.0,
            )
            .await
        }
        resource if resource.starts_with("subs-") => {
            compat::unsupported("legacy HLS subtitle playlist")
        }
        resource if resource.starts_with("mp4stream") => {
            compat::unsupported("legacy HLS MP4 segments")
        }
        resource if has_extension_ci(resource, "ts") => {
            get_segment(
                State(state),
                info_hash,
                file_idx,
                resource.to_string(),
                raw_query.0,
            )
            .await
        }
        _ => {
            crate::diagnostics::logging::log_unhandled(
                "legacy HLS resource resolved torrent but resource is unknown (404)",
                StatusCode::NOT_FOUND.as_u16(),
                peer,
                &method,
                &uri,
                None,
                &headers,
            );
            (StatusCode::NOT_FOUND, "legacy HLS resource not found").into_response()
        }
    }
}

pub(crate) async fn legacy_hls_segment(
    State(state): State<AppState>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    crate::state::PeerAddr(peer): crate::state::PeerAddr,
    headers: axum::http::HeaderMap,
    Path((first, second, variant, seg)): Path<(String, String, String, String)>,
    raw_query: axum::extract::RawQuery,
) -> Response {
    let Some((info_hash, requested_idx)) = legacy_pair(&first, &second) else {
        crate::diagnostics::logging::log_unhandled(
            "matched legacy HLS segment wildcard but not a valid info-hash/idx pair (404)",
            StatusCode::NOT_FOUND.as_u16(),
            peer,
            &method,
            &uri,
            None,
            &headers,
        );
        return (
            StatusCode::NOT_FOUND,
            "legacy file/url HLS segment not found",
        )
            .into_response();
    };
    let file_idx = match resolve_legacy_file_idx(&state, &info_hash, &requested_idx).await {
        Ok(idx) => idx,
        Err(response) => return *response,
    };

    if variant.starts_with("mp4stream") {
        return compat::unsupported("legacy HLS MP4 segments");
    }

    if variant == "stream" || variant.starts_with("stream-") || variant.starts_with("stream-q-") {
        return get_segment(State(state), info_hash, file_idx, seg, raw_query.0).await;
    }

    compat::unsupported("legacy HLS segment variant")
}

fn legacy_pair(first: &str, second: &str) -> Option<(String, String)> {
    if compat::is_info_hash(first) && (second == "-1" || second.parse::<usize>().is_ok()) {
        Some((first.to_ascii_lowercase(), second.to_string()))
    } else {
        None
    }
}

/// Resolve a legacy path file index, accepting `-1` as "auto-pick the best
/// video file". Autoplay requests the next episode with `-1` because the
/// client does not know the file index before the torrent metadata loads.
async fn resolve_legacy_file_idx(
    state: &AppState,
    info_hash: &str,
    requested_idx: &str,
) -> Result<usize, Box<Response>> {
    if let Ok(idx) = requested_idx.parse::<usize>() {
        return Ok(idx);
    }

    let engine = state
        .stream_engine()
        .get_or_add_engine(info_hash)
        .await
        .map_err(|e| {
            tracing::error!(info_hash = %info_hash, error = %e, "failed to load engine for HLS");
            Box::new(
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Failed to load engine: {e}"),
                )
                    .into_response(),
            )
        })?;
    resolve_hls_file_idx(&engine, requested_idx, "")
        .await
        .map_err(|err| Box::new((StatusCode::NOT_FOUND, err).into_response()))
}

fn has_extension_ci(path: &str, ext: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn strip_extension_ci<'a>(path: &'a str, ext: &str) -> Option<&'a str> {
    let (name, extension) = path.rsplit_once('.')?;
    extension.eq_ignore_ascii_case(ext).then_some(name)
}

fn legacy_stream_playlist(resource: &str) -> bool {
    has_extension_ci(resource, "m3u8")
        && (resource.starts_with("stream-") || resource.starts_with("stream-q-"))
}

fn hls_v2_segment_alias(resource: &str) -> Option<String> {
    let segment = strip_extension_ci(resource, "ts")?;
    let segment = segment.strip_prefix("segment").unwrap_or(segment);
    let index = segment.parse::<usize>().ok()?;
    Some(format!("{index}.ts"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes the fake-ffmpeg PATH-mutating tests: PATH is
    /// process-global, so two of these running concurrently would spawn
    /// each other's scripts.
    static FAKE_FFMPEG_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    async fn fake_ffmpeg_test_lock() -> tokio::sync::MutexGuard<'static, ()> {
        FAKE_FFMPEG_TEST_LOCK.lock().await
    }

    #[test]
    fn uppercase_playlist_extension_preserves_audio_track() {
        assert_eq!(
            HlsPlaylistType::parse("audio-12.M3U8"),
            Some(HlsPlaylistType::Audio(12))
        );
    }

    #[test]
    fn uppercase_segment_extension_preserves_audio_indices() {
        assert_eq!(
            HlsSegmentTarget::parse("audio-3-17.TS").expect("valid audio segment"),
            HlsSegmentTarget::Audio {
                track_idx: 3,
                seg_idx: 17,
            }
        );
        assert_eq!(
            HlsSegmentTarget::parse("0.TS").expect("valid video segment"),
            HlsSegmentTarget::Video(0)
        );
    }

    #[test]
    fn uppercase_v2_aliases_are_canonicalized_for_segment_lookup() {
        assert_eq!(
            hls_v2_segment_alias("segment0.TS"),
            Some("0.ts".to_string())
        );
    }

    #[test]
    fn uppercase_master_playlist_extension_strips_for_routing() {
        assert_eq!(strip_extension_ci("hls.M3U8", "m3u8"), Some("hls"));
        assert_eq!(strip_extension_ci("master.M3U8", "m3u8"), Some("master"));
    }

    #[test]
    fn tracks_path_parsing_is_strict() {
        let hash = "a".repeat(40);
        assert_eq!(
            parse_tracks_path(&format!("{hash}/3")),
            Some((hash.clone(), 3))
        );
        assert_eq!(
            parse_tracks_path(&format!("/{hash}/3")),
            Some((hash.clone(), 3))
        );
        // Info hashes are case-insensitive identifiers; engines are
        // keyed by lowercase.
        assert_eq!(
            parse_tracks_path(&format!("{}/3", "A".repeat(40))),
            Some((hash.clone(), 3))
        );
        assert_eq!(parse_tracks_path(&format!("{hash}/3/extra")), None);
        assert_eq!(parse_tracks_path(&format!("{hash}/3/")), None);
        assert_eq!(parse_tracks_path(&format!("{hash}/x")), None);
        assert_eq!(parse_tracks_path(&hash), None);
        assert_eq!(parse_tracks_path("not-a-hash/3"), None);
    }

    #[test]
    fn legacy_pair_accepts_minus_one_and_lowercases_hash() {
        let lower = "a".repeat(40);
        assert_eq!(
            legacy_pair(&"A".repeat(40), "-1"),
            Some((lower.clone(), "-1".to_string()))
        );
        assert_eq!(
            legacy_pair(&lower, "12"),
            Some((lower.clone(), "12".to_string()))
        );
        assert_eq!(legacy_pair(&lower, "-2"), None);
        assert_eq!(legacy_pair(&lower, "x"), None);
        assert_eq!(legacy_pair("not-a-hash", "1"), None);
    }

    #[test]
    fn strip_extension_uses_the_last_dot() {
        assert_eq!(
            strip_extension_ci("archive.tar.m3u8", "m3u8"),
            Some("archive.tar")
        );
        assert!(!has_extension_ci("segment.tsx", "ts"));
        assert!(has_extension_ci("segment.ts", "ts"));
    }

    #[test]
    fn normalize_media_url_joins_relative_and_trims_trailing_question_mark() {
        assert_eq!(
            normalize_media_url("/stream/abc/1", "http://127.0.0.1:11470/"),
            "http://127.0.0.1:11470/stream/abc/1"
        );
        assert_eq!(
            normalize_media_url("http://cdn.example/movie.mp4?", "http://base.invalid"),
            "http://cdn.example/movie.mp4"
        );
        assert_eq!(
            normalize_media_url("http://cdn.example/movie.mp4", "http://base.invalid"),
            "http://cdn.example/movie.mp4"
        );
    }

    #[test]
    fn segment_parse_rejects_missing_or_wrong_extension() {
        assert!(HlsSegmentTarget::parse("17").is_err());
        assert!(HlsSegmentTarget::parse("17.mp4").is_err());
        assert!(HlsSegmentTarget::parse("audio-3.ts").is_err());
        assert!(HlsSegmentTarget::parse("audio-x-1.ts").is_err());
    }

    #[test]
    fn hls_stream_url_and_format_name_are_canonical() {
        assert_eq!(
            hls_stream_url("http://127.0.0.1:11470/", "abc", 2),
            "http://127.0.0.1:11470/stream/abc/2?enginefs-intent=hls"
        );
        assert_eq!(stremio_format_name("matroska"), "matroska,webm");
        assert_eq!(stremio_format_name("webm"), "matroska,webm");
        assert_eq!(stremio_format_name("mp4"), "mp4");
        assert_eq!(stremio_format_name("mov,mp4"), "mov,mp4");
    }

    #[tokio::test]
    async fn hls_destroy_and_burn_reject_unparsable_ids() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;
        let valid_id = format!("{}-0", "a".repeat(40));

        for malformed in ["garbage", "abc-0", "nothex-x"] {
            let destroy = hls_destroy(State(state.clone()), Path(malformed.to_owned())).await;
            assert_eq!(
                destroy.status(),
                StatusCode::BAD_REQUEST,
                "destroy with malformed id {malformed} must not report success"
            );
            let burn = hls_burn(Path(malformed.to_owned())).await;
            assert_eq!(
                burn.status(),
                StatusCode::BAD_REQUEST,
                "burn with malformed id {malformed} must not report success"
            );
        }

        let destroy = hls_destroy(State(state.clone()), Path(valid_id.clone())).await;
        assert_eq!(destroy.status(), StatusCode::OK);
        let burn = hls_burn(Path(valid_id)).await;
        assert_eq!(burn.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn tracks_missing_engine_is_404_in_both_url_forms() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;
        let hash = "b".repeat(40);

        let path_form = get_tracks_by_url(State(state.clone()), Path(format!("{hash}/0"))).await;
        assert_eq!(path_form.status(), StatusCode::NOT_FOUND);

        let raw_media_url = format!("http://example.com/{hash}/0");
        let media_url = urlencoding::encode(&raw_media_url);
        let media_form = get_tracks_by_url(State(state), Path(media_url.into_owned())).await;
        assert_eq!(
            media_form.status(),
            StatusCode::NOT_FOUND,
            "missing engine must 404 in the mediaURL form too (was silent empty 200)"
        );
    }

    /// Fake `ffmpeg` on PATH for spawn-fallback tests. `body` runs when the
    /// argv does not contain the bogus hardware encoder (which always
    /// exits 1, simulating a hardware encoder that crashes on startup).
    /// The fake is a POSIX shell script, so the guard and every test using
    /// it are Unix-only; gating them keeps the test build working on
    /// Windows (where `PermissionsExt` does not exist).
    #[cfg(unix)]
    struct FakeFfmpegGuard {
        previous: Option<String>,
    }

    #[cfg(unix)]
    impl FakeFfmpegGuard {
        fn install(dir: &std::path::Path, log: &std::path::Path, body: &str) -> Self {
            use std::os::unix::fs::PermissionsExt;

            let script = format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" >> \"{}\"\n\
                 case \"$*\" in *h264_bogus*) echo fake-hw-failure >&2; exit 1;; esac\n\
                 {body}\n",
                log.display()
            );
            let script_path = dir.join("ffmpeg");
            std::fs::write(&script_path, script).expect("write fake ffmpeg");
            std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod fake ffmpeg");

            let previous = std::env::var("PATH").ok();
            let new_path = match &previous {
                Some(old) if !old.is_empty() => format!("{}:{old}", dir.display()),
                _ => dir.display().to_string(),
            };
            // SAFETY: only this test spawns ffmpeg by bare name; PATH is
            // restored on drop and no other test in this binary reads it
            // concurrently (probe_hwaccel is not exercised in unit tests).
            unsafe {
                std::env::set_var("PATH", new_path);
            }
            Self { previous }
        }
    }

    #[cfg(unix)]
    impl Drop for FakeFfmpegGuard {
        fn drop(&mut self) {
            let value = self.previous.clone().unwrap_or_default();
            // SAFETY: see install().
            unsafe {
                std::env::set_var("PATH", value);
            }
        }
    }

    fn bogus_hw_config() -> enginefs::hls::TranscodeConfig {
        enginefs::hls::TranscodeConfig {
            hwaccel: Some(enginefs::hwaccel::HwAccelConfig {
                encoder: "h264_bogus".to_owned(),
                hwaccel: Some("vaapi".to_owned()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[cfg(unix)]
    fn argv_log(path: &std::path::Path) -> Vec<String> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(ToOwned::to_owned)
            .collect()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn hw_startup_crash_falls_back_to_software_encoder() {
        let _ffmpeg_lock = fake_ffmpeg_test_lock().await;
        let dir = tempfile::tempdir().expect("temp dir");
        let fake_bin = dir.path().join("bin");
        std::fs::create_dir_all(&fake_bin).expect("fake bin");
        let log = dir.path().join("argv.log");
        let _guard = FakeFfmpegGuard::install(&fake_bin, &log, "head -c 4096 /dev/zero; exit 0");

        let mut config = bogus_hw_config();
        assert!(config.uses_hardware_encoder());
        let (child, prefix) = spawn_segment_transcode("input.mkv", 0.0, 4.0, 0, None, &mut config)
            .await
            .expect("software fallback spawns successfully");
        assert!(
            !prefix.is_empty(),
            "fallback stream produced output before headers commit"
        );
        assert!(
            !config.uses_hardware_encoder(),
            "config must be switched to the software encoder"
        );
        let invocations = argv_log(&log);
        assert_eq!(
            invocations.len(),
            2,
            "hw attempt + software retry: {invocations:?}"
        );
        assert!(
            invocations[0].contains("h264_bogus"),
            "first attempt is hardware: {}",
            invocations[0]
        );
        assert!(
            invocations[1].contains("libx264"),
            "retry is software: {}",
            invocations[1]
        );
        drop(child);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn empty_ffmpeg_output_is_an_error_not_a_segment() {
        let _ffmpeg_lock = fake_ffmpeg_test_lock().await;
        let dir = tempfile::tempdir().expect("temp dir");
        let fake_bin = dir.path().join("bin");
        std::fs::create_dir_all(&fake_bin).expect("fake bin");
        let log = dir.path().join("argv.log");
        let _guard = FakeFfmpegGuard::install(&fake_bin, &log, "exit 0");

        // Software encoder exits 0 without output: error, no segment.
        let mut software = enginefs::hls::TranscodeConfig::browser();
        let error = spawn_segment_transcode("input.mkv", 0.0, 4.0, 0, None, &mut software)
            .await
            .expect_err("empty output must be an error");
        assert!(
            error.contains("no output"),
            "error names the cause: {error}"
        );

        // Hardware path: crash -> software retry -> also empty -> error,
        // with the config left switched to software.
        let mut hw = bogus_hw_config();
        let error = spawn_segment_transcode("input.mkv", 0.0, 4.0, 0, None, &mut hw)
            .await
            .expect_err("empty fallback output must be an error");
        assert!(
            error.contains("no output"),
            "error names the cause: {error}"
        );
        assert!(
            !hw.uses_hardware_encoder(),
            "fallback must have switched the config even though it failed"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn slow_first_output_beyond_five_seconds_is_not_a_failure() {
        let _ffmpeg_lock = fake_ffmpeg_test_lock().await;
        let dir = tempfile::tempdir().expect("temp dir");
        let fake_bin = dir.path().join("bin");
        std::fs::create_dir_all(&fake_bin).expect("fake bin");
        let log = dir.path().join("argv.log");
        // First output only after 6s: a slow torrent feeding ffmpeg via
        // the loopback stream produces exactly this shape. The old plain
        // 5s peek timeout failed the segment (and killed ffmpeg); the
        // wait must now keep going while the child is alive.
        let _guard =
            FakeFfmpegGuard::install(&fake_bin, &log, "sleep 6; head -c 4096 /dev/zero; exit 0");

        let mut config = enginefs::hls::TranscodeConfig::browser();
        let started = std::time::Instant::now();
        let (child, prefix) = spawn_segment_transcode("input.mkv", 0.0, 4.0, 0, None, &mut config)
            .await
            .expect("slow-but-alive encoder must produce a segment");
        assert!(
            started.elapsed() > std::time::Duration::from_secs(5),
            "peek must actually have waited past the old 5s timeout"
        );
        assert!(
            !prefix.is_empty(),
            "slow encoder produced output before headers commit"
        );
        drop(child);
    }

    #[tokio::test]
    async fn spawn_failure_falls_back_once_then_errors() {
        let _ffmpeg_lock = fake_ffmpeg_test_lock().await;
        let dir = tempfile::tempdir().expect("temp dir");
        let empty_bin = dir.path().join("empty-bin");
        std::fs::create_dir_all(&empty_bin).expect("empty bin");
        let previous = std::env::var("PATH").ok();
        // SAFETY: see FakeFfmpegGuard::install.
        unsafe {
            std::env::set_var("PATH", empty_bin.to_string_lossy().into_owned());
        }
        let mut config = bogus_hw_config();
        let result = spawn_segment_transcode("input.mkv", 0.0, 4.0, 0, None, &mut config).await;
        let restore_value = previous.clone().unwrap_or_default();
        // SAFETY: see FakeFfmpegGuard::install.
        unsafe {
            std::env::set_var("PATH", restore_value);
        }
        assert!(result.is_err(), "both spawns fail without ffmpeg on PATH");
        assert!(
            !config.uses_hardware_encoder(),
            "spawn-failure fallback must switch config to software before retrying"
        );
    }
}
