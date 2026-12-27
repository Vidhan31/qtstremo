use crate::routes::{compat, parse_range};
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{Path, RawQuery, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};

use axum::http::HeaderMap;
use enginefs::backend::{HotFilePriorityPlan, TorrentHandle, priorities::PlaybackIntent};
use futures_util::Stream;
use std::path::Path as FsPath;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

/// Guard that calls `on_stream_end` when dropped.
struct StreamLifecycleGuard {
    engine: Arc<enginefs::EngineFS>,
    info_hash: String,
    file_idx: usize,
    stream_id: u64,
    notified: bool,
}

impl StreamLifecycleGuard {
    fn new(
        engine: Arc<enginefs::EngineFS>,
        info_hash: String,
        file_idx: usize,
        stream_id: u64,
    ) -> Self {
        crate::diagnostics::logging::direct_stream_started();
        Self {
            engine,
            info_hash,
            file_idx,
            stream_id,
            notified: false,
        }
    }

    fn notify_end(&mut self) {
        if self.notified {
            return;
        }
        self.notified = true;
        crate::diagnostics::logging::direct_stream_ended();

        let engine = Arc::clone(&self.engine);
        let info_hash = self.info_hash.clone();
        let file_idx = self.file_idx;
        let stream_id = self.stream_id;

        tokio::spawn(async move {
            engine.on_stream_end(&info_hash, file_idx).await;
            tracing::debug!(
                stream_id,
                info_hash = %info_hash,
                file_idx,
                "Stream lifecycle guard notified stream end"
            );
        });
    }
}

impl Drop for StreamLifecycleGuard {
    fn drop(&mut self) {
        self.notify_end();
    }
}

/// Guard that keeps the stream lifecycle alive for the response body.
struct StreamGuard<S> {
    inner: S,
    _lifecycle: StreamLifecycleGuard,
}

impl<S: Stream + Unpin> Stream for StreamGuard<S> {
    type Item = S::Item;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.inner).poll_next(cx)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

/// Counts a request as active while its magnet metadata and automatic file
/// selection are being resolved. A normal `FileHandle` takes over this count
/// once streaming begins.
struct MetadataResolutionGuard {
    active_readers: Arc<AtomicUsize>,
}

impl MetadataResolutionGuard {
    async fn acquire<H: TorrentHandle>(engine: &Arc<enginefs::engine::Engine<H>>) -> Self {
        let active_readers = Arc::clone(&engine.active_streams);
        active_readers.fetch_add(1, Ordering::SeqCst);
        let guard = Self { active_readers };

        engine.touch();
        if !engine.handle.manages_playback_lifecycle() && engine.idle_paused.load(Ordering::SeqCst)
        {
            if let Err(error) = engine.handle.resume_torrent().await {
                tracing::warn!(
                    info_hash = %engine.info_hash,
                    %error,
                    "Failed to resume torrent while resolving stream metadata"
                );
            } else {
                engine.idle_paused.store(false, Ordering::SeqCst);
                tracing::info!(
                    info_hash = %engine.info_hash,
                    "torrent_resumed_for_metadata_resolution"
                );
            }
        }

        guard
    }
}

impl Drop for MetadataResolutionGuard {
    fn drop(&mut self) {
        let previous = self.active_readers.fetch_sub(1, Ordering::SeqCst);
        debug_assert!(previous > 0, "metadata activity counter underflowed");
    }
}

fn parse_trackers(query_str: Option<&str>) -> Vec<String> {
    compat::normalize_tracker_sources(compat::query_values(query_str, "tr"))
}

#[derive(Default)]
struct PlaybackQuery {
    download: bool,
    hls: bool,
    filters: Vec<String>,
}

impl PlaybackQuery {
    fn parse(query: Option<&str>) -> Self {
        let mut parsed = Self::default();
        let Some(query) = query else {
            return parsed;
        };

        for field in query.split('&') {
            let (key, raw_value) = field.split_once('=').unwrap_or((field, ""));
            match key {
                "download" => parsed.download = query_value_is_true(raw_value),
                "hls" => parsed.hls = query_value_is_true(raw_value),
                "enginefs-intent" if raw_value.eq_ignore_ascii_case("hls") => {
                    parsed.hls = true;
                }
                "f" => {
                    if let Some((_, value)) = url::form_urlencoded::parse(field.as_bytes()).next()
                        && !value.is_empty()
                    {
                        // An empty `f=`/`f` filter would match every file
                        // (contains("") is always true) and play the first
                        // file instead of the intended largest match.
                        parsed.filters.push(value.into_owned());
                    }
                }
                // Tracker values can be numerous and heavily escaped. They are
                // decoded lazily only if this request must create an engine.
                _ => {}
            }
        }
        parsed
    }
}

fn query_value_is_true(value: &str) -> bool {
    value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes")
}

#[derive(Clone, Copy)]
struct StreamRequestFlags {
    is_hls: bool,
    is_download: bool,
    is_partial: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DiskCheckScope {
    Partial,
    Full,
}

fn playback_intent_for_request(
    flags: StreamRequestFlags,
    priority: u8,
    start: u64,
    requested_len: u64,
    file_size: u64,
) -> PlaybackIntent {
    if priority == 255 {
        return PlaybackIntent::InternalProbe;
    }
    if priority == 0 {
        return PlaybackIntent::Background;
    }
    if flags.is_download && (!flags.is_partial || requested_len >= file_size.saturating_sub(start))
    {
        return PlaybackIntent::DownloadFull;
    }
    if flags.is_download && flags.is_partial {
        return PlaybackIntent::DownloadRange;
    }
    if enginefs::backend::priorities::is_container_metadata_request(start, requested_len, file_size)
    {
        return PlaybackIntent::ContainerMetadata;
    }

    match (flags.is_hls, start == 0) {
        (true, true) => PlaybackIntent::HlsInitial,
        (true, false) => PlaybackIntent::HlsSeek,
        (false, true) => PlaybackIntent::DirectInitial,
        (false, false) => PlaybackIntent::DirectSeek,
    }
}

fn content_type_for_name(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str());
    match ext {
        Some(ext) if ext.eq_ignore_ascii_case("mp4") => "video/mp4",
        Some(ext) if ext.eq_ignore_ascii_case("mkv") => "video/x-matroska",
        Some(ext) if ext.eq_ignore_ascii_case("ts") => "video/mp2t",
        Some(ext) if ext.eq_ignore_ascii_case("avi") => "video/x-msvideo",
        Some(ext) if ext.eq_ignore_ascii_case("mov") => "video/quicktime",
        Some(ext) if ext.eq_ignore_ascii_case("wmv") => "video/x-ms-wmv",
        Some(ext) if ext.eq_ignore_ascii_case("webm") => "video/webm",
        Some(ext) if ext.eq_ignore_ascii_case("mp3") => "audio/mpeg",
        Some(ext) if ext.eq_ignore_ascii_case("m4a") => "audio/mp4",
        Some(ext) if ext.eq_ignore_ascii_case("aac") => "audio/aac",
        Some(ext) if ext.eq_ignore_ascii_case("flac") => "audio/flac",
        Some(ext) if ext.eq_ignore_ascii_case("wav") => "audio/wav",
        Some(ext) if ext.eq_ignore_ascii_case("ogg") => "audio/ogg",
        Some(ext) if ext.eq_ignore_ascii_case("opus") => "audio/opus",
        Some(ext) if ext.eq_ignore_ascii_case("ac3") => "audio/ac3",
        Some(ext) if ext.eq_ignore_ascii_case("eac3") || ext.eq_ignore_ascii_case("ec3") => {
            "audio/eac3"
        }
        _ => "application/octet-stream",
    }
}

// Refreshing the full disk list is a relatively expensive syscall sweep over
// every mounted volume. A player fires a burst of probe requests at stream
// start, each of which would otherwise re-run it on a tokio worker thread.
// Free space does not change meaningfully between those, so cache the result
// per root with a short TTL.
type DiskSpaceCache =
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, (Instant, Option<u64>)>>;
static DISK_SPACE_CACHE: std::sync::LazyLock<DiskSpaceCache> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
const DISK_SPACE_CACHE_TTL: Duration = Duration::from_secs(3);

fn available_space_for_path(path: &FsPath) -> Option<u64> {
    if let Ok(map) = DISK_SPACE_CACHE.lock()
        && let Some((at, value)) = map.get(path)
        && at.elapsed() < DISK_SPACE_CACHE_TTL
    {
        return *value;
    }

    let value = available_space_for_path_uncached(path);
    if let Ok(mut map) = DISK_SPACE_CACHE.lock() {
        map.insert(path.to_path_buf(), (Instant::now(), value));
    }
    value
}

fn available_space_for_path_uncached(path: &FsPath) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    available_space_on_mounts(
        path,
        disks
            .iter()
            .map(|disk| (disk.mount_point(), disk.available_space())),
    )
}

fn available_space_on_mounts<'a>(
    path: &FsPath,
    mounts: impl IntoIterator<Item = (&'a FsPath, u64)>,
) -> Option<u64> {
    let path = std::fs::canonicalize(path).ok()?;
    let mut best_match_len = 0usize;
    let mut best_available = None;

    for (mount, available) in mounts {
        // Windows canonical paths use a verbatim prefix. Normalize the
        // mount too so drive roots and volume mount points use that syntax.
        #[cfg(windows)]
        let canonical_mount = std::fs::canonicalize(mount).ok();
        #[cfg(windows)]
        let mount = canonical_mount.as_deref().unwrap_or(mount);
        if path.starts_with(mount) {
            let len = mount.as_os_str().len();
            if len >= best_match_len {
                best_match_len = len;
                best_available = Some(available);
            }
        }
    }

    best_available
}

const DOWNLOAD_SAFETY_MARGIN: u64 = 512 * 1024 * 1024;

fn required_download_space(
    file_size: u64,
    existing_len: u64,
    requested_len: u64,
    scope: DiskCheckScope,
) -> u64 {
    let remaining = file_size.saturating_sub(existing_len);
    match scope {
        DiskCheckScope::Partial => requested_len.min(DOWNLOAD_SAFETY_MARGIN),
        DiskCheckScope::Full => remaining.saturating_add(DOWNLOAD_SAFETY_MARGIN),
    }
}

fn ensure_download_disk_ready(
    root: &FsPath,
    file_name: &str,
    file_size: u64,
    requested_len: u64,
    scope: DiskCheckScope,
) -> Result<(), String> {
    ensure_download_disk_ready_with(root, file_name, file_size, requested_len, scope, || {
        available_space_for_path(root)
    })
}

static WRITE_PROBE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn ensure_download_disk_ready_with(
    root: &FsPath,
    file_name: &str,
    file_size: u64,
    requested_len: u64,
    scope: DiskCheckScope,
    available_space: impl FnOnce() -> Option<u64>,
) -> Result<(), String> {
    std::fs::create_dir_all(root)
        .map_err(|e| format!("download cache path is not writable ({})", e.kind()))?;

    let probe_seq = WRITE_PROBE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let probe_path = root.join(format!(".write-test-{}-{probe_seq}", std::process::id()));
    let write_result = std::fs::write(&probe_path, b"ok");
    let _ = std::fs::remove_file(&probe_path);
    write_result.map_err(|e| format!("download cache path is not writable ({})", e.kind()))?;

    let existing_len = root
        .join(file_name)
        .metadata()
        .map_or(0, |metadata| metadata.len().min(file_size));
    let required = required_download_space(file_size, existing_len, requested_len, scope);

    let available = available_space().ok_or("could not determine available cache space")?;

    if available < required {
        return Err(format!(
            "insufficient download cache space (available={available}, required={required})"
        ));
    }

    Ok(())
}

async fn disk_stream_refusal(
    download_dir: std::path::PathBuf,
    file_name: String,
    size: u64,
    requested_len: u64,
    scope: DiskCheckScope,
) -> Option<Response> {
    let check = tokio::task::spawn_blocking(move || {
        ensure_download_disk_ready(&download_dir, &file_name, size, requested_len, scope)
    })
    .await
    .unwrap_or_else(|err| Err(err.to_string()));
    check.err().map(|error| {
        tracing::warn!(%error, "disk-backed stream cannot allocate cache space");
        (
            StatusCode::INSUFFICIENT_STORAGE,
            "Torrent cache has insufficient space or is not writable",
        )
            .into_response()
    })
}

pub(super) async fn hls_disk_refusal<H: TorrentHandle>(
    state: &AppState,
    engine: &enginefs::engine::Engine<H>,
    file_idx: usize,
) -> Option<Response> {
    if !state.download_engine_disk_backed || engine.handle.is_file_complete(file_idx).await {
        return None;
    }
    let files = engine.handle.get_files().await;
    let file = files.into_iter().nth(file_idx)?;
    disk_stream_refusal(
        state.download_engine.download_dir.clone(),
        file.name,
        file.length,
        file.length,
        DiskCheckScope::Partial,
    )
    .await
}

fn disk_space_check_scope(flags: StreamRequestFlags) -> DiskCheckScope {
    if !flags.is_download || flags.is_partial {
        DiskCheckScope::Partial
    } else {
        DiskCheckScope::Full
    }
}

struct PreparedStreamTarget {
    engine: Arc<enginefs::engine::Engine<enginefs::backend::libtorrent::LibtorrentTorrentHandle>>,
    _metadata_resolution: MetadataResolutionGuard,
    idx: usize,
    size: u64,
    name: String,
    start: u64,
    end: u64,
    is_partial: bool,
    requested_content_length: u64,
}

async fn prepare_stream_target(
    engine_fs: &Arc<enginefs::EngineFS>,
    info_hash: &str,
    requested_idx: &str,
    query_str: Option<&str>,
    filters: &[String],
    range_header: Option<&str>,
) -> Result<PreparedStreamTarget, Box<Response>> {
    if !compat::is_info_hash(info_hash) {
        return Err(Box::new(
            (StatusCode::BAD_REQUEST, "Invalid info hash").into_response(),
        ));
    }
    let engine = if let Some(e) = engine_fs.get_engine(info_hash).await {
        e
    } else {
        let trackers = parse_trackers(query_str);
        let magnet = format!("magnet:?xt=urn:btih:{info_hash}");
        let source = enginefs::backend::TorrentSource::Url(magnet);
        engine_fs
            .add_torrent(source, Some(trackers))
            .await
            .map_err(|e| {
                tracing::error!("Failed to create engine: {e}");
                Box::new(
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Failed to create engine: {e}"),
                    )
                        .into_response(),
                )
            })?
    };

    let metadata_resolution = MetadataResolutionGuard::acquire(&engine).await;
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
    let idx = compat::resolve_file_idx(requested_idx, &candidates, filters).map_err(|err| {
        tracing::warn!(
            info_hash = %info_hash,
            requested_idx = %requested_idx,
            error = %err,
            "could not resolve file index"
        );
        Box::new((StatusCode::NOT_FOUND, err).into_response())
    })?;
    let Some(file_info) = files.get(idx) else {
        return Err(Box::new(
            (StatusCode::NOT_FOUND, "File not found").into_response(),
        ));
    };
    let size = file_info.length;
    let name = file_info.name.clone();

    let (start, end, is_partial) = if let Some(range) = range_header {
        let Some((start, end)) = parse_range(range, size) else {
            return Err(Box::new(
                (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                    "Range Not Satisfiable",
                )
                    .into_response(),
            ));
        };
        (start, end, true)
    } else {
        (0, size.saturating_sub(1), false)
    };
    let requested_content_length = if size == 0 {
        0
    } else {
        end.saturating_sub(start) + 1
    };

    Ok(PreparedStreamTarget {
        engine,
        _metadata_resolution: metadata_resolution,
        idx,
        size,
        name,
        start,
        end,
        is_partial,
        requested_content_length,
    })
}

fn build_stream_headers(
    name: &str,
    content_length: u64,
    start: u64,
    end: u64,
    size: u64,
    flags: StreamRequestFlags,
) -> header::HeaderMap {
    let mut res_headers = header::HeaderMap::new();
    let content_type = header::HeaderValue::try_from(content_type_for_name(name))
        .unwrap_or(header::HeaderValue::from_static("application/octet-stream"));
    res_headers.insert(header::CONTENT_TYPE, content_type);
    res_headers.insert(header::CONTENT_LENGTH, content_length.into());
    res_headers.insert(
        header::ACCEPT_RANGES,
        header::HeaderValue::from_static("bytes"),
    );
    if flags.is_partial
        && let Ok(range_val) = header::HeaderValue::try_from(format!("bytes {start}-{end}/{size}"))
    {
        res_headers.insert(header::CONTENT_RANGE, range_val);
    }
    if flags.is_download {
        res_headers.insert(
            header::CONTENT_DISPOSITION,
            compat::content_disposition_attachment(name),
        );
    }
    compat::add_dlna_headers(&mut res_headers);
    res_headers
}

pub(crate) async fn head_stream_video(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((info_hash, requested_idx)): Path<(String, String)>,
    RawQuery(query_str): RawQuery,
) -> Response {
    let request_start = Instant::now();
    let mut info_hash = info_hash;
    info_hash.make_ascii_lowercase();
    let query = PlaybackQuery::parse(query_str.as_deref());
    let engine_fs = if state.download_engine_disk_backed {
        Arc::clone(&state.download_engine)
    } else {
        Arc::clone(&state.engine)
    };
    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());

    let target = match prepare_stream_target(
        &engine_fs,
        &info_hash,
        &requested_idx,
        query_str.as_deref(),
        &query.filters,
        range_header,
    )
    .await
    {
        Ok(target) => target,
        Err(resp) => return *resp,
    };

    let flags = StreamRequestFlags {
        is_hls: query.hls,
        is_download: query.download,
        is_partial: target.is_partial,
    };
    let res_headers = build_stream_headers(
        &target.name,
        target.requested_content_length,
        target.start,
        target.end,
        target.size,
        flags,
    );

    tracing::debug!(
        "head_stream_video: Responded in {:?} for {} idx={} range {}-{}",
        request_start.elapsed(),
        info_hash,
        target.idx,
        target.start,
        target.end
    );

    if target.is_partial {
        (StatusCode::PARTIAL_CONTENT, res_headers, Body::empty()).into_response()
    } else {
        (StatusCode::OK, res_headers, Body::empty()).into_response()
    }
}

pub(crate) async fn stream_video(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((info_hash, requested_idx)): Path<(String, String)>,
    RawQuery(query_str): RawQuery,
) -> Response {
    let request_start = Instant::now();
    let mut info_hash = info_hash;
    info_hash.make_ascii_lowercase();
    let stream_id = NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed);
    let query = PlaybackQuery::parse(query_str.as_deref());
    let prefer_disk_stream = state.download_engine_disk_backed;
    let engine_fs = if prefer_disk_stream {
        Arc::clone(&state.download_engine)
    } else {
        Arc::clone(&state.engine)
    };
    let download_storage_mode = if prefer_disk_stream {
        "diskBacked"
    } else {
        "memoryOnly"
    };

    tracing::debug!(
        stream_id,
        info_hash = %info_hash,
        file_idx = %requested_idx,
        "stream_video request"
    );

    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let target = match prepare_stream_target(
        &engine_fs,
        &info_hash,
        &requested_idx,
        query_str.as_deref(),
        &query.filters,
        range_header,
    )
    .await
    {
        Ok(target) => target,
        Err(resp) => return *resp,
    };

    // Complete files can be replayed from disk without allocating more space.
    if prefer_disk_stream && !target.engine.handle.is_file_complete(target.idx).await {
        let download_dir = engine_fs.download_dir.clone();
        let check_name = target.name.clone();
        let scope = disk_space_check_scope(StreamRequestFlags {
            is_hls: query.hls,
            is_download: query.download,
            is_partial: target.is_partial,
        });
        if let Some(refusal) = disk_stream_refusal(
            download_dir,
            check_name,
            target.size,
            target.requested_content_length,
            scope,
        )
        .await
        {
            return refusal;
        }
    }

    serve_prepared_stream(
        &engine_fs,
        target,
        &info_hash,
        stream_id,
        &headers,
        &query,
        download_storage_mode,
        request_start,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal stream helper passing request context"
)]
#[expect(
    clippy::too_many_lines,
    reason = "stream serving keeps refresh/open/seek/lifecycle ordering in one place"
)]
async fn serve_prepared_stream(
    engine_fs: &Arc<enginefs::EngineFS>,
    target: PreparedStreamTarget,
    info_hash: &str,
    stream_id: u64,
    headers: &HeaderMap,
    query: &PlaybackQuery,
    download_storage_mode: &str,
    request_start: Instant,
) -> Response {
    let PreparedStreamTarget {
        engine,
        _metadata_resolution: _,
        idx,
        size,
        name,
        start,
        end,
        is_partial,
        requested_content_length,
    } = target;

    let priority: u8 = headers
        .get("enginefs-prio")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let flags = StreamRequestFlags {
        is_hls: query.hls,
        is_download: query.download,
        is_partial,
    };
    let playback_intent =
        playback_intent_for_request(flags, priority, start, requested_content_length, size);
    let lifecycle_mode = if engine.handle.manages_playback_lifecycle() {
        LifecycleMode::Native
    } else {
        LifecycleMode::Manual
    };

    // Refresh the HLS lease BEFORE opening the reader: refreshing can
    // re-select the playback priority generation (cancelling the previous
    // generation's permit token), so doing it after `get_file_with_intent`
    // could cancel the permit this very request just acquired and make the
    // first read fail with `Interrupted`. The lease is not stream
    // registration — counters/lifecycle (`on_stream_start`) still only fire
    // after a successful open below.
    if flags.is_hls {
        engine_fs
            .refresh_hls_playback(info_hash, idx, "hls-loopback")
            .await;
    }

    // Open (and seek) the reader BEFORE notifying stream start: if the
    // file cannot be opened, no lifecycle start/end pair should fire and
    // no multifile activation/cleanup should be scheduled for a stream
    // that never existed.
    let Some(mut file) = engine
        .get_file_with_intent(idx, start, priority, playback_intent)
        .await
    else {
        tracing::warn!(
            stream_id,
            info_hash = %info_hash,
            file_idx = idx,
            "stream_video get_file returned none"
        );
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to open stream reader",
        )
            .into_response();
    };

    let size = file.size;
    let name = if file.name.is_empty() {
        name
    } else {
        file.name.clone()
    };

    // A zero-length file with no Range is a valid empty 200 (HEAD already
    // behaved this way); only a range starting at/past a non-empty EOF is
    // unsatisfiable.
    if size > 0 && start >= size {
        return (StatusCode::RANGE_NOT_SATISFIABLE, "Range Not Satisfiable").into_response();
    }

    if start > 0
        && let Err(e) = file.seek(std::io::SeekFrom::Start(start)).await
    {
        tracing::warn!(stream_id, info_hash = %info_hash, file_idx = idx, error = %e, "stream_video seek error");
        return (StatusCode::INTERNAL_SERVER_ERROR, "Seek failed").into_response();
    }

    let lifecycle = notify_stream_start(
        engine_fs,
        info_hash,
        idx,
        stream_id,
        start,
        priority,
        playback_intent,
        flags,
        lifecycle_mode,
    )
    .await;

    let res_headers =
        build_stream_headers(&name, requested_content_length, start, end, size, flags);
    let reader = file.take(requested_content_length);
    let base_stream = tokio_util::io::ReaderStream::with_capacity(reader, 262_144);
    let body = Body::from_stream(StreamGuard {
        inner: base_stream,
        _lifecycle: lifecycle,
    });

    log_stream_ready(
        stream_id,
        info_hash,
        idx,
        request_start,
        start,
        end,
        flags,
        download_storage_mode,
    );

    if is_partial {
        (StatusCode::PARTIAL_CONTENT, res_headers, body).into_response()
    } else {
        (StatusCode::OK, res_headers, body).into_response()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LifecycleMode {
    Native,
    Manual,
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal lifecycle helper passing stream start metadata"
)]
async fn notify_stream_start(
    engine_fs: &Arc<enginefs::EngineFS>,
    info_hash: &str,
    idx: usize,
    stream_id: u64,
    start: u64,
    priority: u8,
    playback_intent: PlaybackIntent,
    flags: StreamRequestFlags,
    lifecycle_mode: LifecycleMode,
) -> StreamLifecycleGuard {
    if !flags.is_download && !flags.is_partial && start == 0 {
        tracing::info!(
            stream_id,
            info_hash = %info_hash,
            file_idx = idx,
            intent = ?playback_intent,
            "playback request without Range; treating as direct initial, not full download"
        );
    }
    // NOTE: the HLS lease refresh deliberately does NOT happen here. It
    // runs in `serve_prepared_stream` before the reader is opened (see
    // there); calling it after opening could cancel this reader's permit.
    engine_fs.on_stream_start(info_hash, idx).await;
    if lifecycle_mode == LifecycleMode::Manual {
        engine_fs
            .activate_multifile_file_for_playback(
                info_hash,
                idx,
                Some(HotFilePriorityPlan {
                    file_idx: idx,
                    start_offset: start,
                    priority,
                    intent: playback_intent,
                    bitrate_bytes_per_sec: None,
                }),
                "stream-read",
            )
            .await;
    }
    let lifecycle =
        StreamLifecycleGuard::new(Arc::clone(engine_fs), info_hash.to_owned(), idx, stream_id);
    if lifecycle_mode == LifecycleMode::Manual {
        engine_fs.focus_torrent(info_hash).await;
    }
    lifecycle
}

#[expect(
    clippy::too_many_arguments,
    reason = "Structured logging helper for direct stream readiness"
)]
fn log_stream_ready(
    stream_id: u64,
    info_hash: &str,
    idx: usize,
    request_start: Instant,
    start: u64,
    end: u64,
    flags: StreamRequestFlags,
    download_storage_mode: &str,
) {
    let response_elapsed_ms =
        u64::try_from(request_start.elapsed().as_millis()).unwrap_or(u64::MAX);
    if response_elapsed_ms >= 100 {
        tracing::info!(
            stream_id,
            info_hash = %info_hash,
            file_idx = idx,
            elapsed_ms = response_elapsed_ms,
            range_start = start,
            range_end = end,
            partial = flags.is_partial,
            download_storage_mode,
            stage = "http_response_ready",
            "startup: direct stream response ready"
        );
    } else {
        tracing::debug!(
            stream_id,
            info_hash = %info_hash,
            file_idx = idx,
            elapsed_ms = response_elapsed_ms,
            range_start = start,
            range_end = end,
            partial = flags.is_partial,
            download_storage_mode,
            stage = "http_response_ready",
            "startup: direct stream response ready"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_resolution_guard_balances_the_active_reader_count() {
        let active_readers = Arc::new(AtomicUsize::new(0));
        {
            let _guard = MetadataResolutionGuard {
                active_readers: Arc::clone(&active_readers),
            };
            active_readers.fetch_add(1, Ordering::SeqCst);
            assert_eq!(active_readers.load(Ordering::SeqCst), 1);
        }
        assert_eq!(active_readers.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn empty_f_filter_is_ignored_so_largest_video_wins() {
        for query in ["f=", "f", "hls=1&f="] {
            assert!(
                PlaybackQuery::parse(Some(query)).filters.is_empty(),
                "empty f filter in {query:?} must be dropped"
            );
        }
        assert_eq!(
            PlaybackQuery::parse(Some("f=1080p")).filters,
            ["1080p".to_owned()]
        );

        let files = vec![
            compat::FileCandidate {
                index: 0,
                name: "small.mkv",
                length: 10,
            },
            compat::FileCandidate {
                index: 1,
                name: "big.mkv",
                length: 20,
            },
            compat::FileCandidate {
                index: 2,
                name: "notes.txt",
                length: 99,
            },
        ];
        let parsed = PlaybackQuery::parse(Some("f="));
        assert_eq!(
            compat::resolve_file_idx("-1", &files, &parsed.filters),
            Ok(1),
            "empty f must not match the first file; largest video wins"
        );
    }

    #[test]
    fn parses_standard_ranges() {
        assert_eq!(parse_range("bytes=0-0", 10), Some((0, 0)));
        assert_eq!(parse_range("bytes=5-", 10), Some((5, 9)));
        assert_eq!(parse_range("bytes=-4", 10), Some((6, 9)));
    }

    #[test]
    fn rejects_invalid_ranges() {
        assert_eq!(parse_range("items=0-1", 10), None);
        assert_eq!(parse_range("bytes=9-1", 10), None);
        assert_eq!(parse_range("bytes=10-11", 10), None);
        assert_eq!(parse_range("bytes=0-0", 0), None);
    }

    #[test]
    fn relative_cache_root_matches_an_absolute_mount() {
        let mount = std::env::current_dir().expect("working directory");
        assert_eq!(
            available_space_on_mounts(FsPath::new("."), [(mount.as_path(), 42)]),
            Some(42),
        );
    }

    #[test]
    fn accepts_small_partial_download_when_cache_root_is_writable() {
        let temp = tempfile::tempdir().expect("temp dir");
        ensure_download_disk_ready_with(
            temp.path(),
            "movie.mkv",
            10 * 1024 * 1024,
            1,
            DiskCheckScope::Partial,
            || Some(1),
        )
        .expect("writable temp dir should pass partial request safety check");
    }

    #[test]
    fn normal_playback_uses_partial_disk_space_policy() {
        let scope = |is_download, is_partial| {
            disk_space_check_scope(StreamRequestFlags {
                is_hls: false,
                is_download,
                is_partial,
            })
        };
        assert_eq!(scope(false, false), DiskCheckScope::Partial);
        assert_eq!(scope(false, true), DiskCheckScope::Partial);
        assert_eq!(scope(true, true), DiskCheckScope::Partial);
        assert_eq!(scope(true, false), DiskCheckScope::Full);
    }

    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "Test fixture helper constructing StreamRequestFlags"
    )]
    const fn flags(is_download: bool, is_partial: bool) -> StreamRequestFlags {
        StreamRequestFlags {
            is_hls: false,
            is_download,
            is_partial,
        }
    }

    #[test]
    fn full_download_uses_download_full_intent() {
        assert_eq!(
            playback_intent_for_request(flags(true, false), 1, 0, 10_000, 10_000),
            PlaybackIntent::DownloadFull
        );
    }

    #[test]
    fn ranged_download_uses_download_range_intent() {
        assert_eq!(
            playback_intent_for_request(flags(true, true), 1, 500, 1, 10_000),
            PlaybackIntent::DownloadRange
        );
    }

    #[test]
    fn full_file_range_download_uses_download_full_intent() {
        assert_eq!(
            playback_intent_for_request(flags(true, true), 1, 0, 10_000, 10_000),
            PlaybackIntent::DownloadFull
        );
    }

    #[test]
    fn resumed_full_remaining_download_uses_download_full_intent() {
        assert_eq!(
            playback_intent_for_request(flags(true, true), 1, 5_000, 5_000, 10_000),
            PlaybackIntent::DownloadFull
        );
    }

    #[test]
    fn playback_without_range_is_direct_initial_not_download() {
        assert_eq!(
            playback_intent_for_request(flags(false, false), 1, 0, 10_000, 10_000),
            PlaybackIntent::DirectInitial
        );
    }

    #[test]
    fn tail_playback_range_is_container_metadata() {
        let file_size = 100 * 1024 * 1024;
        let tail = enginefs::backend::priorities::container_metadata_start(file_size);
        assert_eq!(
            playback_intent_for_request(flags(false, true), 1, tail, 1024, file_size),
            PlaybackIntent::ContainerMetadata
        );
    }

    #[test]
    fn large_tail_playback_range_stays_direct_seek() {
        let file_size = 100 * 1024 * 1024;
        let tail = enginefs::backend::priorities::container_metadata_start(file_size);
        assert_eq!(
            playback_intent_for_request(
                flags(false, true),
                1,
                tail,
                enginefs::backend::priorities::MAX_CONTAINER_METADATA_WINDOW_BYTES + 1,
                file_size,
            ),
            PlaybackIntent::DirectSeek
        );
    }

    #[test]
    fn small_file_non_tail_range_stays_direct_seek() {
        let file_size = 8 * 1024 * 1024;
        assert_eq!(
            playback_intent_for_request(flags(false, true), 1, 1024 * 1024, 1024, file_size),
            PlaybackIntent::DirectSeek
        );
    }

    #[test]
    fn playback_query_extracts_controls_without_decoding_trackers() {
        let query = PlaybackQuery::parse(Some(
            "tr=udp%3A%2F%2Fone&tr=https%3A%2F%2Ftwo&f=Episode+02&download=1&hls=true",
        ));

        assert!(query.download);
        assert!(query.hls);
        assert_eq!(query.filters, ["Episode 02"]);
    }

    #[test]
    fn priority_overrides_beat_download_and_metadata() {
        // Priority 255 is the internal probe channel (ffprobe /
        // OpenSubtitles hash) and 0 is background keep-alive. Both
        // must win over download and container-metadata handling or
        // a probe read would trigger a full download.
        let file_size = 100 * 1024 * 1024;
        let tail = enginefs::backend::priorities::container_metadata_start(file_size);

        assert_eq!(
            playback_intent_for_request(flags(true, false), 255, 0, file_size, file_size),
            PlaybackIntent::InternalProbe
        );
        assert_eq!(
            playback_intent_for_request(flags(false, true), 255, tail, 1024, file_size),
            PlaybackIntent::InternalProbe
        );
        assert_eq!(
            playback_intent_for_request(flags(true, false), 0, 0, file_size, file_size),
            PlaybackIntent::Background
        );
    }

    #[test]
    fn hls_requests_classify_to_hls_intents() {
        let hls = |is_partial| StreamRequestFlags {
            is_hls: true,
            is_download: false,
            is_partial,
        };

        assert_eq!(
            playback_intent_for_request(hls(false), 1, 0, 10_000, 10_000),
            PlaybackIntent::HlsInitial
        );
        assert_eq!(
            playback_intent_for_request(hls(true), 1, 5_000, 1_000, 10_000),
            PlaybackIntent::HlsSeek
        );

        // A tail probe on an HLS stream is still a container-metadata
        // read, not a seek: that check runs before the HLS family.
        let file_size = 100 * 1024 * 1024;
        let tail = enginefs::backend::priorities::container_metadata_start(file_size);
        assert_eq!(
            playback_intent_for_request(hls(true), 1, tail, 1024, file_size),
            PlaybackIntent::ContainerMetadata
        );
    }

    #[test]
    fn query_booleans_accept_1_true_and_yes_only() {
        for (value, expected) in [
            ("1", true),
            ("true", true),
            ("TRUE", true),
            ("yes", true),
            ("Yes", true),
            ("0", false),
            ("false", false),
            ("no", false),
            ("2", false),
            ("", false),
        ] {
            assert_eq!(query_value_is_true(value), expected, "value={value:?}");
        }

        let intent = PlaybackQuery::parse(Some("enginefs-intent=HLS"));
        assert!(intent.hls);
        let other = PlaybackQuery::parse(Some("enginefs-intent=direct"));
        assert!(!other.hls);
    }

    #[test]
    fn content_type_matches_extension_case_insensitively() {
        assert_eq!(content_type_for_name("Movie.MKV"), "video/x-matroska");
        assert_eq!(content_type_for_name("movie.Mp4"), "video/mp4");
        assert_eq!(
            content_type_for_name("no-extension"),
            "application/octet-stream"
        );
        assert_eq!(
            content_type_for_name("archive.tar.gz"),
            "application/octet-stream"
        );
    }

    #[test]
    fn partial_response_carries_content_range_full_response_does_not() {
        let partial = StreamRequestFlags {
            is_hls: false,
            is_download: false,
            is_partial: true,
        };
        let headers = build_stream_headers("movie.mkv", 100, 900, 999, 1000, partial);
        assert_eq!(
            headers
                .get(header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok()),
            Some("bytes 900-999/1000")
        );
        assert_eq!(
            headers
                .get(header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()),
            Some("100")
        );
        assert!(
            headers.get(header::CONTENT_DISPOSITION).is_none(),
            "plain playback must not force a download disposition"
        );

        let full = StreamRequestFlags {
            is_partial: false,
            ..partial
        };
        let headers = build_stream_headers("movie.mkv", 1000, 0, 999, 1000, full);
        assert!(headers.get(header::CONTENT_RANGE).is_none());
        assert_eq!(
            headers
                .get(header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok()),
            Some("1000")
        );

        let download = StreamRequestFlags {
            is_download: true,
            ..partial
        };
        let headers = build_stream_headers("movie.mkv", 100, 900, 999, 1000, download);
        assert!(headers.get(header::CONTENT_DISPOSITION).is_some());
    }

    // 512 MiB safety margin, as a literal: these tests pin the policy
    // value instead of deriving expectations from the code under test.
    // Available space is injected, so the outcome never depends on how
    // much room the development or CI disk happens to have left.
    const MARGIN: u64 = 512 * 1024 * 1024;

    #[test]
    fn full_download_disk_check_requires_remaining_plus_safety_margin() {
        // A full download whose size exactly equals the available
        // space still fails, because the margin must fit on top:
        // required = 1000 + 536_870_912.
        let temp = tempfile::tempdir().expect("temp dir");

        let err = ensure_download_disk_ready_with(
            temp.path(),
            "movie.mkv",
            1000,
            1000,
            DiskCheckScope::Full,
            || Some(1000),
        )
        .expect_err("full download must reserve the safety margin");
        assert!(
            err.contains("insufficient download cache space (available=1000, required=536871912)"),
            "{err}"
        );
    }

    #[test]
    fn full_download_only_requires_the_remaining_bytes_plus_margin() {
        // 400 of 1000 bytes already exist on disk, so exactly the
        // remaining 600 bytes plus the margin must fit: available
        // 536_871_512 is enough, but would not be if the full file
        // size were required again.
        let temp = tempfile::tempdir().expect("temp dir");
        std::fs::write(temp.path().join("movie.mkv"), [0u8; 400]).expect("existing partial file");

        ensure_download_disk_ready_with(
            temp.path(),
            "movie.mkv",
            1000,
            1000,
            DiskCheckScope::Full,
            || Some(600 + MARGIN),
        )
        .expect("remaining bytes plus margin exactly fitting must pass");
    }

    #[test]
    fn partial_download_disk_check_caps_requirement_at_the_margin() {
        // A partial request far larger than the 512 MiB margin only
        // requires the margin, not the whole requested length. Exactly
        // the margin available is sufficient.
        let temp = tempfile::tempdir().expect("temp dir");

        ensure_download_disk_ready_with(
            temp.path(),
            "movie.mkv",
            10 * 1024 * 1024 * 1024,
            10 * 1024 * 1024 * 1024,
            DiskCheckScope::Partial,
            || Some(MARGIN),
        )
        .expect("partial check caps its requirement at the safety margin");
    }

    fn zero_length_torrent() -> (Vec<u8>, String) {
        // libtorrent rejects torrents whose total length is zero, so the
        // zero-length file rides along in a two-file torrent whose single
        // piece hashes the 4 payload bytes of the second file.
        let piece_hash = crate::local_addon::torrent::sha1_digest(b"data");
        let mut info = b"d5:filesl\
            d6:lengthi0e4:pathl9:empty.mkvee\
            d6:lengthi4e4:pathl11:payload.bineee\
            4:name6:bundle12:piece lengthi16384e6:pieces20:"
            .to_vec();
        info.extend_from_slice(&piece_hash);
        info.push(b'e');
        let mut bytes = b"d4:info".to_vec();
        bytes.extend_from_slice(&info);
        bytes.push(b'e');
        let hash = hex::encode(crate::local_addon::torrent::sha1_digest(&info));
        (bytes, hash)
    }

    #[tokio::test]
    async fn zero_length_file_get_head_and_range_semantics() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = crate::state::AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;
        let (torrent_bytes, hash) = zero_length_torrent();
        state
            .engine
            .add_torrent(enginefs::backend::TorrentSource::Bytes(torrent_bytes), None)
            .await
            .expect("add zero-length torrent");

        // HEAD on the zero-length file: 200 with Content-Length 0.
        let head = head_stream_video(
            State(state.clone()),
            HeaderMap::new(),
            Path((hash.clone(), "0".to_owned())),
            RawQuery(None),
        )
        .await;
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers().get(header::CONTENT_LENGTH).unwrap(), "0");

        // Plain GET (no Range) must agree: empty 200, not 416.
        let get = stream_video(
            State(state.clone()),
            HeaderMap::new(),
            Path((hash.clone(), "0".to_owned())),
            RawQuery(None),
        )
        .await;
        assert_eq!(
            get.status(),
            StatusCode::OK,
            "zero-length GET without Range must be an empty 200, not 416"
        );
        assert_eq!(get.headers().get(header::CONTENT_LENGTH).unwrap(), "0");
        let body = axum::body::to_bytes(get.into_body(), usize::MAX)
            .await
            .expect("read body");
        assert!(body.is_empty(), "zero-length file body must be empty");

        // An explicit Range on an empty file is still unsatisfiable.
        let mut range_headers = HeaderMap::new();
        range_headers.insert(header::RANGE, "bytes=0-".parse().expect("range header"));
        let ranged = stream_video(
            State(state.clone()),
            range_headers,
            Path((hash.clone(), "0".to_owned())),
            RawQuery(None),
        )
        .await;
        assert_eq!(ranged.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    }

    #[tokio::test]
    async fn stream_rejects_malformed_info_hash_without_creating_engine() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = crate::state::AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;

        for malformed in ["nothex", "0123", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"] {
            let response = stream_video(
                State(state.clone()),
                HeaderMap::new(),
                Path((malformed.to_owned(), "0".to_owned())),
                RawQuery(None),
            )
            .await;
            assert_eq!(
                response.status(),
                StatusCode::BAD_REQUEST,
                "malformed info hash {malformed} must be rejected"
            );
            assert!(
                state.engine.get_engine(malformed).await.is_none(),
                "no engine may be created for malformed hash {malformed}"
            );
        }
    }

    #[tokio::test]
    async fn failed_stream_open_does_not_fire_stream_start() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = crate::state::AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;
        let (torrent_bytes, hash) = zero_length_torrent();
        state
            .engine
            .add_torrent(enginefs::backend::TorrentSource::Bytes(torrent_bytes), None)
            .await
            .expect("add torrent");
        let engine = state
            .engine
            .get_engine(&hash)
            .await
            .expect("engine present after add");

        // File index 99 does not exist: opening the reader fails. Stream
        // start must not fire for a stream that never opened.
        let target = PreparedStreamTarget {
            _metadata_resolution: MetadataResolutionGuard::acquire(&engine).await,
            engine: Arc::clone(&engine),
            idx: 99,
            size: 4,
            name: "payload.bin".to_owned(),
            start: 0,
            end: 3,
            is_partial: false,
            requested_content_length: 4,
        };
        let response = serve_prepared_stream(
            &state.engine,
            target,
            &hash,
            4242,
            &HeaderMap::new(),
            &PlaybackQuery::default(),
            "memoryOnly",
            Instant::now(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);

        let snapshot = state.engine.diagnostics_snapshot().await;
        assert_eq!(
            snapshot.streams.engine_active_streams, 0,
            "failed open must not register an active stream"
        );
        assert!(
            snapshot
                .streams
                .active_file_streams
                .iter()
                .all(|stream| stream.count == 0),
            "no file stream may be registered for the failed open: {:?}",
            snapshot.streams.active_file_streams
        );
    }

    #[tokio::test]
    async fn hls_probe_returns_insufficient_storage_when_cache_is_unwritable() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let mut state = AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;
        state.download_engine_disk_backed = true;
        let (torrent, hash) = zero_length_torrent();
        state
            .download_engine
            .add_torrent(enginefs::backend::TorrentSource::Bytes(torrent), None)
            .await
            .expect("add torrent");
        let cache = &state.download_engine.download_dir;
        std::fs::rename(cache, engine_root.path().join("saved-cache")).expect("move test cache");
        std::fs::write(cache, b"blocks directory creation").expect("replace test cache with file");

        let response = crate::routes::hls::get_probe(State(state), Path((hash, 1))).await;

        assert_eq!(response.status(), StatusCode::INSUFFICIENT_STORAGE);
    }

    #[tokio::test]
    async fn hls_refresh_before_open_keeps_download_intent_reader_alive() {
        let config_dir = tempfile::tempdir().expect("config dir");
        let engine_root = tempfile::tempdir().expect("engine root");
        let state = crate::state::AppState::test_app_state(
            engine_root.path().to_path_buf(),
            crate::routes::system::ServerSettings::default(),
            config_dir.path().to_path_buf(),
        )
        .await;
        let (torrent_bytes, hash) = zero_length_torrent();
        state
            .engine
            .add_torrent(enginefs::backend::TorrentSource::Bytes(torrent_bytes), None)
            .await
            .expect("add torrent");
        let engine = state
            .engine
            .get_engine(&hash)
            .await
            .expect("engine present after add");

        // `download` + `hls` together select the DownloadFull playback
        // intent (native priority 7), while an HLS lease refresh selects
        // priority 1 and cancels the previous generation's permit token.
        // Refreshing after the reader opens (the old order) therefore made
        // the first read fail with `Interrupted`; refreshing first leaves
        // the reader merely waiting for pieces that never arrive here, so
        // the body stays pending instead of erroring.
        let target = PreparedStreamTarget {
            _metadata_resolution: MetadataResolutionGuard::acquire(&engine).await,
            engine: Arc::clone(&engine),
            idx: 1,
            size: 4,
            name: "payload.bin".to_owned(),
            start: 0,
            end: 3,
            is_partial: false,
            requested_content_length: 4,
        };
        let query = PlaybackQuery {
            download: true,
            hls: true,
            filters: Vec::new(),
        };
        let response = serve_prepared_stream(
            &state.engine,
            target,
            &hash,
            4243,
            &HeaderMap::new(),
            &query,
            "memoryOnly",
            Instant::now(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);

        let read = tokio::time::timeout(
            Duration::from_secs(1),
            axum::body::to_bytes(response.into_body(), usize::MAX),
        )
        .await;
        // `Err` here can only be the timeout's `Elapsed`: the body read
        // itself never completed (neither with bytes nor an error).
        assert!(
            read.is_err(),
            "first read must wait for pieces, not fail after headers commit: {read:?}"
        );
    }

    #[test]
    fn partial_download_below_the_margin_available_fails() {
        let temp = tempfile::tempdir().expect("temp dir");

        let err = ensure_download_disk_ready_with(
            temp.path(),
            "movie.mkv",
            10 * 1024 * 1024 * 1024,
            10 * 1024 * 1024 * 1024,
            DiskCheckScope::Partial,
            || Some(MARGIN - 1),
        )
        .expect_err("one byte below the margin must fail");
        assert!(
            err.contains(
                "insufficient download cache space (available=536870911, required=536870912)"
            ),
            "{err}"
        );
    }
}
