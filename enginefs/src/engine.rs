use crate::backend::{
    EngineStats, PeerStat, SubtitleTrack, TorrentHandle, priorities::PlaybackIntent,
};
use crate::error::{EngineError, Result as EngineResult};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{Mutex, OnceCell};

use crate::files::FileHandle;
use regex::Regex;
use std::sync::LazyLock;

static RE_SXE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[sS](\d+)[eE](\d+)").expect("valid regex"));
static RE_XX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)x(\d+)").expect("valid regex"));

type ProbeCell = Arc<OnceCell<Result<crate::hls::ProbeResult, EngineError>>>;
type ProbeInflight = HashMap<usize, ProbeCell>;
type OpensubHashCell = Arc<OnceCell<Result<String, EngineError>>>;
type OpensubHashInflight = HashMap<usize, OpensubHashCell>;

/// Parsed season and episode numbers used to match series files in a torrent.
#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct SeriesInfo {
    /// Season number, if specified.
    pub season: Option<usize>,
    /// Episode number, if specified.
    pub episode: Option<usize>,
}

/// Per-torrent streaming state and media inspection coordinator.
#[derive(Debug)]
pub struct Engine<H: TorrentHandle> {
    /// Lowercase hex info hash of the torrent.
    pub info_hash: String,
    /// Backend torrent handle.
    pub handle: H,
    /// Unix timestamp (seconds) when this torrent was last accessed.
    pub last_accessed: AtomicU64,
    /// Count of active open file streams.
    pub active_streams: Arc<AtomicUsize>,
    /// Cached `ffprobe` results keyed by file index.
    pub probe_cache: Mutex<HashMap<usize, crate::hls::ProbeResult>>,
    probe_inflight: Mutex<ProbeInflight>,
    opensub_hash_cache: Mutex<HashMap<usize, String>>,
    opensub_hash_inflight: Mutex<OpensubHashInflight>,
    /// Whether this torrent was paused by the idle seeding-disabled policy.
    /// A new playback request resumes it before making a file wanted.
    pub idle_paused: AtomicBool,
}

impl<H: TorrentHandle> Engine<H> {
    /// Creates a new [`Engine`] wrapping `handle` for `info_hash`.
    pub fn new_with_handle(handle: H, info_hash: &str) -> Self {
        Self {
            info_hash: info_hash.to_string(),
            handle,
            last_accessed: AtomicU64::new(crate::now_secs()),
            active_streams: Arc::new(AtomicUsize::new(0)),
            probe_cache: Mutex::new(HashMap::new()),
            probe_inflight: Mutex::new(HashMap::new()),
            opensub_hash_cache: Mutex::new(HashMap::new()),
            opensub_hash_inflight: Mutex::new(HashMap::new()),
            idle_paused: AtomicBool::new(false),
        }
    }

    /// Updates the last-accessed timestamp to the current time.
    pub fn touch(&self) {
        self.last_accessed
            .store(crate::now_secs(), Ordering::Relaxed);
    }

    /// Probes the media file at `file_idx` (using cached results when available).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] if the probe times out or `ffprobe` fails.
    pub async fn get_probe_result(
        &self,
        file_idx: usize,
        fallback_url: &str,
    ) -> EngineResult<crate::hls::ProbeResult> {
        self.get_probe_result_with(file_idx, || self.run_probe(file_idx, fallback_url))
            .await
    }

    async fn get_probe_result_with<F, Fut>(
        &self,
        file_idx: usize,
        run: F,
    ) -> EngineResult<crate::hls::ProbeResult>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = EngineResult<crate::hls::ProbeResult>>,
    {
        let cache = self.probe_cache.lock().await;
        if let Some(res) = cache.get(&file_idx) {
            if res.is_hls_ready() {
                tracing::debug!(
                    "[HLS STREAMING] Using cached probe result for file {}",
                    file_idx
                );
                return Ok(res.clone());
            }
            tracing::warn!(
                file_idx,
                streams = res.streams.len(),
                duration = res.duration,
                "Ignoring incomplete cached HLS probe result"
            );
        }
        drop(cache); // Release lock before potentially slow operations

        let inflight = {
            let mut probes = self.probe_inflight.lock().await;
            Arc::clone(
                probes
                    .entry(file_idx)
                    .or_insert_with(|| Arc::new(OnceCell::new())),
            )
        };
        let result = inflight.get_or_init(run).await.clone();
        {
            let mut probes = self.probe_inflight.lock().await;
            if probes
                .get(&file_idx)
                .is_some_and(|current| Arc::ptr_eq(current, &inflight))
            {
                probes.remove(&file_idx);
            }
        }
        let res = result?;

        if res.is_hls_ready() {
            let mut cache = self.probe_cache.lock().await;
            cache.insert(file_idx, res.clone());
        }
        Ok(res)
    }

    async fn run_probe(
        &self,
        file_idx: usize,
        fallback_url: &str,
    ) -> EngineResult<crate::hls::ProbeResult> {
        let startup = Instant::now();
        tracing::debug!(
            "[HLS STREAMING] Preparing file {} for HLS playback",
            file_idx
        );

        let native_lifecycle = self.handle.manages_playback_lifecycle();
        if !native_lifecycle {
            let prepare_start = Instant::now();
            self.handle.prepare_file_for_streaming(file_idx).await?;
            tracing::debug!(
                "startup: prepare_file_for_streaming completed in {:?} for probe file {}",
                prepare_start.elapsed(),
                file_idx
            );
        }

        let can_probe_local = !native_lifecycle || self.handle.is_file_complete(file_idx).await;
        let (probe_path, probe_source) = if can_probe_local {
            if let Some(local_path) = self.handle.get_file_path(file_idx).await {
                tracing::debug!(
                    file = %std::path::Path::new(&local_path).file_name().map_or_else(
                        || "<root>".to_owned(),
                        |name| name.to_string_lossy().into_owned()
                    ),
                    "Probing via local file path"
                );
                (local_path, "local-file")
            } else {
                tracing::debug!(
                    path = fallback_url.split('?').next().unwrap_or(fallback_url),
                    "Probing via HTTP fallback"
                );
                (fallback_url.to_string(), "stream-url")
            }
        } else {
            tracing::debug!(
                file_idx,
                "Incomplete libtorrent file will be probed through the loopback stream"
            );
            (fallback_url.to_string(), "stream-url")
        };

        let probe_start = Instant::now();
        let mut res = crate::hls::HlsEngine::probe_video(&probe_path).await?;
        tracing::debug!(
            "startup: probe finished in {:?} via {} (streams={}, duration={:.2}s, total={:?})",
            probe_start.elapsed(),
            probe_source,
            res.streams.len(),
            res.duration,
            startup.elapsed()
        );

        if !res.is_hls_ready() && probe_source == "local-file" {
            tracing::warn!(
                file_idx,
                streams = res.streams.len(),
                duration = res.duration,
                "Local file probe did not produce playable HLS metadata; retrying via stream URL"
            );
            let stream_probe_start = Instant::now();
            let stream_res = crate::hls::HlsEngine::probe_video(fallback_url).await?;
            tracing::debug!(
                "startup: fallback stream probe finished in {:?} (streams={}, duration={:.2}s, total={:?})",
                stream_probe_start.elapsed(),
                stream_res.streams.len(),
                stream_res.duration,
                startup.elapsed()
            );
            res = stream_res;
        }

        if !res.is_hls_ready() {
            tracing::warn!(
                file_idx,
                streams = res.streams.len(),
                duration = res.duration,
                "HLS probe result is incomplete; leaving it uncached so a later request can recover"
            );
        }
        Ok(res)
    }

    /// Heuristically selects the primary media file index in the torrent.
    pub async fn guess_file_index(
        &self,
        series_info: Option<&crate::engine::SeriesInfo>,
    ) -> Option<usize> {
        let files = self.handle.get_files().await;

        let media_extensions = [
            ".mkv", ".avi", ".mp4", ".wmv", ".mov", ".mpg", ".ts", ".webm", ".flac", ".mp3",
            ".wav", ".wma", ".aac", ".ogg",
        ];

        let mut media_files = Vec::new();

        for (idx, file) in files.iter().enumerate() {
            let filename = file.name.to_lowercase();
            if media_extensions.iter().any(|ext| filename.ends_with(ext)) {
                media_files.push((idx, file.length, filename));
            }
        }

        if media_files.is_empty() {
            return None;
        }

        if let Some(series) = series_info {
            let mut candidates = Vec::new();
            for (idx, length, filename) in &media_files {
                let mut found_s = None;
                let mut found_e = None;

                if let Some(caps) = RE_SXE.captures(filename) {
                    found_s = caps.get(1).and_then(|m| m.as_str().parse::<usize>().ok());
                    found_e = caps.get(2).and_then(|m| m.as_str().parse::<usize>().ok());
                } else if let Some(caps) = RE_XX.captures(filename) {
                    found_s = caps.get(1).and_then(|m| m.as_str().parse::<usize>().ok());
                    found_e = caps.get(2).and_then(|m| m.as_str().parse::<usize>().ok());
                }

                let s_match = series.season.is_none() || found_s == series.season;
                let e_match = series.episode.is_none() || found_e == series.episode;

                if s_match && e_match && (found_s.is_some() || found_e.is_some()) {
                    candidates.push((*idx, *length));
                }
            }
            if !candidates.is_empty() {
                return candidates
                    .into_iter()
                    .max_by_key(|&(_, len)| len)
                    .map(|(idx, _)| idx);
            }
        }

        // Fallback to largest media file
        media_files
            .into_iter()
            .max_by_key(|&(_, len, _)| len)
            .map(|(idx, _, _)| idx)
    }

    /// Returns current torrent and active-stream statistics.
    pub async fn get_statistics(&self) -> EngineStats {
        self.touch();
        let mut stats = self.handle.stats().await;

        let guessed_file_idx = self.guess_file_index(None).await.unwrap_or(0);

        if guessed_file_idx < stats.files.len() {
            let file = &stats.files[guessed_file_idx];
            stats.stream_name = file.name.clone();
            stats.stream_len = file.length;

            // Derive stream progress from the streaming file's own
            // downloaded/length, NOT the torrent's total_wanted set. During cold
            // start the file baseline is dropped to 0 so only a few metadata
            // pieces are "wanted"; total_wanted_done/total_wanted then spikes
            // toward 100% just before playback until the head priorities widen
            // the wanted set again. The per-file fraction is stable across those
            // priority changes (downloaded counts verified pieces in range).
            if file.length > 0 {
                #[expect(
                    clippy::cast_precision_loss,
                    clippy::as_conversions,
                    reason = "Coarse progress ratio for UI statistics"
                )]
                let ratio = file.downloaded as f64 / file.length as f64;
                stats.stream_progress = ratio.min(1.0);
            }

            tracing::debug!(
                "get_statistics: file_idx={} file.progress={:.2}% total_done={} stream_progress={:.2}%",
                guessed_file_idx,
                file.progress * 100.0,
                stats.downloaded,
                stats.stream_progress * 100.0
            );
        } else {
            tracing::debug!(
                "get_statistics: guessed_file_idx {} >= stats.files.len() {}",
                guessed_file_idx,
                stats.files.len()
            );
        }

        stats
    }

    /// Opens a stream handle for `file_idx` starting at `start_offset`.
    pub async fn get_file(
        self: &Arc<Self>,
        file_idx: usize,
        start_offset: u64,
        priority: u8,
    ) -> Option<FileHandle<H>> {
        let intent = if priority == 255 {
            PlaybackIntent::InternalProbe
        } else if priority == 0 {
            PlaybackIntent::Background
        } else if start_offset == 0 {
            PlaybackIntent::DirectInitial
        } else {
            PlaybackIntent::DirectSeek
        };
        self.get_file_with_intent(file_idx, start_offset, priority, intent)
            .await
    }

    /// Opens a stream handle for `file_idx` with an explicit [`PlaybackIntent`].
    pub async fn get_file_with_intent(
        self: &Arc<Self>,
        file_idx: usize,
        start_offset: u64,
        priority: u8,
        intent: PlaybackIntent,
    ) -> Option<FileHandle<H>> {
        let startup = Instant::now();
        tracing::debug!(
            "[STREAMING] Preparing file {} for playback (offset={}, intent={:?})",
            file_idx,
            start_offset,
            intent
        );

        self.touch();

        let files = self.handle.get_files().await;
        if file_idx >= files.len() {
            return None;
        }

        let length = files[file_idx].length;
        let name = files[file_idx].name.clone();

        // Estimate the total container bitrate from cached probe metadata.
        // A direct stream should never wait for a probe just to size its window.
        let bitrate = {
            let cache = self.probe_cache.lock().await;
            cache.get(&file_idx).and_then(|res| {
                if res.duration.is_finite() && res.duration >= 1.0 && length > 0 {
                    #[expect(
                        clippy::as_conversions,
                        clippy::cast_precision_loss,
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "Approximate positive container bitrate for read-ahead"
                    )]
                    let bytes_per_second = (length as f64 / res.duration).ceil() as u64;
                    Some(bytes_per_second)
                } else {
                    res.streams
                        .iter()
                        .filter(|s| matches!(s.codec_type.as_str(), "video" | "audio"))
                        .filter_map(|s| s.bitrate)
                        .reduce(u64::saturating_add)
                        .map(|bits| bits.div_ceil(8))
                }
            })
        };
        if let Some(br) = bitrate {
            tracing::debug!(
                "get_file: using bitrate {} B/s from probe cache for file {}",
                br / 8,
                file_idx
            );
        }

        if !self.handle.manages_playback_lifecycle()
            && priority != 255
            && start_offset == 0
            && matches!(
                intent,
                PlaybackIntent::DirectInitial | PlaybackIntent::HlsInitial
            )
        {
            let prepare_start = Instant::now();
            if let Err(e) = self.handle.prepare_file_for_streaming(file_idx).await {
                tracing::warn!(file_idx, error = %e, "get_file: prepare_file_for_streaming failed");
                // Continue anyway - the file reader will block on pieces as needed
            } else {
                tracing::debug!(
                    "startup: direct prepare_file_for_streaming completed in {:?} for file {}",
                    prepare_start.elapsed(),
                    file_idx
                );
            }
        } else {
            tracing::debug!(
                "get_file: skipping prepare_file_for_streaming for file {} offset {} priority {}",
                file_idx,
                start_offset,
                priority
            );
        }

        let reader_start = Instant::now();
        let reader = self
            .handle
            .get_file_reader(file_idx, start_offset, priority, bitrate, intent)
            .await
            .ok()?;
        tracing::debug!(
            "startup: get_file_reader returned in {:?} for file {} offset {} (total={:?})",
            reader_start.elapsed(),
            file_idx,
            start_offset,
            startup.elapsed()
        );

        self.active_streams.fetch_add(1, Ordering::Relaxed);

        // Use raw reader directly for better performance
        // The libtorrent backend reads from local files, caching adds overhead
        Some(FileHandle::new(length, name, reader, Arc::clone(self)))
    }

    /// Computes or returns the cached `OpenSubtitles` hash for `file_idx`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] if the file is missing, unreadable, or hashing times out.
    pub async fn get_opensub_hash(self: &Arc<Self>, file_idx: usize) -> EngineResult<String> {
        if !self.handle.manages_playback_lifecycle() {
            return self.calculate_opensub_hash(file_idx).await;
        }
        if let Some(hash) = self.opensub_hash_cache.lock().await.get(&file_idx).cloned() {
            return Ok(hash);
        }

        let inflight = {
            let mut hashes = self.opensub_hash_inflight.lock().await;
            Arc::clone(
                hashes
                    .entry(file_idx)
                    .or_insert_with(|| Arc::new(OnceCell::new())),
            )
        };
        let result = inflight
            .get_or_init(|| async {
                tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    self.calculate_opensub_hash(file_idx),
                )
                .await
                .map_err(|_| {
                    EngineError::Timeout(
                        "OpenSub hash reader timed out after 15 seconds".to_string(),
                    )
                })?
            })
            .await
            .clone();
        {
            let mut hashes = self.opensub_hash_inflight.lock().await;
            if hashes
                .get(&file_idx)
                .is_some_and(|current| Arc::ptr_eq(current, &inflight))
            {
                hashes.remove(&file_idx);
            }
        }
        match result {
            Ok(hash) => {
                self.opensub_hash_cache
                    .lock()
                    .await
                    .insert(file_idx, hash.clone());
                Ok(hash)
            }
            Err(error) => Err(error),
        }
    }

    async fn calculate_opensub_hash(self: &Arc<Self>, file_idx: usize) -> EngineResult<String> {
        let files = self.handle.get_files().await;
        if file_idx >= files.len() {
            return Err(EngineError::FileIndexOutOfRange {
                index: file_idx,
                max: files.len(),
            });
        }
        let file_len = files[file_idx].length;

        let file_opt = self.get_file(file_idx, 0, 255).await;
        let mut file = file_opt.ok_or_else(|| {
            EngineError::FileNotFound(format!("File handle {file_idx} unavailable"))
        })?;

        let chunk_size = 65_536_u64;
        let head_size = usize::try_from(std::cmp::min(file_len, chunk_size)).unwrap_or(65_536);
        let tail_size = head_size;

        let mut head = vec![0u8; head_size];
        file.seek(std::io::SeekFrom::Start(0)).await?;
        file.read_exact(&mut head).await?;

        let mut tail = vec![0u8; tail_size];
        let start_pos = file_len.saturating_sub(chunk_size);
        file.seek(std::io::SeekFrom::Start(start_pos)).await?;
        file.read_exact(&mut tail).await?;

        let mut hash = file_len;

        for chunk in head.chunks(8) {
            let mut buf = [0u8; 8];
            let len = chunk.len();
            buf[..len].copy_from_slice(chunk);
            hash = hash.wrapping_add(u64::from_le_bytes(buf));
        }

        for chunk in tail.chunks(8) {
            let mut buf = [0u8; 8];
            let len = chunk.len();
            buf[..len].copy_from_slice(chunk);
            hash = hash.wrapping_add(u64::from_le_bytes(buf));
        }

        Ok(format!("{hash:016x}"))
    }

    /// Discovers external and embedded subtitle tracks for the active media file.
    pub async fn find_subtitle_tracks(&self) -> Vec<SubtitleTrack> {
        tracing::debug!(
            "[SUBTITLES] find_subtitle_tracks called for info_hash={}",
            self.info_hash
        );
        let mut tracks = Vec::new();
        let files = self.handle.get_files().await;

        // 1. Find external subtitle files in the torrent
        for (idx, file) in files.iter().enumerate() {
            let filename = file.name.clone();
            let path = std::path::PathBuf::from(&filename);
            if let Some(ext) = path.extension()
                && let Some(ext_str) = ext.to_str()
            {
                let ext_lower = ext_str.to_lowercase();
                if ["srt", "vtt", "sub", "idx", "txt", "ssa", "ass"].contains(&ext_lower.as_str()) {
                    tracing::debug!("[SUBTITLES] Found external subtitle: {}", filename);
                    tracks.push(SubtitleTrack {
                        id: idx,
                        name: filename,
                        size: file.length,
                    });
                }
            }
        }

        // 2. Check for embedded subtitles in the main video file
        // Find the largest video file (likely the main content)
        let video_extensions = ["mkv", "mp4", "avi", "webm", "mov"];
        let video_file = files
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                let path = std::path::PathBuf::from(&f.name);
                path.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| video_extensions.contains(&e.to_lowercase().as_str()))
            })
            .max_by_key(|(_, f)| f.length);

        if let Some((file_idx, file)) = video_file {
            tracing::debug!(
                "[SUBTITLES] Main video file found: {} (idx={})",
                file.name,
                file_idx
            );

            if let Some(file_path) = self.handle.get_file_path(file_idx).await {
                // Prepare the file first so its header pieces are available to the probe.
                if let Err(e) = self.handle.prepare_file_for_streaming(file_idx).await {
                    tracing::warn!(file_idx, error = %e, "[SUBTITLES] prepare_file_for_streaming failed");
                    // Continue anyway, probe might fail but worth a try
                }

                tracing::debug!(
                    file = %std::path::Path::new(&file_path).file_name().map_or_else(
                        || "<root>".to_owned(),
                        |name| name.to_string_lossy().into_owned()
                    ),
                    "[SUBTITLES] Probing file"
                );
                match probe_embedded_subtitles(&file_path).await {
                    Ok(embedded) => {
                        tracing::debug!("[SUBTITLES] Probed {} embedded tracks", embedded.len());
                        for (stream_idx, lang, title) in embedded {
                            // Create a special ID format for embedded subs: 1000 + stream_idx
                            let id = 1000 + stream_idx;
                            let name = if let Some(t) = title {
                                format!("{} ({})", t, lang.unwrap_or_else(|| "und".to_string()))
                            } else {
                                format!(
                                    "Track {} ({})",
                                    stream_idx,
                                    lang.unwrap_or_else(|| "und".to_string())
                                )
                            };
                            tracks.push(SubtitleTrack {
                                id,
                                name,
                                size: 0, // Embedded subs don't have a file size
                            });
                        }
                    }
                    Err(e) => {
                        tracing::error!("[SUBTITLES] Probe failed: {}", e);
                    }
                }
            } else {
                tracing::warn!(
                    "[SUBTITLES] Could not get file path for probing idx={}",
                    file_idx
                );
            }
        } else {
            tracing::warn!("[SUBTITLES] No main video file found to probe");
        }

        tracks
    }

    /// Returns per-peer statistics for the torrent.
    pub fn get_peer_stats(&self) -> Vec<PeerStat> {
        // Placeholder for now, handle stats() returns EngineStats which has peers count but not per-peer stats yet
        Vec::new()
    }

    /// Extract embedded subtitle track to VTT format.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] if `track_id` is invalid, the file is missing, or `ffmpeg` fails.
    pub async fn extract_embedded_subtitle(
        &self,
        file_idx: usize,
        track_id: usize,
    ) -> EngineResult<String> {
        // Special ID format: 1000 + stream_index
        if track_id < 1000 {
            return Err(EngineError::InvalidTrack(format!(
                "Invalid embedded track ID: {track_id}"
            )));
        }
        let stream_index = track_id - 1000;

        let file_path = self.handle.get_file_path(file_idx).await.ok_or_else(|| {
            EngineError::FileNotFound(format!("File {file_idx} not found locally"))
        })?;

        // Prepare file for streaming first to ensure we have enough data
        self.handle
            .prepare_file_for_streaming(file_idx)
            .await
            .map_err(|e| EngineError::Other(e.to_string()))?;

        // Use ffmpeg to extract and convert to VTT
        // ffmpeg -i input.mkv -map 0:s:INDEX -c:s webvtt -f webvtt -
        let mut cmd = tokio::process::Command::new("ffmpeg");
        cmd.kill_on_drop(true);

        // Add hardware acceleration flags if available (might speed up decoding even for subs)
        cmd.arg("-y"); // Overwrite output (though we output to stdout)
        cmd.arg("-i").arg(&file_path);

        // Map the specific subtitle stream
        // Note: stream_index from probe is absolute index among subtitles
        // So we use -map 0:s:INDEX
        cmd.args(["-map", &format!("0:s:{stream_index}")]);

        // Convert to WebVTT
        cmd.args(["-c:s", "webvtt"]);
        cmd.args(["-f", "webvtt"]);

        // Output to stdout
        cmd.arg("-");

        let output = cmd.output().await?;

        if !output.status.success() {
            let stderr =
                sanitize_process_stderr(&String::from_utf8_lossy(&output.stderr), &file_path);
            return Err(EngineError::Extraction(format!(
                "FFmpeg extraction failed: {stderr}"
            )));
        }

        let content =
            String::from_utf8(output.stdout).map_err(|e| EngineError::Extraction(e.to_string()))?;

        Ok(content)
    }
}

/// Bounded stderr for logs/errors: the input path (often a full local path)
/// is collapsed to its basename and the text truncated.
fn sanitize_process_stderr(stderr: &str, input: &str) -> String {
    let basename = std::path::Path::new(input).file_name().map_or_else(
        || "<input>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    stderr.replace(input, &basename).chars().take(300).collect()
}

/// Confirmed media track metadata returned by probing an exact file path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProbedTrack {
    /// Zero-based index within tracks of the same kind.
    pub index: usize,
    /// Optional ISO language tag from container metadata.
    pub language: Option<String>,
    /// Optional human-readable track title.
    pub title: Option<String>,
    /// Container codec name (e.g. `aac`, `eac3`, `subrip`, `ass`).
    pub codec: String,
}

/// Confirmed audio and embedded subtitle tracks for a single media file.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProbedTracks {
    /// Audio tracks found in the file.
    pub audio: Vec<ProbedTrack>,
    /// Embedded subtitle tracks found in the file.
    pub subtitles: Vec<ProbedTrack>,
}

/// Probes the exact file at `path` for audio and embedded subtitle tracks using `ffprobe`.
///
/// # Errors
///
/// Returns an error if `ffprobe` is unavailable, exits non-zero, or emits invalid JSON.
pub async fn probe_file_tracks(path: &std::path::Path) -> EngineResult<ProbedTracks> {
    let path_str = path.to_string_lossy();
    let mut cmd = tokio::process::Command::new("ffprobe");
    cmd.kill_on_drop(true);
    let output = cmd
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_streams",
            path_str.as_ref(),
        ])
        .output()
        .await?;

    if !output.status.success() {
        let stderr = sanitize_process_stderr(&String::from_utf8_lossy(&output.stderr), &path_str);
        return Err(EngineError::Probe(format!("ffprobe failed: {stderr}")));
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();
    if let Some(streams) = json.get("streams").and_then(|s| s.as_array()) {
        for stream in streams {
            let codec_type = stream
                .get("codec_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let codec = stream
                .get("codec_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let tags = stream.get("tags");
            let language = tags
                .and_then(|t| t.get("language"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            let title = tags
                .and_then(|t| t.get("title"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            match codec_type {
                "audio" => audio.push(ProbedTrack {
                    index: audio.len(),
                    language,
                    title,
                    codec,
                }),
                "subtitle" => subtitles.push(ProbedTrack {
                    index: subtitles.len(),
                    language,
                    title,
                    codec,
                }),
                _ => {}
            }
        }
    }

    Ok(ProbedTracks { audio, subtitles })
}

/// Helper to probe for embedded subtitles using ffprobe
async fn probe_embedded_subtitles(
    path: &str,
) -> EngineResult<Vec<(usize, Option<String>, Option<String>)>> {
    tracing::debug!(file = %std::path::Path::new(path).file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned()
    ), "[SUBTITLES] Executing ffprobe");
    let mut cmd = tokio::process::Command::new("ffprobe");
    cmd.kill_on_drop(true);
    let output = cmd
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_streams",
            "-select_streams",
            "s",
            path,
        ])
        .output()
        .await?;

    if !output.status.success() {
        let stderr = sanitize_process_stderr(&String::from_utf8_lossy(&output.stderr), path);
        tracing::error!("[SUBTITLES] ffprobe command failed: {stderr}");
        return Err(EngineError::Probe(format!("ffprobe failed: {stderr}")));
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let mut tracks = Vec::new();

    if let Some(streams) = json.get("streams").and_then(|s| s.as_array()) {
        for (idx, stream) in streams.iter().enumerate() {
            // Get language and title tags
            let tags = stream.get("tags");
            let lang = tags
                .and_then(|t| t.get("language"))
                .and_then(|v| v.as_str())
                .map(String::from);
            let title = tags
                .and_then(|t| t.get("title"))
                .and_then(|v| v.as_str())
                .map(String::from);

            // Check codec - only support text-based subs for now (ass, srt, webvtt)
            // PGS/DVD bitmap subs require OCR which ffmpeg can't do easily to text
            let codec = stream
                .get("codec_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");

            tracing::debug!("[SUBTITLES] Found stream idx={} codec={}", idx, codec);

            if ["ass", "ssa", "subrip", "webvtt", "mov_text", "text"].contains(&codec) {
                tracks.push((idx, lang, title));
            }
        }
    }

    Ok(tracks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{
        BackendFileInfo, FileStreamTrait, Growler, PeerSearch, PieceReadiness, StatsFile,
        StatsOptions, SwarmCap,
    };
    use crate::hls::{ProbeResult, VideoStream};
    use std::io::Cursor;
    use std::pin::Pin;
    use std::sync::atomic::AtomicUsize;
    use std::task::{Context, Poll};
    use std::time::Duration;
    use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};

    struct MemoryStream(Cursor<Vec<u8>>);

    impl AsyncRead for MemoryStream {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    impl AsyncSeek for MemoryStream {
        fn start_seek(mut self: Pin<&mut Self>, pos: std::io::SeekFrom) -> std::io::Result<()> {
            Pin::new(&mut self.0).start_seek(pos)
        }

        fn poll_complete(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<std::io::Result<u64>> {
            Pin::new(&mut self.0).poll_complete(cx)
        }
    }

    #[derive(Clone, Default)]
    struct FakeState {
        files: Vec<(String, Vec<u8>)>,
        file_paths: HashMap<usize, String>,
        manages_lifecycle: bool,
        fail_reader_remaining: usize,
        fail_reader_calls: usize,
        prepare_calls: Vec<usize>,
        recorded_bitrates: Vec<Option<u64>>,
        stats_override: Option<EngineStats>,
        reader_delay: Duration,
    }

    #[derive(Clone)]
    struct FakeHandle {
        state: Arc<std::sync::Mutex<FakeState>>,
    }

    impl FakeHandle {
        fn new(state: FakeState) -> Self {
            Self {
                state: Arc::new(std::sync::Mutex::new(state)),
            }
        }

        fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
            self.state.lock().expect("fake handle lock")
        }
    }

    fn base_stats(files: Vec<StatsFile>) -> EngineStats {
        EngineStats {
            name: "torrent".to_owned(),
            info_hash: "abcd".to_owned(),
            files,
            sources: Vec::new(),
            opts: StatsOptions {
                connections: None,
                dht: false,
                growler: Growler::default(),
                handshake_timeout: None,
                path: String::new(),
                peer_search: PeerSearch::default(),
                swarm_cap: SwarmCap::default(),
                timeout: None,
                tracker: false,
                r#virtual: true,
            },
            download_speed: 0.0,
            upload_speed: 0.0,
            downloaded: 0,
            uploaded: 0,
            unchoked: 0,
            peers: 0,
            queued: 0,
            unique: 0,
            connection_tries: 0,
            peer_search_running: false,
            stream_len: 0,
            stream_name: String::new(),
            stream_progress: 0.0,
            swarm_connections: 0,
            swarm_paused: false,
            swarm_size: 0,
            is_finished: false,
            has_metadata: true,
        }
    }

    impl TorrentHandle for FakeHandle {
        fn info_hash(&self) -> String {
            "abcd".to_owned()
        }

        fn stats(&self) -> impl std::future::Future<Output = EngineStats> + Send {
            let guard = self.state();
            let stats = if let Some(stats) = &guard.stats_override {
                stats.clone()
            } else {
                let files = guard
                    .files
                    .iter()
                    .map(|(name, data)| StatsFile {
                        name: name.clone(),
                        path: name.clone(),
                        length: u64::try_from(data.len()).expect("len fits in u64"),
                        offset: 0,
                        downloaded: 0,
                        progress: 0.0,
                    })
                    .collect();
                base_stats(files)
            };
            std::future::ready(stats)
        }

        fn add_trackers(
            &self,
            _trackers: Vec<String>,
        ) -> impl std::future::Future<Output = crate::error::Result<()>> + Send {
            std::future::ready(Ok(()))
        }

        fn manages_playback_lifecycle(&self) -> bool {
            self.state().manages_lifecycle
        }

        async fn get_file_reader(
            &self,
            file_idx: usize,
            _start_offset: u64,
            _priority: u8,
            bitrate: Option<u64>,
            _intent: PlaybackIntent,
        ) -> crate::error::Result<Box<dyn FileStreamTrait>> {
            let (delay, data) = {
                let mut guard = self.state();
                guard.recorded_bitrates.push(bitrate);
                guard.fail_reader_calls += 1;
                if guard.fail_reader_remaining > 0 {
                    guard.fail_reader_remaining -= 1;
                    return Err(anyhow::anyhow!("injected reader failure").into());
                }
                let data = guard
                    .files
                    .get(file_idx)
                    .map(|(_, bytes)| bytes.clone())
                    .ok_or_else(|| anyhow::anyhow!("missing file {file_idx}"))?;
                (guard.reader_delay, data)
            };
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            Ok(Box::new(MemoryStream(Cursor::new(data))))
        }

        fn get_files(&self) -> impl std::future::Future<Output = Vec<BackendFileInfo>> + Send {
            let files = self
                .state()
                .files
                .iter()
                .map(|(name, data)| BackendFileInfo {
                    name: name.clone(),
                    length: u64::try_from(data.len()).expect("len fits in u64"),
                })
                .collect();
            std::future::ready(files)
        }

        fn get_file_path(
            &self,
            file_idx: usize,
        ) -> impl std::future::Future<Output = Option<String>> + Send {
            let path = self.state().file_paths.get(&file_idx).cloned();
            std::future::ready(path)
        }

        fn prepare_file_for_streaming(
            &self,
            file_idx: usize,
        ) -> impl std::future::Future<Output = crate::error::Result<()>> + Send {
            self.state().prepare_calls.push(file_idx);
            std::future::ready(Ok(()))
        }

        fn clear_file_streaming(
            &self,
            _file_idx: usize,
        ) -> impl std::future::Future<Output = crate::error::Result<()>> + Send {
            std::future::ready(Ok(()))
        }

        fn wait_for_piece_ready(
            &self,
            _file_idx: usize,
            _offset: u64,
            _timeout: Duration,
            _intent: PlaybackIntent,
        ) -> impl std::future::Future<Output = crate::error::Result<PieceReadiness>> + Send
        {
            std::future::ready(Err(anyhow::anyhow!("not used in engine unit tests").into()))
        }
    }

    fn ready_probe(duration: f64, streams: Vec<VideoStream>) -> ProbeResult {
        ProbeResult {
            duration,
            container: "matroska".to_owned(),
            streams,
        }
    }

    fn video_stream(bitrate: Option<u64>) -> VideoStream {
        VideoStream {
            index: 0,
            codec_type: "video".to_owned(),
            codec_name: "h264".to_owned(),
            width: Some(1920),
            height: Some(1080),
            channels: None,
            bitrate,
            fps: Some(24.0),
            lang: None,
            is_default: true,
            profile: None,
            pix_fmt: None,
        }
    }

    fn audio_stream(bitrate: Option<u64>) -> VideoStream {
        VideoStream {
            index: 1,
            codec_type: "audio".to_owned(),
            codec_name: "aac".to_owned(),
            width: None,
            height: None,
            channels: Some(2),
            bitrate,
            fps: None,
            lang: Some("eng".to_owned()),
            is_default: true,
            profile: None,
            pix_fmt: None,
        }
    }

    fn hand_worked_opensub_hash(data: &[u8]) -> String {
        let len = u64::try_from(data.len()).expect("len fits in u64");
        let chunk = data.len().min(65_536);
        let mut hash = len;
        for slice in [&data[..chunk], &data[data.len() - chunk..]] {
            for word in slice.chunks(8) {
                let mut buf = [0u8; 8];
                buf[..word.len()].copy_from_slice(word);
                hash = hash.wrapping_add(u64::from_le_bytes(buf));
            }
        }
        format!("{hash:016x}")
    }

    #[tokio::test]
    async fn guess_file_index_handles_series_matching_and_fallbacks() {
        let handle = FakeHandle::new(FakeState {
            files: vec![
                ("readme.nfo".to_owned(), vec![0; 5_000]),
                ("show.S01E02.sample.MKV".to_owned(), vec![0; 100]),
                ("show.s01e02.main.mp4".to_owned(), vec![0; 500]),
                ("show.2x03.avi".to_owned(), vec![0; 300]),
                ("movie.largest.WEBM".to_owned(), vec![0; 900]),
            ],
            ..FakeState::default()
        });
        let engine = Engine::new_with_handle(handle, "abcd");

        // Largest match for S01E02 picks main over sample (case-insensitive ext + regex).
        assert_eq!(
            engine
                .guess_file_index(Some(&SeriesInfo {
                    season: Some(1),
                    episode: Some(2),
                }))
                .await,
            Some(2)
        );
        // Falls back to NxNN regex when SxE doesn't match.
        assert_eq!(
            engine
                .guess_file_index(Some(&SeriesInfo {
                    season: Some(2),
                    episode: Some(3),
                }))
                .await,
            Some(3)
        );
        // Partial match: only episode specified.
        assert_eq!(
            engine
                .guess_file_index(Some(&SeriesInfo {
                    season: None,
                    episode: Some(3),
                }))
                .await,
            Some(3)
        );
        // Partial match: only season specified picks largest in that season.
        assert_eq!(
            engine
                .guess_file_index(Some(&SeriesInfo {
                    season: Some(1),
                    episode: None,
                }))
                .await,
            Some(2)
        );
        // Unmatched series falls back to largest media file (ignoring larger .nfo).
        assert_eq!(
            engine
                .guess_file_index(Some(&SeriesInfo {
                    season: Some(9),
                    episode: Some(9),
                }))
                .await,
            Some(4)
        );
        assert_eq!(engine.guess_file_index(None).await, Some(4));

        // No media files at all -> None.
        let empty = Engine::new_with_handle(
            FakeHandle::new(FakeState {
                files: vec![("cover.jpg".to_owned(), vec![0; 100])],
                ..FakeState::default()
            }),
            "empty",
        );
        assert_eq!(empty.guess_file_index(None).await, None);
    }

    #[tokio::test]
    async fn get_statistics_uses_guessed_file_and_clamps_progress() {
        let stats = base_stats(vec![
            StatsFile {
                name: "readme.txt".to_owned(),
                path: "readme.txt".to_owned(),
                length: 100,
                offset: 0,
                downloaded: 100,
                progress: 1.0,
            },
            StatsFile {
                name: "feature.mkv".to_owned(),
                path: "feature.mkv".to_owned(),
                length: 1_000,
                offset: 100,
                downloaded: 1_500, // exceeds length -> must clamp to 1.0
                progress: 0.2,     // stale C++ progress ignored in favor of downloaded/length
            },
        ]);
        let handle = FakeHandle::new(FakeState {
            files: vec![
                ("readme.txt".to_owned(), vec![0; 100]),
                ("feature.mkv".to_owned(), vec![0; 1_000]),
            ],
            stats_override: Some(stats),
            ..FakeState::default()
        });
        let engine = Engine::new_with_handle(handle, "abcd");

        let got = engine.get_statistics().await;
        assert_eq!(got.stream_name, "feature.mkv");
        assert_eq!(got.stream_len, 1_000);
        assert!((got.stream_progress - 1.0).abs() < f64::EPSILON);

        // Zero-length media file must not divide by zero or produce NaN.
        let zero_stats = base_stats(vec![StatsFile {
            name: "empty.mp4".to_owned(),
            path: "empty.mp4".to_owned(),
            length: 0,
            offset: 0,
            downloaded: 0,
            progress: 0.0,
        }]);
        let zero_engine = Engine::new_with_handle(
            FakeHandle::new(FakeState {
                files: vec![("empty.mp4".to_owned(), Vec::new())],
                stats_override: Some(zero_stats),
                ..FakeState::default()
            }),
            "zero",
        );
        let zero_got = zero_engine.get_statistics().await;
        assert_eq!(zero_got.stream_name, "empty.mp4");
        assert_eq!(zero_got.stream_progress, 0.0);
        assert!(!zero_got.stream_progress.is_nan());

        // Partial progress verifies exact division (downloaded / length).
        let partial_stats = base_stats(vec![StatsFile {
            name: "partial.mkv".to_owned(),
            path: "partial.mkv".to_owned(),
            length: 1_000,
            offset: 0,
            downloaded: 250,
            progress: 0.9,
        }]);
        let partial_engine = Engine::new_with_handle(
            FakeHandle::new(FakeState {
                files: vec![("partial.mkv".to_owned(), vec![0; 1_000])],
                stats_override: Some(partial_stats),
                ..FakeState::default()
            }),
            "partial",
        );
        let partial_got = partial_engine.get_statistics().await;
        assert!(
            (partial_got.stream_progress - 0.25).abs() < f64::EPSILON,
            "expected 0.25, got {}",
            partial_got.stream_progress
        );

        // Empty stats.files must not index out of bounds.
        let empty_stats = base_stats(Vec::new());
        let empty_engine = Engine::new_with_handle(
            FakeHandle::new(FakeState {
                files: Vec::new(),
                stats_override: Some(empty_stats),
                ..FakeState::default()
            }),
            "empty_stats",
        );
        let empty_got = empty_engine.get_statistics().await;
        assert_eq!(empty_got.stream_name, "");
        assert_eq!(empty_got.stream_progress, 0.0);
    }

    #[tokio::test]
    async fn get_file_with_intent_bitrate_prepare_and_active_stream_accounting() {
        let handle = FakeHandle::new(FakeState {
            files: vec![("video.mkv".to_owned(), vec![7; 64])],
            manages_lifecycle: false,
            fail_reader_remaining: 0,
            ..FakeState::default()
        });
        let engine = Arc::new(Engine::new_with_handle(handle.clone(), "abcd"));
        engine.probe_cache.lock().await.insert(
            0,
            ready_probe(
                100.0,
                vec![
                    audio_stream(Some(999_000)),
                    video_stream(None),
                    video_stream(Some(8_000_000)),
                ],
            ),
        );

        // Out-of-range index returns None without bumping active_streams.
        assert!(engine.get_file(5, 0, 1).await.is_none());
        assert_eq!(engine.active_streams.load(Ordering::Relaxed), 0);

        // DirectInitial at offset 0 with non-255 priority prepares file and passes the container byte rate.
        let fh = engine
            .get_file_with_intent(0, 0, 7, PlaybackIntent::DirectInitial)
            .await
            .expect("open direct initial");
        assert_eq!(engine.active_streams.load(Ordering::Relaxed), 1);
        assert_eq!(handle.state().prepare_calls, vec![0]);
        assert_eq!(handle.state().recorded_bitrates, vec![Some(1)]);
        drop(fh);
        assert_eq!(engine.active_streams.load(Ordering::Relaxed), 0);

        // Probe (priority 255), non-zero offset, and non-initial intent must NOT call prepare.
        let _ = engine.get_file(0, 0, 255).await.expect("probe");
        let _ = engine
            .get_file_with_intent(0, 10, 7, PlaybackIntent::DirectInitial)
            .await
            .expect("non-zero offset");
        let _ = engine
            .get_file_with_intent(0, 0, 7, PlaybackIntent::DirectSeek)
            .await
            .expect("direct seek");
        assert_eq!(handle.state().prepare_calls, vec![0]);

        // Reader failure must not leak active_streams.
        handle.state().fail_reader_remaining = 1;
        assert!(
            engine
                .get_file_with_intent(0, 0, 7, PlaybackIntent::HlsInitial)
                .await
                .is_none()
        );
        assert_eq!(engine.active_streams.load(Ordering::Relaxed), 0);
        // HlsInitial at offset 0 DID trigger prepare before reader failed.
        assert_eq!(handle.state().prepare_calls, vec![0, 0]);

        // When handle manages playback lifecycle, prepare is skipped even for DirectInitial.
        handle.state().manages_lifecycle = true;
        handle.state().prepare_calls.clear();
        let _ = engine
            .get_file_with_intent(0, 0, 7, PlaybackIntent::DirectInitial)
            .await
            .expect("managed lifecycle");
        assert_eq!(handle.state().prepare_calls, Vec::<usize>::new());
    }

    #[tokio::test]
    async fn opensub_hash_computes_boundaries_and_deduplicates_only_when_managed() {
        // 0-byte file -> "0000000000000000".
        let empty = Arc::new(Engine::new_with_handle(
            FakeHandle::new(FakeState {
                files: vec![("empty.mkv".to_owned(), Vec::new())],
                ..FakeState::default()
            }),
            "empty",
        ));
        assert_eq!(
            empty.get_opensub_hash(0).await.expect("empty hash"),
            "0000000000000000"
        );

        // Out-of-range file index returns FileIndexOutOfRange.
        assert!(matches!(
            empty.get_opensub_hash(1).await,
            Err(EngineError::FileIndexOutOfRange { index: 1, max: 1 })
        ));

        // Short file with trailing non-multiple-of-8 length (13 bytes): head and tail both read whole file.
        let short_data: Vec<u8> = (1u8..=13).collect();
        let short_expected = hand_worked_opensub_hash(&short_data);
        let short_engine = Arc::new(Engine::new_with_handle(
            FakeHandle::new(FakeState {
                files: vec![("short.mkv".to_owned(), short_data)],
                ..FakeState::default()
            }),
            "short",
        ));
        assert_eq!(
            short_engine.get_opensub_hash(0).await.expect("short hash"),
            short_expected
        );

        // Large file (> 128 KiB) with distinct head, middle (ignored), and tail bytes.
        let mut large_data = vec![0xAAu8; 200_000];
        for (i, b) in large_data[..16].iter_mut().enumerate() {
            *b = u8::try_from(i).expect("index < 16");
        }
        for (i, b) in large_data[200_000 - 16..].iter_mut().enumerate() {
            *b = 0xF0 - u8::try_from(i).expect("index < 16");
        }
        let expected_large = hand_worked_opensub_hash(&large_data);

        // Unmanaged handle must NOT cache.
        let unmanaged_handle = FakeHandle::new(FakeState {
            files: vec![("big.mkv".to_owned(), large_data.clone())],
            manages_lifecycle: false,
            ..FakeState::default()
        });
        let unmanaged = Arc::new(Engine::new_with_handle(unmanaged_handle.clone(), "u"));
        assert_eq!(
            unmanaged.get_opensub_hash(0).await.expect("first"),
            expected_large
        );
        assert_eq!(
            unmanaged.get_opensub_hash(0).await.expect("second"),
            expected_large
        );
        assert_eq!(unmanaged_handle.state().fail_reader_calls, 2);

        // Managed handle deduplicates concurrent inflight calls, caches success, and clears inflight on error.
        let managed_handle = FakeHandle::new(FakeState {
            files: vec![("big.mkv".to_owned(), large_data)],
            manages_lifecycle: true,
            fail_reader_remaining: 1,
            reader_delay: Duration::from_millis(25),
            ..FakeState::default()
        });
        let managed = Arc::new(Engine::new_with_handle(managed_handle.clone(), "m"));

        // First call fails and must clear inflight so retry succeeds.
        assert!(matches!(
            managed.get_opensub_hash(0).await,
            Err(EngineError::FileNotFound(_))
        ));
        assert!(managed.opensub_hash_inflight.lock().await.is_empty());

        // Two concurrent calls share exactly one reader open.
        let (a, b) = tokio::join!(managed.get_opensub_hash(0), managed.get_opensub_hash(0));
        assert_eq!(a.expect("concurrent a"), expected_large);
        assert_eq!(b.expect("concurrent b"), expected_large);
        assert_eq!(managed_handle.state().fail_reader_calls, 2);

        // Subsequent call hits cache.
        assert_eq!(
            managed.get_opensub_hash(0).await.expect("cached"),
            expected_large
        );
        assert_eq!(managed_handle.state().fail_reader_calls, 2);
    }

    #[tokio::test]
    async fn get_probe_result_skips_incomplete_caches_ready_and_deduplicates() {
        let engine = Engine::new_with_handle(FakeHandle::new(FakeState::default()), "p");
        let calls = Arc::new(AtomicUsize::new(0));

        // Seed an incomplete cached result (zero duration / no streams); must be ignored.
        engine
            .probe_cache
            .lock()
            .await
            .insert(0, ready_probe(0.0, Vec::new()));

        // Run returns incomplete result -> returned to caller, NOT stored over cache.
        let incomplete = engine
            .get_probe_result_with(0, || {
                calls.fetch_add(1, Ordering::SeqCst);
                async { Ok(ready_probe(0.0, Vec::new())) }
            })
            .await
            .expect("incomplete probe");
        assert!(!incomplete.is_hls_ready());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Error clears inflight so the next call retries.
        let err = engine
            .get_probe_result_with(0, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Err(EngineError::Probe("boom".to_owned()))
            })
            .await;
        assert!(matches!(err, Err(EngineError::Probe(_))));
        assert!(engine.probe_inflight.lock().await.is_empty());

        // Concurrent calls deduplicate into a single ready probe and cache it.
        let c1 = Arc::clone(&calls);
        let c2 = Arc::clone(&calls);
        let ready = ready_probe(120.0, vec![video_stream(Some(2_000_000))]);
        let r1 = ready.clone();
        let r2 = ready.clone();
        let (a, b) = tokio::join!(
            engine.get_probe_result_with(0, || async move {
                c1.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(25)).await;
                Ok(r1)
            }),
            engine.get_probe_result_with(0, || async move {
                c2.fetch_add(1, Ordering::SeqCst);
                Ok(r2)
            }),
        );
        assert!(a.expect("probe a").is_hls_ready());
        assert!(b.expect("probe b").is_hls_ready());
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // Ready entry is now cached.
        let cached = engine
            .get_probe_result_with(0, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(ready_probe(999.0, vec![video_stream(None)]))
            })
            .await
            .expect("cached probe");
        assert!((cached.duration - 120.0).abs() < f64::EPSILON);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn subtitle_discovery_and_extraction_validate_boundaries() {
        let handle = FakeHandle::new(FakeState {
            files: vec![
                ("movie.mkv".to_owned(), vec![0; 1_000]),
                ("movie.SRT".to_owned(), vec![0; 50]),
                ("notes.nfo".to_owned(), vec![0; 20]),
                ("alt.ass".to_owned(), vec![0; 80]),
            ],
            ..FakeState::default()
        });
        let engine = Engine::new_with_handle(handle, "sub");

        // Returns external subtitles (case-insensitive) even when no local video path exists.
        let tracks = engine.find_subtitle_tracks().await;
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].id, 1);
        assert_eq!(tracks[0].name, "movie.SRT");
        assert_eq!(tracks[0].size, 50);
        assert_eq!(tracks[1].id, 3);
        assert_eq!(tracks[1].name, "alt.ass");

        // Embedded track ID boundary: 999 rejected before looking up local path.
        assert!(matches!(
            engine.extract_embedded_subtitle(0, 999).await,
            Err(EngineError::InvalidTrack(_))
        ));
        // Valid track ID with missing local path returns FileNotFound.
        assert!(matches!(
            engine.extract_embedded_subtitle(0, 1000).await,
            Err(EngineError::FileNotFound(_))
        ));
    }

    #[test]
    fn sanitize_process_stderr_replaces_path_and_truncates_utf8_chars() {
        let input = "/secret/user/dir/video.mkv";
        let stderr = format!("err {input}: twice {input} {}", "é".repeat(400));
        let cleaned = sanitize_process_stderr(&stderr, input);
        assert!(!cleaned.contains("/secret/user/dir"));
        assert!(cleaned.starts_with("err video.mkv: twice video.mkv "));
        assert_eq!(cleaned.chars().count(), 300);
    }
}
