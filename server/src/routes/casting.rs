use crate::error::{AppError, AppResult};
use crate::net::{checked_resolved_addrs, is_non_public_host};
use crate::state::AppState;
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::header,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::process::Command;
use tokio_util::io::ReaderStream;

#[derive(Debug, Deserialize)]
pub(crate) struct TranscodeParams {
    pub video: String,
    pub time: Option<f64>,
    #[serde(rename = "audioTrack")]
    pub _audio_track: Option<usize>,
    pub fmp4: Option<String>,
    pub _subtitles: Option<String>,
    #[serde(rename = "subtitlesDelay")]
    pub _subtitles_delay: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct PlayerParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
    #[serde(
        rename = "audioTrack",
        alias = "audio_track",
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_track: Option<usize>,
}

struct ProcessStream<S> {
    inner: S,
    child: tokio::process::Child,
    stderr_tail: std::sync::Arc<std::sync::Mutex<String>>,
    exit_logged: bool,
}

impl<S: futures_util::Stream + Unpin> futures_util::Stream for ProcessStream<S> {
    type Item = S::Item;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let result = std::pin::Pin::new(&mut self.inner).poll_next(cx);
        if matches!(result, std::task::Poll::Ready(None)) && !self.exit_logged {
            self.exit_logged = true;
            match self.child.try_wait() {
                Ok(Some(status)) if !status.success() => {
                    let tail = self
                        .stderr_tail
                        .lock()
                        .map_or_else(|_| String::new(), |tail| tail.clone());
                    tracing::warn!(status = %status, ffmpeg_tail = %tail, "casting transcode ffmpeg exited with failure");
                }
                Ok(Some(_status)) => {}
                Ok(None) => {
                    tracing::debug!("casting transcode ffmpeg still running at stream EOF");
                }
                Err(error) => {
                    tracing::warn!(error = %error, "casting transcode ffmpeg exit status unavailable");
                }
            }
        }
        result
    }
}

/// Origin-only rendering of a URL token (scheme/host/explicit port, no
/// userinfo, path or query); opaque origins render scheme/host/port too.
fn url_origin_for_log(token: &str) -> Option<String> {
    let parsed = url::Url::parse(token).ok()?;
    let origin = parsed.origin().ascii_serialization();
    if origin != "null" {
        return Some(origin);
    }
    let host = parsed.host_str()?;
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    Some(match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    })
}

/// Redact one whitespace-delimited token: URLs collapse to their origin,
/// absolute local paths to their basename, everything else is kept.
fn sanitize_ffmpeg_token(token: &str) -> String {
    let prefix_len = token.len().saturating_sub(
        token
            .trim_start_matches(['"', '\'', '(', '[', '{', '<'])
            .len(),
    );
    let suffix_len = token[prefix_len..].len().saturating_sub(
        token[prefix_len..]
            .trim_end_matches(['"', '\'', ')', ']', '}', '>', ',', ';', ':'])
            .len(),
    );
    let (prefix, core, suffix) = (
        &token[..prefix_len],
        &token[prefix_len..token.len() - suffix_len],
        &token[token.len() - suffix_len..],
    );
    // URL check first: a query `?token=...` is not a `key=value` token.
    // The scheme-start scan preserves a `key=` prefix when one precedes
    // the URL.
    let redacted = if let Some(scheme_end) = core.find("://") {
        let scheme_start = core[..scheme_end]
            .rfind(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')))
            .map_or(0, |idx| idx + 1);
        format!(
            "{}{}",
            &core[..scheme_start],
            url_origin_for_log(&core[scheme_start..])
                .unwrap_or_else(|| "<redacted-url>".to_owned())
        )
    } else if let Some((head, rest)) = core
        .split_once('=')
        .filter(|(head, _)| !head.contains(['/', '?', ':', '\\']))
    {
        if rest.starts_with('/') || rest.starts_with('\\') {
            format!("{head}={}", sanitize_ffmpeg_token(rest))
        } else {
            core.to_owned()
        }
    } else if core.starts_with('/') || core.starts_with('\\') {
        let without_query = core.split('?').next().unwrap_or(core);
        std::path::Path::new(without_query).file_name().map_or_else(
            || "<path>".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    } else if core.len() >= 3
        && core.as_bytes()[1] == b':'
        && (core.as_bytes()[2] == b'/' || core.as_bytes()[2] == b'\\')
    {
        let without_query = core.split('?').next().unwrap_or(core);
        without_query
            .split(['/', '\\'])
            .rfind(|part| !part.is_empty())
            .unwrap_or("<path>")
            .to_owned()
    } else {
        core.to_owned()
    };
    format!("{prefix}{redacted}{suffix}")
}

/// One sanitized ffmpeg stderr line: the exact input (URL or local path)
/// is replaced by its sanitized rendering, any remaining URL/path tokens
/// are redacted token-wise, and the line is bounded so a chatty ffmpeg
/// cannot flood the log.
fn sanitize_ffmpeg_line(line: &str) -> String {
    line.split_whitespace()
        .map(sanitize_ffmpeg_token)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}

fn spawn_stderr_drain(
    mut stderr: tokio::process::ChildStderr,
    tail: std::sync::Arc<std::sync::Mutex<String>>,
    input: String,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let input_for_log = video_host_for_log(&input);
        let mut lines = BufReader::new(&mut stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if line.trim().is_empty() {
                continue;
            }
            let line = if input.is_empty() {
                line
            } else {
                line.replace(&input, &input_for_log)
            };
            if let Ok(mut slot) = tail.lock() {
                *slot = sanitize_ffmpeg_line(&line);
            }
        }
    })
}

/// Origin-only rendering of the requested video URL for log lines.
fn video_host_for_log(video_url: &str) -> String {
    url::Url::parse(video_url).map_or_else(
        |_| "<local-or-invalid>".to_owned(),
        |parsed| parsed.origin().ascii_serialization(),
    )
}

/// Client-supplied ids are path data: bound and strip control characters so
/// they cannot forge log lines.
fn log_safe_token(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct PlayerControlResponse {
    #[serde(rename = "deviceId")]
    pub device_id: String,
    pub status: &'static str,
    pub params: PlayerParams,
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list_devices))
        .route("/transcode", get(transcode))
        .route("/convert", get(transcode))
        .route("/{devID}", get(get_device))
        .route("/{devID}/player", get(player_control).post(player_control))
}

pub(crate) async fn list_devices(
    axum::extract::State(state): axum::extract::State<AppState>,
) -> impl IntoResponse {
    let devices = state.devices.read().await;
    Json(devices.clone())
}

pub(crate) async fn get_device(Path(dev_id): Path<String>) -> AppResult<Json<crate::ssdp::Device>> {
    tracing::debug!(device_id = %log_safe_token(&dev_id), "casting device lookup is not implemented");
    Err(AppError::not_found(format!("Device {dev_id} not found")))
}

fn is_local_server_url(url: &url::Url, base_origin: Option<&url::Url>, server_port: u16) -> bool {
    if base_origin.is_some_and(|base| url.origin() == base.origin()) {
        return true;
    }
    if url.port_or_known_default() != Some(server_port) {
        return false;
    }
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// Casting only accepts HTTP(S) inputs. Destinations are limited to the
/// local Stremio server (which streams torrents and local addons) or public
/// internet hosts, so the endpoint cannot be used to read local files or
/// probe private network services through ffmpeg.
fn validate_casting_input_url(
    video: &str,
    base_url: &str,
    server_port: u16,
) -> Result<url::Url, AppError> {
    let url =
        url::Url::parse(video).map_err(|_| AppError::bad_request("Invalid casting video URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::bad_request(
            "Casting video URL must use http or https",
        ));
    }
    if url.host().is_none() {
        return Err(AppError::bad_request(
            "Casting video URL must include a host",
        ));
    }
    let base_origin = url::Url::parse(base_url).ok();
    if is_local_server_url(&url, base_origin.as_ref(), server_port) {
        return Ok(url);
    }
    if is_non_public_host(&url) {
        return Err(AppError::bad_request(
            "Casting video URL must point to a public host or the local server",
        ));
    }
    Ok(url)
}

async fn validate_casting_video(
    video: &str,
    base_url: &str,
    server_port: u16,
) -> Result<url::Url, AppError> {
    let url = validate_casting_input_url(video, base_url, server_port)?;
    let base_origin = url::Url::parse(base_url).ok();
    if is_local_server_url(&url, base_origin.as_ref(), server_port) {
        return Ok(url);
    }
    if let Some(url::Host::Domain(domain)) = url.host() {
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs = tokio::net::lookup_host((domain, port))
            .await
            .map_err(|_| AppError::bad_request("Failed to resolve casting video host"))?;
        checked_resolved_addrs(domain, addrs).map_err(|_| {
            AppError::bad_request(
                "Casting video URL must point to a public host or the local server",
            )
        })?;
    }
    Ok(url)
}

pub(crate) async fn transcode(
    State(state): State<AppState>,
    Query(params): Query<TranscodeParams>,
) -> AppResult {
    let video_url = validate_casting_video(&params.video, &state.base_url, state.http_addr.port())
        .await?
        .to_string();
    let offset = params.time.unwrap_or(0.0);
    if !offset.is_finite() || offset < 0.0 {
        return Err(AppError::bad_request(
            "Casting seek offset must be a finite non-negative number",
        ));
    }
    let is_fmp4 = params.fmp4.is_some();
    let offset_str = offset.to_string();

    let mut cmd = Command::new("ffmpeg");
    cmd.kill_on_drop(true);
    cmd.args([
        "-nostdin",
        // Refuse redirects: the initial URL is validated above, but ffmpeg
        // resolves redirect targets itself and could be bounced to a private
        // address or loopback service.
        "-max_redirects",
        "0",
        "-protocol_whitelist",
        "http,https,tcp,tls,crypto",
        "-copyts",
        "-ss",
        &offset_str,
        "-i",
        &video_url,
    ])
    .args([
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-tune",
        "zerolatency",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-threads",
        "0",
    ]);

    if is_fmp4 {
        cmd.args(["-movflags", "frag_keyframe+empty_moov", "-f", "mp4"]);
    } else {
        cmd.args(["-f", "matroska"]);
    }

    cmd.arg("pipe:1");
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let log_host = video_host_for_log(&video_url);
    tracing::debug!(host = %log_host, offset_secs = offset, fmp4 = is_fmp4, "starting casting transcode");
    let mut child = cmd.spawn().map_err(|e| {
        tracing::error!(host = %log_host, error = %e, "failed to spawn casting ffmpeg");
        AppError::internal(anyhow::anyhow!("Failed to spawn ffmpeg: {e}"))
    })?;

    let stdout = child.stdout.take().expect("Failed to open stdout");
    let stderr_tail = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let _stderr_drain = child.stderr.take().map_or_else(
        || tokio::task::spawn(async {}),
        |stderr| {
            spawn_stderr_drain(
                stderr,
                std::sync::Arc::clone(&stderr_tail),
                video_url.clone(),
            )
        },
    );
    let stream = ProcessStream {
        inner: ReaderStream::new(stdout),
        child,
        stderr_tail,
        exit_logged: false,
    };

    let content_type = if is_fmp4 {
        "video/mp4"
    } else {
        "video/x-matroska"
    };

    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::TRANSFER_ENCODING, "chunked")
        .header("transferMode.dlna.org", "Streaming")
        .header(
            "contentFeatures.dlna.org",
            "DLNA.ORG_OP=01;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01300000000000000000000000000000",
        )
        .body(Body::from_stream(stream))
        .map_err(|e| AppError::internal(anyhow::anyhow!("Failed to build response: {e}")))
}

pub(crate) async fn player_control(
    method: axum::http::Method,
    Path(dev_id): Path<String>,
    Query(query_params): Query<PlayerParams>,
    body: Option<Json<PlayerParams>>,
) -> Json<PlayerControlResponse> {
    tracing::debug!(
        device_id = %log_safe_token(&dev_id),
        method = %method,
        "casting player control is not implemented"
    );
    let params = if method == axum::http::Method::POST {
        body.map_or(query_params, |Json(b)| b)
    } else {
        query_params
    };

    Json(PlayerControlResponse {
        device_id: dev_id,
        status: "not_implemented",
        params,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        TranscodeParams, log_safe_token, sanitize_ffmpeg_line, transcode, validate_casting_video,
        video_host_for_log,
    };
    use axum::extract::{Query, State};

    #[tokio::test]
    async fn casting_input_allows_only_http_local_or_public_targets() {
        let base = "http://127.0.0.1:11470";
        for allowed in [
            "http://127.0.0.1:11470/abc/0/video.mkv?x=1",
            "http://localhost:11470/abc/0/video.mkv",
            "https://8.8.8.8:8443/movie.mkv",
            "http://[2606:4700:4700::1111]/movie.mkv",
        ] {
            assert!(
                validate_casting_video(allowed, base, 11470).await.is_ok(),
                "{allowed} must be accepted"
            );
        }
        for rejected in [
            "file:///etc/passwd",
            "/etc/passwd",
            "concat:/etc/passwd",
            "rtsp://8.8.8.8/stream",
            "ftp://8.8.8.8/movie.mkv",
            "http://127.0.0.1:9999/local.mkv",
            "http://localhost:9999/local.mkv",
            "http://169.254.169.254/latest/meta-data",
            "http://10.0.0.1/video.mkv",
            "http://[::1]:9999/video.mkv",
        ] {
            assert!(
                validate_casting_video(rejected, base, 11470).await.is_err(),
                "{rejected} must be rejected"
            );
        }
    }

    #[tokio::test]
    async fn transcode_rejects_disallowed_input_before_spawning_ffmpeg() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = crate::state::AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;

        for video in [
            "file:///etc/passwd",
            "/etc/passwd",
            "concat:/etc/passwd",
            "rtsp://8.8.8.8/stream",
        ] {
            let result = transcode(
                State(state.clone()),
                Query(TranscodeParams {
                    video: video.to_owned(),
                    time: Some(0.0),
                    _audio_track: None,
                    fmp4: None,
                    _subtitles: None,
                    _subtitles_delay: None,
                }),
            )
            .await;
            let Err(error) = result else {
                panic!("{video} must be rejected");
            };
            assert!(
                matches!(error, crate::error::AppError::BadRequest(_)),
                "{video} must be a bad request: {error}"
            );
        }
    }

    #[test]
    fn ffmpeg_lines_and_video_urls_are_sanitized_for_logs() {
        let line = sanitize_ffmpeg_line("http://127.0.0.1:11470/x.mkv?token=sekrit failed");
        assert!(!line.contains("sekrit"), "{line}");
        assert!(!line.contains("x.mkv"), "{line}");
        let line =
            sanitize_ffmpeg_line("Input #0 from '/home/alice/Movies/Film.mkv?token=sekrit':");
        assert!(!line.contains("alice"), "{line}");
        assert!(!line.contains("sekrit"), "{line}");
        assert!(line.contains("Film.mkv"), "{line}");
        let line =
            sanitize_ffmpeg_line("https://user:pw@cdn.example/KEY/movie.mkv?sig=sekrit failed");
        assert!(!line.contains("sekrit"), "{line}");
        assert!(!line.contains("KEY"), "{line}");
        assert!(!line.contains("pw"), "{line}");
        assert_eq!(
            video_host_for_log("https://user:pw@cdn.example:8443/movie.mkv?sig=sekrit"),
            "https://cdn.example:8443"
        );
        assert_eq!(video_host_for_log("/local/file.mkv"), "<local-or-invalid>");
    }

    #[test]
    fn client_ids_cannot_forge_log_lines() {
        assert_eq!(log_safe_token("dev\nFAKE error line"), "devFAKE error line");
    }
}
