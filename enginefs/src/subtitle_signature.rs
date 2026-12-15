//! Embedded-subtitle timing signature computed from a media URL.
#![expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "Numeric conversions mirror upstream JS Number semantics; \
              container parsers bounds-check values before converting"
)]
//!
//! Ports upstream `stremio-server` 4.23.0's `subtitleSignature` module:
//! given a `file:` or `http(s)` media URL (and an optional container hint),
//! only the container index is read (matroska `Cues`, or the MP4 `moov`
//! sample tables) and the timing of embedded subtitle tracks is reduced to
//! a compact `v1.` signature string. Output shapes and scores mirror the
//! upstream implementation so signatures are interchangeable.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::Compression;
use flate2::write::DeflateEncoder;
use serde::Serialize;
use std::io::Write as _;
use url::Url;

/// Errors upstream can surface from signature computation. Messages match
/// the upstream strings verbatim; only the `NO_TIMING` case is handled
/// internally (it yields a null signature, not an error).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SubtitleSignatureError {
    /// The supplied URL is missing or not `file:`/`http(s)`.
    #[error("videoUrl is required")]
    InvalidRequest,
    /// Container bytes matched neither matroska nor mp4.
    #[error("unsupported media container")]
    UnsupportedContainer,
    /// The media source answered a range request with a non-206 status
    /// or a mismatched `Content-Range`.
    #[error("media source does not support byte ranges")]
    NoByteRanges,
    /// The play URL answered the probe with a non-2xx/non-3xx status.
    #[error("media play URL is not readable")]
    PlayUrlNotReadable,
    /// Redirect resolution exceeded five hops.
    #[error("media play URL redirected too many times")]
    TooManyRedirects,
    /// A redirect pointed at a non-http(s) scheme.
    #[error("media play URL redirect protocol is unsupported")]
    RedirectProtocol,
    /// The redirect-resolution probe timed out.
    #[error("media play URL resolution timed out")]
    ResolveTimeout,
    /// A range request timed out.
    #[error("embedded subtitle index timed out")]
    IndexTimeout,
    /// A range request started before byte zero.
    #[error("embedded subtitle index is invalid")]
    IndexInvalid,
    /// The container ended before the subtitle index was complete.
    #[error("embedded subtitle index is incomplete")]
    IndexIncomplete,
    /// More than 64 MiB of index bytes were read.
    #[error("embedded subtitle index exceeded emergency byte ceiling")]
    ByteCeiling,
    /// A file range fell outside the file.
    #[error("invalid media byte range")]
    InvalidByteRange,
    /// The encoded signature exceeds the upstream length cap.
    #[error("complete embedded subtitle timing is too large")]
    TimingTooLarge,
    /// Fewer than eight bytes remained for an MP4 box header.
    #[error("MP4 box header is incomplete")]
    Mp4BoxHeaderIncomplete,
    /// Fewer than sixteen bytes remained for an extended MP4 box header.
    #[error("MP4 extended box header is incomplete")]
    Mp4ExtendedHeaderIncomplete,
    /// An MP4 box size was inconsistent with its container or total size.
    #[error("MP4 box size is invalid")]
    Mp4BoxSizeInvalid,
    /// Total media size is unavailable (`Content-Range: */`).
    #[error("MP4 size is unavailable")]
    Mp4SizeUnavailable,
    /// `ftyp`/`moov` (or required metadata) was not found.
    #[error("MP4 metadata is incomplete")]
    Mp4MetadataIncomplete,
    /// A box table held a thousand or more boxes.
    #[error("MP4 box table is invalid")]
    Mp4BoxTableInvalid,
    /// A sample table was structurally inconsistent.
    #[error("MP4 sample table is invalid")]
    Mp4SampleTableInvalid,
    /// A fragmented MP4 (`mvex`) has no complete subtitle sample table.
    #[error("fragmented MP4 has no complete subtitle sample table")]
    FragmentedMp4,
    /// Filesystem failure while reading a `file:` URL.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Transport failure; the text has any URL stripped before use.
    #[error("{0}")]
    Transport(String),
}

/// Result payload returned to the client (upstream `result` object).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct SubtitleSignatureResult {
    /// `v1.` base64url-deflated timing bitmaps, or `null` when no usable
    /// embedded-subtitle timing exists.
    pub signature: Option<String>,
    /// Bitmap resolution in milliseconds (250 when a signature is present).
    #[serde(rename = "resolutionMs", skip_serializing_if = "Option::is_none")]
    pub resolution_ms: Option<u32>,
    /// Active 250 ms bins per encoded candidate.
    #[serde(rename = "activeBins", skip_serializing_if = "Option::is_none")]
    pub active_bins: Option<Vec<u32>>,
    /// Source track id per encoded candidate.
    #[serde(rename = "trackIds", skip_serializing_if = "Option::is_none")]
    pub track_ids: Option<Vec<u64>>,
    /// Encoding mode per candidate: `"range"` or `"event"`.
    #[serde(rename = "trackModes", skip_serializing_if = "Option::is_none")]
    pub track_modes: Option<Vec<&'static str>>,
    /// Detected container: `"matroska"` or `"mp4"`.
    pub container: String,
    /// Video frame rate in milli-fps, when the container declares one.
    #[serde(rename = "videoFpsMilli")]
    pub video_fps_milli: Option<u32>,
}

const EMERGENCY_INDEX_BYTES: u64 = 67_108_864;
const MAX_SIGNATURE_LENGTH: usize = 6144;
const MAX_MP4_TOP_LEVEL_BOXES: usize = 1000;
const MAX_TEXT_SAMPLES: u64 = 345_600;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_REDIRECTS: u32 = 5;
const CACHE_CAPACITY: usize = 64;
const BIN_MS: f64 = 250.0;
/// Bitmap resolution reported in results; mirrors `BIN_MS`.
const RESOLUTION_MS: u32 = 250;
const MAX_MEDIA_MS: f64 = 86_400_000.0;
const MP4_VIDEO_ENTRIES: [&str; 8] = [
    "avc1", "avc2", "avc3", "avc4", "av01", "hvc1", "hev1", "encv",
];

type SignatureResult<T> = Result<T, SubtitleSignatureError>;

/// Compute the embedded-subtitle timing signature for a media URL.
///
/// `url` must be a `file:` or `http(s)` URL; `container_hint` may name
/// matroska/webm or mp4/mov (substring match, case-insensitive) or be
/// empty, in which case the container is sniffed from the first bytes.
/// Successful results are memoized (64 entries, FIFO eviction); errors
/// are not cached, mirroring upstream's rejected-promise eviction.
///
/// `file:` URLs are accepted for upstream parity: local-addon playback
/// hands out `file:` media URLs, and this endpoint returns only timing
/// signatures, never file contents. The server keeps the upstream local
/// companion trust model (no per-request authentication).
///
/// # Errors
///
/// Returns [`SubtitleSignatureError`] for unreadable media, unsupported
/// byte ranges, malformed container indexes, or the byte ceiling.
pub async fn subtitle_signature(
    url: &str,
    container_hint: &str,
) -> SignatureResult<SubtitleSignatureResult> {
    let key = format!("{container_hint}\n{url}");
    if let Some(cached) = cache_get(&key) {
        return Ok((*cached).clone());
    }
    let parsed = Url::parse(url).map_err(|_| SubtitleSignatureError::InvalidRequest)?;
    if !matches!(parsed.scheme(), "http" | "https" | "file") {
        return Err(SubtitleSignatureError::InvalidRequest);
    }
    let result = inspect(&parsed, container_hint).await?;
    cache_put(key, Arc::new(result.clone()));
    Ok(result)
}

fn cache_get(key: &str) -> Option<Arc<SubtitleSignatureResult>> {
    signature_cache()
        .lock()
        .expect("signature cache lock poisoned")
        .0
        .get(key)
        .cloned()
}

fn cache_put(key: String, result: Arc<SubtitleSignatureResult>) {
    let cache = signature_cache();
    let mut guard = cache.lock().expect("signature cache lock poisoned");
    guard.0.insert(key.clone(), result);
    guard.1.push_back(key);
    while guard.1.len() > CACHE_CAPACITY {
        if let Some(oldest) = guard.1.pop_front() {
            guard.0.remove(&oldest);
        }
    }
}

type SignatureCache = Mutex<(
    HashMap<String, Arc<SubtitleSignatureResult>>,
    VecDeque<String>,
)>;

fn signature_cache() -> &'static SignatureCache {
    static CACHE: OnceLock<SignatureCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new((HashMap::new(), VecDeque::new())))
}

async fn inspect(url: &Url, container_hint: &str) -> SignatureResult<SubtitleSignatureResult> {
    let source = RangeSource::open(url).await?;
    let hint = container_hint.to_ascii_lowercase();
    let container = if hint.contains("matroska") || hint.contains("webm") {
        Container::Matroska
    } else if hint.contains("mp4") || hint.contains("mov") {
        Container::Mp4
    } else {
        sniff_container(&source).await?
    };
    match container {
        Container::Matroska => matroska::inspect(&source).await,
        Container::Mp4 => mp4::inspect(&source).await,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    Matroska,
    Mp4,
}

impl Container {
    fn as_str(self) -> &'static str {
        match self {
            Container::Matroska => "matroska",
            Container::Mp4 => "mp4",
        }
    }
}

async fn sniff_container(source: &RangeSource) -> SignatureResult<Container> {
    let (first, _) = source.read_range(0, 15).await?;
    if first.len() >= 4
        && u32::from_be_bytes([first[0], first[1], first[2], first[3]]) == 0x1A45_DFA3
    {
        return Ok(Container::Matroska);
    }
    if first.len() >= 8 && &first[4..8] == b"ftyp" {
        return Ok(Container::Mp4);
    }
    Err(SubtitleSignatureError::UnsupportedContainer)
}

/// Byte-range reader over a `file:` path or an `http(s)` URL with the
/// upstream 64 MiB index-byte ceiling accounted across every read.
struct RangeSource {
    kind: SourceKind,
    bytes_used: AtomicU64,
}

enum SourceKind {
    File(PathBuf),
    Http(Url),
}

impl RangeSource {
    async fn open(url: &Url) -> SignatureResult<Self> {
        let kind = if url.scheme() == "file" {
            SourceKind::File(file_url_to_path(url))
        } else {
            let resolved = resolve_redirects(url).await?;
            SourceKind::Http(resolved)
        };
        Ok(Self {
            kind,
            bytes_used: AtomicU64::new(0),
        })
    }

    fn account(&self, bytes: u64) -> SignatureResult<()> {
        let total = self.bytes_used.fetch_add(bytes, Ordering::Relaxed) + bytes;
        if total > EMERGENCY_INDEX_BYTES {
            return Err(SubtitleSignatureError::ByteCeiling);
        }
        Ok(())
    }

    /// Read `start..=end`, returning the bytes and the total media size
    /// when the source reports one.
    async fn read_range(&self, start: u64, end: u64) -> SignatureResult<(Vec<u8>, Option<u64>)> {
        match &self.kind {
            SourceKind::File(path) => self.read_file_range(path, start, end).await,
            SourceKind::Http(url) => self.read_http_range(url, start, end).await,
        }
    }

    async fn read_file_range(
        &self,
        path: &PathBuf,
        start: u64,
        end: u64,
    ) -> SignatureResult<(Vec<u8>, Option<u64>)> {
        use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
        let mut file = tokio::fs::File::open(path).await?;
        let size = file.metadata().await?.len();
        if start > end || start >= size {
            return Err(SubtitleSignatureError::InvalidByteRange);
        }
        let length = (end - start + 1).min(size - start) as usize;
        if length == 0 {
            return Err(SubtitleSignatureError::InvalidByteRange);
        }
        let remaining = EMERGENCY_INDEX_BYTES
            - self
                .bytes_used
                .load(Ordering::Relaxed)
                .min(EMERGENCY_INDEX_BYTES);
        if length as u64 > remaining {
            return Err(SubtitleSignatureError::ByteCeiling);
        }
        file.seek(std::io::SeekFrom::Start(start)).await?;
        let mut buffer = vec![0u8; length];
        let mut filled = 0usize;
        while filled < length {
            let read = file.read(&mut buffer[filled..]).await?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        buffer.truncate(filled);
        self.account(filled as u64)?;
        Ok((buffer, Some(size)))
    }

    async fn read_http_range(
        &self,
        url: &Url,
        start: u64,
        end: u64,
    ) -> SignatureResult<(Vec<u8>, Option<u64>)> {
        let mut response = http_client_for(url)
            .get(url.clone())
            .header("Range", format!("bytes={start}-{end}"))
            .header("enginefs-prio", "10")
            .send()
            .await
            .map_err(http_index_error)?;
        if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(SubtitleSignatureError::NoByteRanges);
        }
        let content_range = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(parse_content_range);
        let Some(range) = content_range else {
            return Err(SubtitleSignatureError::NoByteRanges);
        };
        validate_response_range(&range, start, end)?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(http_index_error)? {
            self.account(chunk.len() as u64)?;
            body.extend_from_slice(&chunk);
        }
        if body.len() as u64 != range.end - range.start + 1 {
            return Err(SubtitleSignatureError::NoByteRanges);
        }
        Ok((body, range.total))
    }
}

/// Parse `Content-Range: bytes <start>-<end>/<total>|*`.
fn parse_content_range(value: &str) -> Option<ContentRange> {
    let rest = value.trim().strip_prefix("bytes ")?.trim();
    let (span, total) = rest.split_once('/')?;
    let (start, end) = span.split_once('-')?;
    Some(ContentRange {
        start: start.trim().parse().ok()?,
        end: end.trim().parse().ok()?,
        total: if total.trim() == "*" {
            None
        } else {
            Some(total.trim().parse().ok()?)
        },
    })
}

struct ContentRange {
    start: u64,
    end: u64,
    total: Option<u64>,
}

/// Validate a `Content-Range` header against the requested span. Ranges
/// clipped at EOF (`end` below the requested end, at `total - 1`) pass;
/// ends beyond the request or beyond the known total are rejected.
fn validate_response_range(
    range: &ContentRange,
    requested_start: u64,
    requested_end: u64,
) -> SignatureResult<()> {
    if range.start != requested_start || range.end < range.start || range.end > requested_end {
        return Err(SubtitleSignatureError::NoByteRanges);
    }
    if let Some(total) = range.total
        && range.end >= total
    {
        return Err(SubtitleSignatureError::NoByteRanges);
    }
    Ok(())
}

fn transport_message(error: reqwest::Error) -> SubtitleSignatureError {
    SubtitleSignatureError::Transport(error.without_url().to_string())
}

fn http_index_error(error: reqwest::Error) -> SubtitleSignatureError {
    if error.is_timeout() {
        SubtitleSignatureError::IndexTimeout
    } else {
        transport_message(error)
    }
}

fn http_resolve_error(error: reqwest::Error) -> SubtitleSignatureError {
    if error.is_timeout() {
        SubtitleSignatureError::ResolveTimeout
    } else {
        transport_message(error)
    }
}

fn http_client_for(url: &Url) -> &'static reqwest::Client {
    let loopback_https = url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("local.strem.io" | "localhost" | "127.0.0.1" | "::1")
        );
    if loopback_https {
        insecure_client()
    } else {
        http_client()
    }
}

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("failed to build HTTP client for subtitle signature")
    })
}

fn insecure_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .danger_accept_invalid_certs(true)
            .build()
            .expect("failed to build loopback HTTP client for subtitle signature")
    })
}

/// Follow the upstream resolution pre-pass: probe with `Range: bytes=0-0`,
/// follow at most five http(s) redirects, and require a 2xx answer.
async fn resolve_redirects(url: &Url) -> SignatureResult<Url> {
    let mut current = url.clone();
    for hops in 0.. {
        let response = http_client_for(&current)
            .get(current.clone())
            .header("Range", "bytes=0-0")
            .header("enginefs-prio", "10")
            .send()
            .await
            .map_err(http_resolve_error)?;
        let status = response.status();
        if status.is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let Some(location) = location else {
                return Err(SubtitleSignatureError::PlayUrlNotReadable);
            };
            if hops >= MAX_REDIRECTS {
                return Err(SubtitleSignatureError::TooManyRedirects);
            }
            let next = current
                .join(&location)
                .map_err(|_| SubtitleSignatureError::RedirectProtocol)?;
            if !matches!(next.scheme(), "http" | "https") {
                return Err(SubtitleSignatureError::RedirectProtocol);
            }
            current = next;
            continue;
        }
        if status.is_success() {
            return Ok(current);
        }
        return Err(SubtitleSignatureError::PlayUrlNotReadable);
    }
    unreachable!("redirect loop returns from every branch")
}

fn file_url_to_path(url: &Url) -> PathBuf {
    if let Ok(path) = url.to_file_path() {
        return path;
    }
    // Lenient fallback mirroring upstream `filePath`: percent-decode the
    // pathname (and drop a leading slash before a Windows drive letter).
    let mut pathname = percent_decode(url.path());
    if cfg!(windows) {
        let bytes = pathname.as_bytes();
        if bytes.len() > 2 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':'
        {
            pathname.remove(0);
        }
    }
    PathBuf::from(pathname)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex =
                |pos: usize| -> Option<u8> { (bytes[pos] as char).to_digit(16).map(|d| d as u8) };
            if let (Some(hi), Some(lo)) = (hex(index + 1), hex(index + 2)) {
                out.push((hi << 4) | lo);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Signature math (candidate bitmaps, scoring, encoding)
// ---------------------------------------------------------------------------

#[must_use]
fn fps_milli_from_rate(fps: f64) -> Option<u32> {
    if !fps.is_finite() || fps <= 0.0 {
        return None;
    }
    let milli = fps.mul_add(1000.0, 0.0).round();
    if (5000.0..=120_000.0).contains(&milli) {
        Some(milli as u32)
    } else {
        None
    }
}

#[derive(Clone)]
enum CandidateTiming {
    Ranges(Vec<(f64, f64)>),
    Starts(Vec<f64>),
}

#[derive(Clone)]
struct Candidate {
    track_id: u64,
    timing: CandidateTiming,
}

#[derive(Clone)]
struct UsableCandidate {
    track_id: u64,
    mode: u8,
    bitmap: Vec<u8>,
    active_bins: u32,
}

fn bitmap_from_ranges(ranges: &[(f64, f64)]) -> Option<(Vec<u8>, u32)> {
    let max_end = ranges.iter().map(|range| range.1).fold(0.0_f64, f64::max);
    if max_end.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || max_end > MAX_MEDIA_MS {
        return None;
    }
    let mut bitmap = vec![0u8; (max_end / BIN_MS / 8.0).ceil() as usize];
    let mut active_bins: u32 = 0;
    for &(start, end) in ranges {
        let start_bin = (start / BIN_MS).floor();
        let end_bin = ((end - 1.0) / BIN_MS).floor();
        let mut bin = start_bin;
        while bin <= end_bin {
            if bin >= 0.0 {
                let bin_index = bin as usize;
                let byte_index = bin_index / 8;
                let mask = 1u8 << (bin_index % 8);
                if bitmap[byte_index] & mask == 0 {
                    bitmap[byte_index] |= mask;
                    active_bins += 1;
                }
            }
            bin += 1.0;
        }
    }
    if active_bins >= 30 {
        Some((bitmap, active_bins))
    } else {
        None
    }
}

fn bitmap_from_events(events: &[f64]) -> Option<(Vec<u8>, u32)> {
    let max_event = events.iter().copied().fold(0.0_f64, f64::max);
    if max_event.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || max_event > MAX_MEDIA_MS
    {
        return None;
    }
    let mut bitmap = vec![0u8; (max_event / BIN_MS / 8.0).floor() as usize + 1];
    let mut active_bins: u32 = 0;
    for &event in events {
        let bin = (event / BIN_MS).floor();
        if bin >= 0.0 {
            let bin_index = bin as usize;
            let byte_index = bin_index / 8;
            let mask = 1u8 << (bin_index % 8);
            if bitmap[byte_index] & mask == 0 {
                bitmap[byte_index] |= mask;
                active_bins += 1;
            }
        }
    }
    if active_bins >= 30 {
        Some((bitmap, active_bins))
    } else {
        None
    }
}

fn bitmap_jaccard(left: &[u8], right: &[u8]) -> f64 {
    let length = left.len().max(right.len());
    let (mut intersection, mut union) = (0u32, 0u32);
    for index in 0..length {
        let left_byte = left.get(index).copied().unwrap_or(0);
        let right_byte = right.get(index).copied().unwrap_or(0);
        intersection += (left_byte & right_byte).count_ones();
        union += (left_byte | right_byte).count_ones();
    }
    if union > 0 {
        f64::from(intersection) / f64::from(union)
    } else {
        0.0
    }
}

/// Merged-active coverage of a track's ranges over their span.
fn ranges_coverage(ranges: &[(f64, f64)]) -> f64 {
    let (mut active, mut min_start, mut max_end) = (0.0_f64, f64::INFINITY, 0.0_f64);
    let mut merged_end = f64::NEG_INFINITY;
    for &(start, end) in ranges {
        if start >= merged_end {
            active += end - start;
        } else if end > merged_end {
            active += end - merged_end;
        }
        if end > merged_end {
            merged_end = end;
        }
        if start < min_start {
            min_start = start;
        }
        if end > max_end {
            max_end = end;
        }
    }
    let span = max_end - min_start;
    if span > 0.0 { active / span } else { 1.0 }
}

/// Group candidates whose bitmaps are pairwise ≥0.85 Jaccard-similar,
/// sort groups, and pick each group's medoid, keeping at most `limit`.
fn signature_candidates(candidates: &[UsableCandidate], limit: usize) -> Vec<usize> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let existing = groups.iter_mut().find(|group| {
            group
                .iter()
                .all(|&other| bitmap_jaccard(&candidate.bitmap, &candidates[other].bitmap) >= 0.85)
        });
        match existing {
            Some(group) => group.push(index),
            None => groups.push(vec![index]),
        }
    }
    groups.sort_by(|left, right| {
        if left.len() != right.len() {
            return right.len().cmp(&left.len());
        }
        let left_active = left
            .iter()
            .map(|&i| candidates[i].active_bins)
            .max()
            .unwrap_or(0);
        let right_active = right
            .iter()
            .map(|&i| candidates[i].active_bins)
            .max()
            .unwrap_or(0);
        if left_active != right_active {
            return right_active.cmp(&left_active);
        }
        candidates[left[0]]
            .track_id
            .cmp(&candidates[right[0]].track_id)
    });
    groups
        .iter()
        .take(limit)
        .map(|group| {
            let mut scored: Vec<(usize, f64)> = group
                .iter()
                .map(|&candidate_index| {
                    let score = group
                        .iter()
                        .map(|&other| {
                            bitmap_jaccard(
                                &candidates[candidate_index].bitmap,
                                &candidates[other].bitmap,
                            )
                        })
                        .sum::<f64>()
                        / group.len() as f64;
                    (candidate_index, score)
                })
                .collect();
            scored.sort_by(|left, right| {
                if let Some(ordering) = right.1.partial_cmp(&left.1)
                    && ordering != std::cmp::Ordering::Equal
                {
                    return ordering;
                }
                let left_candidate = &candidates[left.0];
                let right_candidate = &candidates[right.0];
                if left_candidate.active_bins != right_candidate.active_bins {
                    return right_candidate.active_bins.cmp(&left_candidate.active_bins);
                }
                left_candidate.track_id.cmp(&right_candidate.track_id)
            });
            scored
                .first()
                .expect("signature candidate groups are never empty")
                .0
        })
        .collect()
}

fn encode_signature(selected: &[UsableCandidate]) -> SignatureResult<(String, usize)> {
    let mut remaining: Vec<&UsableCandidate> = selected.iter().collect();
    while !remaining.is_empty() {
        let mut body: Vec<u8> = Vec::new();
        body.push(remaining.len() as u8);
        for candidate in &remaining {
            body.push(u8::from(candidate.mode == 1));
            body.extend_from_slice(&(candidate.bitmap.len() as u32).to_be_bytes());
            body.extend_from_slice(&candidate.bitmap);
        }
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&body)
            .expect("deflating an in-memory signature cannot fail");
        let compressed = encoder
            .finish()
            .expect("finishing an in-memory signature cannot fail");
        let signature = format!("v1.{}", URL_SAFE_NO_PAD.encode(&compressed));
        if signature.len() <= MAX_SIGNATURE_LENGTH {
            return Ok((signature, remaining.len()));
        }
        remaining.pop();
    }
    Err(SubtitleSignatureError::TimingTooLarge)
}

/// Select and encode the signature, returning `None` for upstream's
/// `SUBTITLE_SIGNATURE_NO_TIMING` outcome.
fn best_signature(
    container: Container,
    candidates: &[Candidate],
) -> SignatureResult<Option<SubtitleSignatureResult>> {
    let mut range_usable: Vec<UsableCandidate> = Vec::new();
    let mut event_usable: Vec<UsableCandidate> = Vec::new();
    for candidate in candidates {
        match &candidate.timing {
            CandidateTiming::Ranges(ranges) => {
                let coverage = ranges_coverage(ranges);
                if coverage <= 0.8
                    && let Some((bitmap, active_bins)) = bitmap_from_ranges(ranges)
                {
                    range_usable.push(UsableCandidate {
                        track_id: candidate.track_id,
                        mode: 0,
                        bitmap,
                        active_bins,
                    });
                }
                if coverage > 0.6 {
                    let starts: Vec<f64> = ranges.iter().map(|range| range.0).collect();
                    if let Some((bitmap, active_bins)) = bitmap_from_events(&starts) {
                        event_usable.push(UsableCandidate {
                            track_id: candidate.track_id,
                            mode: 1,
                            bitmap,
                            active_bins,
                        });
                    }
                }
            }
            CandidateTiming::Starts(starts) => {
                if let Some((bitmap, active_bins)) = bitmap_from_events(starts) {
                    event_usable.push(UsableCandidate {
                        track_id: candidate.track_id,
                        mode: 1,
                        bitmap,
                        active_bins,
                    });
                }
            }
        }
    }
    range_usable.sort_by_key(|candidate| candidate.track_id);
    event_usable.sort_by_key(|candidate| candidate.track_id);
    if range_usable.is_empty() && event_usable.is_empty() {
        return Ok(None);
    }
    let mut selected: Vec<UsableCandidate> = Vec::new();
    if !range_usable.is_empty() {
        for index in signature_candidates(&range_usable, 4) {
            selected.push(range_usable[index].clone());
        }
    }
    if !event_usable.is_empty() {
        for index in signature_candidates(&event_usable, 2) {
            selected.push(event_usable[index].clone());
        }
    }
    let (signature, included) = encode_signature(&selected)?;
    let selected = &selected[..included];
    Ok(Some(SubtitleSignatureResult {
        signature: Some(signature),
        resolution_ms: Some(RESOLUTION_MS),
        active_bins: Some(selected.iter().map(|c| c.active_bins).collect()),
        track_ids: Some(selected.iter().map(|c| c.track_id).collect()),
        track_modes: Some(
            selected
                .iter()
                .map(|c| if c.mode == 1 { "event" } else { "range" })
                .collect(),
        ),
        container: container.as_str().to_owned(),
        video_fps_milli: None,
    }))
}

fn with_video_fps(
    container: Container,
    candidates: &[Candidate],
    video_fps_milli: Option<u32>,
) -> SignatureResult<SubtitleSignatureResult> {
    let mut result = match best_signature(container, candidates)? {
        Some(result) => result,
        None => SubtitleSignatureResult {
            signature: None,
            resolution_ms: None,
            active_bins: None,
            track_ids: None,
            track_modes: None,
            container: container.as_str().to_owned(),
            video_fps_milli: None,
        },
    };
    result.video_fps_milli = video_fps_milli;
    Ok(result)
}

// ---------------------------------------------------------------------------
// Matroska (EBML) branch: Info scale, Tracks, Cues only
// ---------------------------------------------------------------------------

mod matroska {
    use super::{
        Candidate, CandidateTiming, Container, RangeSource, SignatureResult,
        SubtitleSignatureError, fps_milli_from_rate, with_video_fps,
    };
    use std::collections::HashMap;

    const EBML_ID: u64 = 0x1A45_DFA3;
    const SEGMENT_ID: u64 = 0x1853_8067;
    const SEEKHEAD_ID: u64 = 0x114D_9B74;
    const SEEK_ID: u64 = 0x4DBB;
    const SEEK_POSITION_ID: u64 = 0x53AC;
    const INFO_ID: u64 = 0x1549_A966;
    const TIMECODE_SCALE_ID: u64 = 0x2A_D7_B1;
    const TRACKS_ID: u64 = 0x1654_AE6B;
    const TRACK_ENTRY_ID: u64 = 0xAE;
    const TRACK_NUMBER_ID: u64 = 0xD7;
    const TRACK_TYPE_ID: u64 = 0x83;
    const DEFAULT_DURATION_ID: u64 = 0x23E_383;
    const CUES_ID: u64 = 0x1C53_BB6B;
    const CUE_POINT_ID: u64 = 0xBB;
    const CUE_TIME_ID: u64 = 0xB3;
    const CUE_TRACK_POSITIONS_ID: u64 = 0xB7;
    const CUE_TRACK_ID: u64 = 0xF7;
    const CUE_DURATION_ID: u64 = 0xB2;
    const CUES_SEEK_ID: u64 = CUES_ID;

    #[derive(Default)]
    struct MatroskaState {
        timecode_scale: u64,
        video_fps_milli: Option<u32>,
        subtitle_tracks: Vec<u64>,
    }

    pub(super) async fn inspect(
        source: &RangeSource,
    ) -> SignatureResult<super::SubtitleSignatureResult> {
        let mut state = MatroskaState {
            timecode_scale: 1_000_000,
            ..Default::default()
        };
        let mut cues: HashMap<u64, Vec<(f64, Option<f64>)>> = HashMap::new();
        collect_index(source, &mut state, &mut cues).await?;
        let scale_to_ms = state.timecode_scale as f64 / 1_000_000.0;
        let mut sorted_tracks = state.subtitle_tracks.clone();
        sorted_tracks.sort_unstable();
        let mut candidates = Vec::new();
        for track_id in sorted_tracks {
            let Some(entries) = cues.get(&track_id).filter(|entries| !entries.is_empty()) else {
                continue;
            };
            let mut previous = -1.0_f64;
            let mut ranges: Option<Vec<(f64, f64)>> = Some(Vec::new());
            let mut starts = Vec::new();
            let mut dropped = false;
            for &(start, duration) in entries {
                if !start.is_finite() || start < previous {
                    dropped = true;
                    break;
                }
                previous = start;
                starts.push(start * scale_to_ms);
                if let Some(current) = ranges.as_mut() {
                    match duration {
                        Some(duration) if duration > 0.0 && duration.is_finite() => {
                            current.push((start * scale_to_ms, (start + duration) * scale_to_ms));
                        }
                        _ => ranges = None,
                    }
                }
            }
            if dropped {
                continue;
            }
            let timing = match ranges {
                Some(ranges) => CandidateTiming::Ranges(ranges),
                None => CandidateTiming::Starts(starts),
            };
            candidates.push(Candidate { track_id, timing });
        }
        with_video_fps(Container::Matroska, &candidates, state.video_fps_milli)
    }

    struct ElementHead {
        id: u64,
        size: Option<u64>,
        header_len: u64,
        start: u64,
        end: u64,
    }

    fn vint_length(first: u8) -> Option<usize> {
        if first == 0 {
            return None;
        }
        Some(first.leading_zeros() as usize + 1)
    }

    fn parse_element_head(bytes: &[u8], start: u64, limit: u64) -> Option<ElementHead> {
        let id_len = vint_length(*bytes.first()?)?;
        if id_len > 4 || bytes.len() < id_len {
            return None;
        }
        let mut id: u64 = 0;
        for &byte in &bytes[..id_len] {
            id = (id << 8) | u64::from(byte);
        }
        let size_len = vint_length(*bytes.get(id_len)?)?;
        if bytes.len() < id_len + size_len {
            return None;
        }
        let mut size: u64 = 0;
        for (index, &byte) in bytes[id_len..id_len + size_len].iter().enumerate() {
            let value = if index == 0 {
                byte & (((1u16 << (8 - size_len)) - 1) as u8)
            } else {
                byte
            };
            size = (size << 8) | u64::from(value);
        }
        let all_ones = size == (1u64 << (7 * size_len)) - 1;
        let header_len = (id_len + size_len) as u64;
        let end = if all_ones {
            limit
        } else {
            start + header_len + size
        };
        Some(ElementHead {
            id,
            size: if all_ones { None } else { Some(size) },
            header_len,
            start,
            end,
        })
    }

    async fn read_head(
        source: &RangeSource,
        start: u64,
        limit: u64,
    ) -> SignatureResult<ElementHead> {
        let want_end = start
            .saturating_add(31)
            .min(limit.saturating_sub(1).max(start));
        let (bytes, _) = source.read_range(start, want_end).await?;
        parse_element_head(&bytes, start, limit).ok_or(SubtitleSignatureError::IndexIncomplete)
    }

    async fn read_payload(source: &RangeSource, head: &ElementHead) -> SignatureResult<Vec<u8>> {
        let Some(size) = head.size else {
            return Err(SubtitleSignatureError::IndexIncomplete);
        };
        if size == 0 {
            return Ok(Vec::new());
        }
        let payload_start = head.end - size;
        let (bytes, _) = source.read_range(payload_start, head.end - 1).await?;
        if bytes.len() as u64 != size {
            return Err(SubtitleSignatureError::IndexIncomplete);
        }
        Ok(bytes)
    }

    /// Walk segment children (validating a `SeekHead` `Cues` jump when present),
    /// collecting Info/Tracks/Cues. Payloads of other elements (clusters)
    /// are skipped by offset, never read.
    async fn collect_index(
        source: &RangeSource,
        state: &mut MatroskaState,
        cues: &mut HashMap<u64, Vec<(f64, Option<f64>)>>,
    ) -> SignatureResult<()> {
        let (_first, total) = source.read_range(0, 15).await?;
        let Some(total) = total else {
            return Err(SubtitleSignatureError::IndexIncomplete);
        };
        let ebml_head = read_head(source, 0, total).await?;
        if ebml_head.id != EBML_ID {
            return Err(SubtitleSignatureError::IndexIncomplete);
        }
        let mut offset = ebml_head.end;
        let mut segment_element_start: Option<u64> = None;
        let mut segment_data_start: Option<u64> = None;
        let mut segment_end = total;
        let mut cues_seek: Option<u64> = None;
        let mut have_info = false;
        let mut have_tracks = false;
        let mut have_cues = false;

        while offset < segment_end {
            let head = match read_head(source, offset, segment_end).await {
                Ok(head) => head,
                Err(SubtitleSignatureError::IndexIncomplete) => break,
                Err(error) => return Err(error),
            };
            offset = head.end;
            match head.id {
                SEGMENT_ID => {
                    segment_element_start = Some(head.start);
                    segment_data_start = Some(head.start + head.header_len);
                    segment_end = head.end.min(total);
                    // Descend: the next element read is the first child.
                    offset = head.start + head.header_len;
                }
                SEEKHEAD_ID => {
                    if let Ok(payload) = read_payload(source, &head).await
                        && let Some(pos) = seek_cues_position(&payload)
                    {
                        cues_seek = Some(pos);
                    }
                }
                INFO_ID => {
                    let payload = read_payload(source, &head).await?;
                    parse_info(&payload, state);
                    have_info = true;
                }
                TRACKS_ID => {
                    let payload = read_payload(source, &head).await?;
                    parse_tracks(&payload, state);
                    have_tracks = true;
                }
                CUES_ID => {
                    let payload = read_payload(source, &head).await?;
                    parse_cues(&payload, cues);
                    have_cues = true;
                    if have_info && have_tracks {
                        break;
                    }
                }
                _ => {}
            }
            // With a SeekHead Cues pointer, jump straight to Cues once the
            // metadata before the clusters has been collected.
            if !have_cues
                && have_info
                && have_tracks
                && let (Some(pos), Some(data_start), Some(element_start)) =
                    (cues_seek, segment_data_start, segment_element_start)
                && let Some(cue_offset) =
                    find_cues_by_seek(source, data_start, element_start, pos, segment_end).await
                && let Ok(head) = read_head(source, cue_offset, segment_end).await
                && head.id == CUES_ID
            {
                let payload = read_payload(source, &head).await?;
                parse_cues(&payload, cues);
                have_cues = true;
                break;
            }
            if have_cues && have_info && have_tracks {
                break;
            }
        }
        if !have_info && !have_tracks && !have_cues {
            return Err(SubtitleSignatureError::IndexIncomplete);
        }
        Ok(())
    }

    async fn find_cues_by_seek(
        source: &RangeSource,
        segment_data_start: u64,
        segment_element_start: u64,
        seek_position: u64,
        segment_end: u64,
    ) -> Option<u64> {
        // SeekPosition bases differ between muxers (Segment element start
        // vs data start); validate each candidate by element ID.
        for base in [segment_data_start, segment_element_start] {
            let candidate = base.checked_add(seek_position)?;
            if candidate >= segment_end {
                continue;
            }
            if let Ok(head) = read_head(source, candidate, segment_end).await
                && head.id == CUES_ID
            {
                return Some(candidate);
            }
        }
        None
    }

    fn children(payload: &[u8]) -> Vec<(u64, &[u8])> {
        let mut out = Vec::new();
        let mut offset = 0usize;
        while offset < payload.len() {
            let Some(head) =
                parse_element_head(&payload[offset..], offset as u64, payload.len() as u64)
            else {
                break;
            };
            let Some(size) = head.size else { break };
            let payload_start = (offset as u64 + head.header_len) as usize;
            let payload_end = payload_start + size as usize;
            if payload_end > payload.len() {
                break;
            }
            out.push((head.id, &payload[payload_start..payload_end]));
            offset = payload_end;
        }
        out
    }

    fn uint_value(bytes: &[u8]) -> u64 {
        bytes
            .iter()
            .fold(0u64, |acc, &byte| (acc << 8) | u64::from(byte))
    }

    fn parse_info(payload: &[u8], state: &mut MatroskaState) {
        for (id, value) in children(payload) {
            if id == TIMECODE_SCALE_ID {
                let scale = uint_value(value);
                if scale > 0 {
                    state.timecode_scale = scale;
                }
            }
        }
    }

    fn parse_tracks(payload: &[u8], state: &mut MatroskaState) {
        for (id, entry) in children(payload) {
            if id != TRACK_ENTRY_ID {
                continue;
            }
            let mut number: Option<u64> = None;
            let mut track_type: Option<u64> = None;
            let mut default_duration: Option<u64> = None;
            for (child_id, value) in children(entry) {
                match child_id {
                    TRACK_NUMBER_ID => number = Some(uint_value(value)),
                    TRACK_TYPE_ID => track_type = Some(uint_value(value)),
                    DEFAULT_DURATION_ID => default_duration = Some(uint_value(value)),
                    _ => {}
                }
            }
            match track_type {
                Some(1) if state.video_fps_milli.is_none() => {
                    if let Some(duration) = default_duration
                        && duration > 0
                    {
                        state.video_fps_milli =
                            fps_milli_from_rate(1_000_000_000.0 / duration as f64);
                    }
                }
                Some(17) => {
                    if let Some(track_id) = number
                        && track_id > 0
                        && !state.subtitle_tracks.contains(&track_id)
                    {
                        state.subtitle_tracks.push(track_id);
                    }
                }
                _ => {}
            }
        }
    }

    fn parse_cues(payload: &[u8], cues: &mut HashMap<u64, Vec<(f64, Option<f64>)>>) {
        for (id, point) in children(payload) {
            if id != CUE_POINT_ID {
                continue;
            }
            let mut cue_time: Option<u64> = None;
            let mut positions: Vec<(u64, Option<u64>)> = Vec::new();
            for (child_id, value) in children(point) {
                match child_id {
                    CUE_TIME_ID => cue_time = Some(uint_value(value)),
                    CUE_TRACK_POSITIONS_ID => {
                        let mut track: Option<u64> = None;
                        let mut duration: Option<u64> = None;
                        for (pos_id, pos_value) in children(value) {
                            match pos_id {
                                CUE_TRACK_ID => track = Some(uint_value(pos_value)),
                                CUE_DURATION_ID => duration = Some(uint_value(pos_value)),
                                _ => {}
                            }
                        }
                        if let Some(track) = track {
                            positions.push((track, duration));
                        }
                    }
                    _ => {}
                }
            }
            let Some(time) = cue_time else { continue };
            for (track, duration) in positions {
                cues.entry(track)
                    .or_default()
                    .push((time as f64, duration.map(|d| d as f64)));
            }
        }
    }

    fn seek_cues_position(payload: &[u8]) -> Option<u64> {
        for (id, seek) in children(payload) {
            if id != SEEK_ID {
                continue;
            }
            let mut seek_id: Option<u64> = None;
            let mut seek_position: Option<u64> = None;
            for (child_id, value) in children(seek) {
                match child_id {
                    0x53AB => seek_id = Some(uint_value(value)),
                    SEEK_POSITION_ID => seek_position = Some(uint_value(value)),
                    _ => {}
                }
            }
            if seek_id == Some(CUES_SEEK_ID) {
                return seek_position;
            }
        }
        None
    }
}

mod mp4 {
    use super::{
        Candidate, CandidateTiming, Container, EMERGENCY_INDEX_BYTES, MAX_MP4_TOP_LEVEL_BOXES,
        MAX_TEXT_SAMPLES, MP4_VIDEO_ENTRIES, RangeSource, SignatureResult, SubtitleSignatureError,
        fps_milli_from_rate, with_video_fps,
    };

    #[derive(Clone, Copy)]
    struct BoxRef {
        start: usize,
        end: usize,
    }

    impl BoxRef {
        fn len(self) -> usize {
            self.end.saturating_sub(self.start)
        }
        fn sized(self, size: usize) -> Option<Self> {
            if self.len() >= size { Some(self) } else { None }
        }
    }

    #[derive(Default)]
    struct Children {
        trak: Vec<BoxRef>,
        by_type: std::collections::HashMap<[u8; 4], BoxRef>,
    }

    impl Children {
        fn get(&self, typ: [u8; 4]) -> Option<BoxRef> {
            self.by_type.get(&typ).copied()
        }
    }

    fn u32be(buffer: &[u8], offset: usize) -> u32 {
        buffer.get(offset..offset + 4).map_or(0, |slice| {
            u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])
        })
    }
    fn u64be(buffer: &[u8], offset: usize) -> u64 {
        u64::from(u32be(buffer, offset)) << 32 | u64::from(u32be(buffer, offset + 4))
    }
    fn i32be(buffer: &[u8], offset: usize) -> i32 {
        u32be(buffer, offset).cast_signed()
    }
    fn i16be(buffer: &[u8], offset: usize) -> i16 {
        u16::from_be_bytes([
            buffer.get(offset).copied().unwrap_or(0),
            buffer.get(offset + 1).copied().unwrap_or(0),
        ])
        .cast_signed()
    }

    struct TopBox {
        start: u64,
        end: u64,
        size: u64,
        typ: [u8; 4],
    }

    fn mp4_box_header(buffer: &[u8], start: u64, total: u64) -> SignatureResult<TopBox> {
        if buffer.len() < 8 {
            return Err(SubtitleSignatureError::Mp4BoxHeaderIncomplete);
        }
        let mut size = u64::from(u32be(buffer, 0));
        let typ: [u8; 4] = [buffer[4], buffer[5], buffer[6], buffer[7]];
        let mut header_size: u64 = 8;
        if size == 1 {
            if buffer.len() < 16 {
                return Err(SubtitleSignatureError::Mp4ExtendedHeaderIncomplete);
            }
            size = u64be(buffer, 8);
            header_size = 16;
        } else if size == 0 {
            size = total
                .checked_sub(start)
                .ok_or(SubtitleSignatureError::Mp4SizeUnavailable)?;
        }
        if &typ == b"uuid" {
            header_size += 16;
        }
        let end = start
            .checked_add(size)
            .ok_or(SubtitleSignatureError::Mp4BoxSizeInvalid)?;
        if size < header_size || end > total {
            return Err(SubtitleSignatureError::Mp4BoxSizeInvalid);
        }
        Ok(TopBox {
            start,
            end,
            size,
            typ,
        })
    }

    fn mp4_children(buffer: &[u8], parent: BoxRef) -> SignatureResult<Children> {
        let mut children = Children::default();
        let mut offset = parent.start;
        let mut count = 0usize;
        while parent.end.saturating_sub(offset) >= 8 {
            if count >= MAX_MP4_TOP_LEVEL_BOXES {
                return Err(SubtitleSignatureError::Mp4BoxTableInvalid);
            }
            let mut size = u64::from(u32be(buffer, offset));
            let mut header_size = 8usize;
            if size == 1 {
                if parent.end - offset < 16 {
                    break;
                }
                size = u64be(buffer, offset + 8);
                header_size = 16;
            } else if size == 0 {
                size = (parent.end - offset) as u64;
            }
            if size < header_size as u64 || size > (parent.end - offset) as u64 {
                break;
            }
            let Ok(size_usize) = usize::try_from(size) else {
                break;
            };
            let type_bytes: [u8; 4] = [
                buffer.get(offset + 4).copied().unwrap_or(0),
                buffer.get(offset + 5).copied().unwrap_or(0),
                buffer.get(offset + 6).copied().unwrap_or(0),
                buffer.get(offset + 7).copied().unwrap_or(0),
            ];
            let child = BoxRef {
                start: offset + header_size,
                end: offset + size_usize,
            };
            if &type_bytes == b"trak" {
                children.trak.push(child);
            } else {
                children.by_type.entry(type_bytes).or_insert(child);
            }
            offset += size_usize;
            count += 1;
        }
        Ok(children)
    }

    struct MediaHeader {
        value: u32,
        duration: f64,
    }

    fn mp4_header(buffer: &[u8], box_ref: Option<BoxRef>) -> Option<MediaHeader> {
        let box_ref = box_ref?.sized(20)?;
        let long = buffer.get(box_ref.start).copied().unwrap_or(0) == 1;
        if long {
            box_ref.sized(32)?;
        }
        let offset = box_ref.start + if long { 20 } else { 12 };
        Some(MediaHeader {
            value: u32be(buffer, offset),
            duration: if long {
                u64be(buffer, offset + 4) as f64
            } else {
                f64::from(u32be(buffer, offset + 4))
            },
        })
    }

    /// `stts`/`ctts` run table accessor (upstream `mp4Runs`).
    struct Runs<'a> {
        buffer: &'a [u8],
        start: usize,
        count: u64,
    }

    impl<'a> Runs<'a> {
        fn new(buffer: &'a [u8], box_ref: Option<BoxRef>, versions: &[u8]) -> Self {
            let (start, count) = match box_ref.and_then(|b| b.sized(8)) {
                Some(b) if versions.contains(&buffer.get(b.start).copied().unwrap_or(0)) => {
                    let available = ((b.end - b.start - 8) / 8) as u64;
                    (
                        b.start,
                        u64::from(u32be(buffer, b.start + 4)).min(available),
                    )
                }
                _ => (0, 0),
            };
            Self {
                buffer,
                start,
                count,
            }
        }
        fn run_count(&self, run: u64) -> Option<f64> {
            if run < self.count {
                Some(f64::from(u32be(
                    self.buffer,
                    self.start + 8 + (run as usize) * 8,
                )))
            } else {
                None
            }
        }
        fn run_delta(&self, run: u64) -> Option<i64> {
            if run < self.count {
                Some(i64::from(i32be(
                    self.buffer,
                    self.start + 8 + (run as usize) * 8 + 4,
                )))
            } else {
                None
            }
        }
    }

    #[derive(Clone, Copy)]
    struct Edit {
        segment_duration: f64,
        media_time: f64,
        media_rate_integer: i16,
        media_rate_fraction: i16,
    }

    fn mp4_edits(
        buffer: &[u8],
        edts: Option<BoxRef>,
        limit: u64,
    ) -> SignatureResult<Option<Vec<Edit>>> {
        let Some(edts) = edts else { return Ok(None) };
        let children = mp4_children(buffer, edts)?;
        let Some(elst) = children.get(*b"elst").and_then(|b| b.sized(8)) else {
            return Ok(None);
        };
        let long = buffer.get(elst.start).copied().unwrap_or(0) == 1;
        let entry_size = if long { 20 } else { 12 };
        let available = ((elst.end - elst.start - 8) / entry_size) as u64;
        let count = u64::from(u32be(buffer, elst.start + 4)).min(available);
        if count > limit {
            return Err(SubtitleSignatureError::Mp4SampleTableInvalid);
        }
        let mut parsed_edits = Vec::new();
        let mut offset = elst.start + 8;
        for _ in 0..count {
            parsed_edits.push(Edit {
                segment_duration: if long {
                    u64be(buffer, offset) as f64
                } else {
                    f64::from(u32be(buffer, offset))
                },
                media_time: if long {
                    u64be(buffer, offset + 8).cast_signed() as f64
                } else {
                    f64::from(i32be(buffer, offset + 4))
                },
                media_rate_integer: i16be(buffer, offset + entry_size - 4),
                media_rate_fraction: i16be(buffer, offset + entry_size - 2),
            });
            offset += entry_size;
        }
        Ok(Some(parsed_edits))
    }

    fn mp4_edit_shift_ms(
        edits: &[Edit],
        track_timescale: f64,
        movie_timescale: f64,
    ) -> Option<f64> {
        if edits.is_empty() {
            return Some(0.0);
        }
        let mut lead_duration = 0.0_f64;
        let mut media_edit: Option<&Edit> = None;
        for edit in edits {
            if edit.media_time.to_bits() != (-1.0_f64).to_bits() || media_edit.is_some() {
                if media_edit.is_some()
                    || edit.media_rate_integer != 1
                    || edit.media_rate_fraction != 0
                {
                    return None;
                }
                media_edit = Some(edit);
            } else {
                lead_duration += edit.segment_duration;
            }
        }
        let media_edit = media_edit?;
        if !media_edit.media_time.is_finite() || media_edit.media_time < 0.0 {
            return None;
        }
        Some(
            lead_duration / movie_timescale * 1000.0
                - media_edit.media_time / track_timescale * 1000.0,
        )
    }

    #[derive(Clone, Copy)]
    struct SampleSizes {
        count: u64,
        fixed: u32,
        bits: u32,
        start: usize,
    }

    fn mp4_sample_sizes(buffer: &[u8], stbl: &Children) -> SignatureResult<SampleSizes> {
        let sizes_box = stbl.get(*b"stsz").or_else(|| stbl.get(*b"stz2"));
        let mut sizes = SampleSizes {
            count: 0,
            fixed: 0,
            bits: 0,
            start: sizes_box
                .and_then(|b| b.sized(12))
                .map_or(0, |b| b.start + 12),
        };
        let Some(box_ref) = sizes_box.and_then(|b| b.sized(12)) else {
            return Ok(sizes);
        };
        if buffer.get(box_ref.start).copied().unwrap_or(0) != 0 {
            return Ok(sizes);
        }
        let is_stsz = stbl.get(*b"stsz").is_some();
        sizes.fixed = if is_stsz {
            u32be(buffer, box_ref.start + 4)
        } else {
            0
        };
        sizes.bits = if is_stsz {
            if sizes.fixed != 0 { 0 } else { 32 }
        } else {
            u32::from(buffer.get(box_ref.start + 7).copied().unwrap_or(0))
        };
        if ![0, 4, 8, 16, 32].contains(&sizes.bits) {
            return Ok(sizes);
        }
        sizes.count = u64::from(u32be(buffer, box_ref.start + 8));
        if sizes.bits == 4 {
            sizes.count += sizes.count % 2;
        }
        let needed = (sizes.count * u64::from(sizes.bits)).div_ceil(8);
        if sizes.start as u64 + needed > box_ref.end as u64 {
            return Err(SubtitleSignatureError::Mp4SampleTableInvalid);
        }
        Ok(sizes)
    }

    fn sample_size_at(buffer: &[u8], sizes: &SampleSizes, index: u64) -> u64 {
        let index = index as usize;
        match sizes.bits {
            32 => u64::from(u32be(buffer, sizes.start + index * 4)),
            16 => u64::from(u16::from_be_bytes([
                buffer.get(sizes.start + index * 2).copied().unwrap_or(0),
                buffer
                    .get(sizes.start + index * 2 + 1)
                    .copied()
                    .unwrap_or(0),
            ])),
            8 => u64::from(buffer.get(sizes.start + index).copied().unwrap_or(0)),
            4 => u64::from(
                (buffer.get(sizes.start + (index >> 1)).copied().unwrap_or(0)
                    >> (if index % 2 == 1 { 0 } else { 4 }))
                    & 15,
            ),
            _ => u64::from(sizes.fixed),
        }
    }

    /// Upstream `mp4SamplesDuration`, including its run-walk quirks.
    fn mp4_samples_duration(stts: &Runs<'_>, count: u64, media_duration: f64) -> f64 {
        if count == 0 {
            return 0.0;
        }
        let mut run: u64 = 0;
        let mut first: u64 = 0;
        let mut run_end: Option<f64> = stts.run_count(0);
        let mut decoding_time = 0.0_f64;
        loop {
            let next = match run_end {
                Some(end) if end >= 0.0 => (first + 1).max(end as u64 + 1),
                _ => count,
            };
            let span_start = first.max(1);
            if next.min(count) > span_start {
                let span = next.min(count) - span_start;
                let delta = stts
                    .run_delta(run)
                    .map_or(f64::NAN, |d| if d < 0 { 1.0 } else { d as f64 });
                decoding_time += span as f64 * delta;
            }
            if next >= count {
                break;
            }
            first = next;
            run += 1;
            run_end = match (run_end, stts.run_count(run)) {
                (Some(acc), Some(value)) => Some(acc + value),
                _ => None,
            };
        }
        decoding_time + (media_duration - decoding_time).max(0.0)
    }

    struct TextTrack {
        id: u64,
        timescale: f64,
        duration: f64,
        edits: Vec<Edit>,
        sizes: SampleSizes,
        stts_box: Option<BoxRef>,
        ctts_box: Option<BoxRef>,
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Mirrors the upstream add(index) closure over the run-walk state"
    )]
    fn add_sample_range(
        ranges: &mut Vec<(f64, f64)>,
        previous: &mut f64,
        buffer: &[u8],
        sizes: &SampleSizes,
        index: u64,
        composition_time: f64,
        duration: Option<f64>,
        shift_ms: f64,
        timescale: f64,
    ) -> bool {
        let Some(duration) = duration else {
            return false;
        };
        if !composition_time.is_finite()
            || composition_time < *previous
            || !duration.is_finite()
            || duration < 0.0
        {
            return false;
        }
        *previous = composition_time;
        if sample_size_at(buffer, sizes, index) <= 2 || duration <= 0.0 {
            return true;
        }
        let start_ms = shift_ms + composition_time / timescale * 1000.0;
        let end_ms = start_ms + duration / timescale * 1000.0;
        if start_ms < 0.0 || end_ms <= start_ms || end_ms > super::MAX_MEDIA_MS {
            return false;
        }
        ranges.push((start_ms, end_ms));
        true
    }

    fn track_ranges(buffer: &[u8], track: &TextTrack, shift_ms: f64) -> Option<Vec<(f64, f64)>> {
        let stts = Runs::new(buffer, track.stts_box, &[0]);
        let ctts = track.ctts_box.map(|b| Runs::new(buffer, Some(b), &[0, 1]));
        let mut ranges: Vec<(f64, f64)> = Vec::new();
        let mut previous = f64::NEG_INFINITY;
        let mut stts_end: i64 = -1;
        let mut stts_run: i64 = -1;
        let mut ctts_end: i64 = -1;
        let mut ctts_run: i64 = -1;
        let mut decoding_time = 0.0_f64;
        let mut composition_time = 0.0_f64;

        for index in 0..track.sizes.count {
            if i64::try_from(index).unwrap_or(i64::MAX) > stts_end {
                stts_run += 1;
                let head = stts_end.max(0);
                let run_count = stts.run_count(stts_run.max(0) as u64)?;
                stts_end = head + run_count as i64;
            }
            if index > 0 {
                let delta = stts
                    .run_delta(stts_run.max(0) as u64)
                    .map(|d| if d < 0 { 1.0 } else { d as f64 })?;
                if !add_sample_range(
                    &mut ranges,
                    &mut previous,
                    buffer,
                    &track.sizes,
                    index - 1,
                    composition_time,
                    Some(delta),
                    shift_ms,
                    track.timescale,
                ) {
                    return None;
                }
                decoding_time += delta;
            }
            composition_time = match &ctts {
                Some(ctts) => {
                    if i64::try_from(index).unwrap_or(i64::MAX) >= ctts_end {
                        ctts_run += 1;
                        let head = ctts_end.max(0);
                        let run_count = ctts.run_count(ctts_run.max(0) as u64)?;
                        ctts_end = head + run_count as i64;
                    }
                    let offset = ctts.run_delta(ctts_run.max(0) as u64)?;
                    decoding_time + offset as f64
                }
                None => decoding_time,
            };
        }
        if track.sizes.count > 0
            && !add_sample_range(
                &mut ranges,
                &mut previous,
                buffer,
                &track.sizes,
                track.sizes.count - 1,
                composition_time,
                Some((track.duration - decoding_time).max(0.0)),
                shift_ms,
                track.timescale,
            )
        {
            return None;
        }
        Some(ranges)
    }

    struct VideoTrackInfo {
        timescale: f64,
        duration: f64,
        nb_samples: u64,
        samples_duration: f64,
    }

    fn build_text_track(
        buffer: &[u8],
        trak_boxes: &Children,
        stbl: &Children,
        track_id: u64,
        timescale: f64,
        duration: f64,
        text_entries: u64,
    ) -> SignatureResult<TextTrack> {
        let edits = mp4_edits(
            buffer,
            trak_boxes.get(*b"edts"),
            MAX_TEXT_SAMPLES - text_entries,
        )?
        .unwrap_or_default();
        let sizes = mp4_sample_sizes(buffer, stbl)?;
        Ok(TextTrack {
            id: track_id,
            timescale,
            duration,
            edits,
            sizes,
            stts_box: stbl.get(*b"stts"),
            ctts_box: stbl.get(*b"ctts"),
        })
    }

    fn collect_tracks(
        buffer: &[u8],
        moov_children: &Children,
    ) -> SignatureResult<(Option<VideoTrackInfo>, Vec<TextTrack>)> {
        let mut video_track: Option<VideoTrackInfo> = None;
        let mut text_tracks: Vec<TextTrack> = Vec::new();
        let mut text_entries: u64 = 0;
        for trak in &moov_children.trak {
            let trak_boxes = mp4_children(buffer, *trak)?;
            let mdia_children = match trak_boxes.get(*b"mdia") {
                Some(mdia) => Some(mp4_children(buffer, mdia)?),
                None => None,
            };
            let minf_children = match mdia_children.as_ref().and_then(|m| m.get(*b"minf")) {
                Some(minf) => Some(mp4_children(buffer, minf)?),
                None => None,
            };
            let stbl_children = match minf_children.as_ref().and_then(|m| m.get(*b"stbl")) {
                Some(stbl) => Some(mp4_children(buffer, stbl)?),
                None => None,
            };
            let tkhd = mp4_header(buffer, trak_boxes.get(*b"tkhd"));
            let mdhd_header = match (&stbl_children, &mdia_children) {
                (Some(_), Some(mdia)) => mp4_header(buffer, mdia.get(*b"mdhd")),
                _ => None,
            };
            let stsd = stbl_children
                .as_ref()
                .and_then(|stbl| stbl.get(*b"stsd"))
                .and_then(|b| b.sized(16));
            let (Some(tkhd), Some(mdhd_header), Some(stsd)) = (tkhd, mdhd_header, stsd) else {
                continue;
            };
            if u32be(buffer, stsd.start + 4) == 0 {
                continue;
            }
            let entry: [u8; 4] = [
                buffer.get(stsd.start + 12).copied().unwrap_or(0),
                buffer.get(stsd.start + 13).copied().unwrap_or(0),
                buffer.get(stsd.start + 14).copied().unwrap_or(0),
                buffer.get(stsd.start + 15).copied().unwrap_or(0),
            ];
            let Some(stbl) = &stbl_children else { continue };
            if video_track.is_none()
                && MP4_VIDEO_ENTRIES
                    .iter()
                    .any(|name| name.as_bytes() == entry)
            {
                let sizes = mp4_sample_sizes(buffer, stbl)?;
                let stts = Runs::new(buffer, stbl.get(*b"stts"), &[0]);
                video_track = Some(VideoTrackInfo {
                    timescale: f64::from(mdhd_header.value),
                    duration: mdhd_header.duration,
                    nb_samples: sizes.count,
                    samples_duration: mp4_samples_duration(
                        &stts,
                        sizes.count,
                        mdhd_header.duration,
                    ),
                });
            } else if &entry == b"tx3g" {
                let track = build_text_track(
                    buffer,
                    &trak_boxes,
                    stbl,
                    u64::from(tkhd.value),
                    f64::from(mdhd_header.value),
                    mdhd_header.duration,
                    text_entries,
                )?;
                text_entries += track.edits.len() as u64 + track.sizes.count;
                if text_entries > MAX_TEXT_SAMPLES {
                    return Err(SubtitleSignatureError::Mp4SampleTableInvalid);
                }
                text_tracks.push(track);
            }
        }

        Ok((video_track, text_tracks))
    }

    /// Walk top-level boxes until both `ftyp` and `moov` are located.
    async fn find_moov(source: &RangeSource) -> SignatureResult<TopBox> {
        let (mut offset, mut total): (u64, Option<u64>) = (0, None);
        let mut moov: Option<TopBox> = None;
        let mut have_ftyp = false;
        let mut box_count = 0usize;
        loop {
            if total.is_some() && offset >= total.unwrap_or(0) {
                break;
            }
            if box_count >= MAX_MP4_TOP_LEVEL_BOXES {
                return Err(SubtitleSignatureError::Mp4BoxTableInvalid);
            }
            let header_end = match total {
                None => offset + 31,
                Some(total) => (offset + 31).min(total.saturating_sub(1)),
            };
            let (fetched, fetched_total) = source.read_range(offset, header_end).await?;
            total = fetched_total;
            let Some(total) = total.filter(|total| *total > 0) else {
                return Err(SubtitleSignatureError::Mp4SizeUnavailable);
            };
            let top = mp4_box_header(&fetched, offset, total)?;
            let top_end = top.end;
            if &top.typ == b"ftyp" {
                have_ftyp = true;
            }
            if &top.typ == b"moov" && moov.is_none() {
                moov = Some(top);
                if have_ftyp {
                    break;
                }
            } else if have_ftyp && moov.is_some() {
                break;
            }
            offset = top_end;
            box_count += 1;
        }
        let Some(moov) = moov.filter(|_| have_ftyp) else {
            return Err(SubtitleSignatureError::Mp4MetadataIncomplete);
        };
        Ok(moov)
    }

    pub(super) async fn inspect(
        source: &RangeSource,
    ) -> SignatureResult<super::SubtitleSignatureResult> {
        let moov = find_moov(source).await?;
        if source.bytes_used.load(std::sync::atomic::Ordering::Relaxed) + moov.size
            > EMERGENCY_INDEX_BYTES
        {
            return Err(SubtitleSignatureError::ByteCeiling);
        }
        let (buffer, _) = source.read_range(moov.start, moov.end - 1).await?;
        if buffer.len() as u64 != moov.size {
            return Err(SubtitleSignatureError::Mp4MetadataIncomplete);
        }

        let outer = mp4_children(
            &buffer,
            BoxRef {
                start: 0,
                end: buffer.len(),
            },
        )?;
        let Some(moov_content) = outer.get(*b"moov") else {
            return Err(SubtitleSignatureError::Mp4MetadataIncomplete);
        };
        let moov_children = mp4_children(&buffer, moov_content)?;
        let Some(mvhd) = mp4_header(&buffer, moov_children.get(*b"mvhd")) else {
            return Err(SubtitleSignatureError::Mp4MetadataIncomplete);
        };
        if moov_children.get(*b"mvex").is_some() {
            return Err(SubtitleSignatureError::FragmentedMp4);
        }

        let (video_track, text_tracks) = collect_tracks(&buffer, &moov_children)?;

        let video_fps_milli = match &video_track {
            Some(track) if track.timescale > 0.0 && track.nb_samples > 0 => {
                let effective = if track.samples_duration > 0.0 {
                    track.samples_duration
                } else {
                    track.duration
                };
                if effective > 0.0 {
                    fps_milli_from_rate(track.nb_samples as f64 * track.timescale / effective)
                } else {
                    None
                }
            }
            _ => None,
        };

        let candidates: Vec<Candidate> = text_tracks
            .iter()
            .filter_map(|track| {
                if track.timescale.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                    return None;
                }
                let shift_ms =
                    mp4_edit_shift_ms(&track.edits, track.timescale, f64::from(mvhd.value))?;
                let ranges = track_ranges(&buffer, track, shift_ms)?;
                if ranges.is_empty() {
                    return None;
                }
                Some(Candidate {
                    track_id: track.id,
                    timing: CandidateTiming::Ranges(ranges),
                })
            })
            .collect();
        with_video_fps(Container::Mp4, &candidates, video_fps_milli)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn fps_milli_from_rate_bounds() {
        assert_eq!(fps_milli_from_rate(23.976), Some(23_976));
        assert_eq!(fps_milli_from_rate(29.97), Some(29_970));
        assert_eq!(fps_milli_from_rate(120.0), Some(120_000));
        assert_eq!(fps_milli_from_rate(240.0), None);
        assert_eq!(fps_milli_from_rate(1000.0), None);
        assert_eq!(fps_milli_from_rate(0.0), None);
        assert_eq!(fps_milli_from_rate(-25.0), None);
        assert_eq!(fps_milli_from_rate(f64::NAN), None);
        assert_eq!(fps_milli_from_rate(f64::INFINITY), None);
    }

    #[test]
    fn bitmaps_require_thirty_active_bins() {
        // 40 bins of activity from ranges.
        let ranges: Vec<(f64, f64)> = (0..40)
            .map(|i| (f64::from(i) * 3000.0, f64::from(i) * 3000.0 + 1000.0))
            .collect();
        let (bitmap, active) = bitmap_from_ranges(&ranges).expect("160 active bins");
        // Each 1000 ms range at a 3000 ms stride spans 4 consecutive bins.
        assert_eq!(active, 160);
        assert_eq!(
            bitmap.len(),
            ((118_000.0_f64 / 250.0 / 8.0).ceil()) as usize
        );

        // Too little activity.
        assert!(bitmap_from_ranges(&[(0.0, 1000.0)]).is_none());
        assert!(bitmap_from_events(&[0.0, 1000.0]).is_none());
        // Beyond the 24h ceiling.
        assert!(bitmap_from_events(&[86_400_001.0]).is_none());
        assert!(bitmap_from_ranges(&[(0.0, 86_400_001.0)]).is_none());
    }

    fn starts_candidate(track_id: u64, count: u32) -> Candidate {
        Candidate {
            track_id,
            timing: CandidateTiming::Starts((0..count).map(|i| f64::from(i) * 2000.0).collect()),
        }
    }

    #[test]
    fn best_signature_modes_and_no_timing() {
        // Full-coverage ranges: only the event bitmap is usable.
        let dense = Candidate {
            track_id: 7,
            timing: CandidateTiming::Ranges(
                (0..40)
                    .map(|i| (f64::from(i) * 3000.0, f64::from(i) * 3000.0 + 3000.0))
                    .collect(),
            ),
        };
        let result = best_signature(Container::Mp4, &[dense])
            .expect("ok")
            .expect("timing");
        assert_eq!(result.track_ids.as_deref(), Some([7].as_slice()));
        assert_eq!(result.track_modes.as_deref(), Some(["event"].as_slice()));
        assert!(
            result
                .signature
                .as_deref()
                .is_some_and(|s| s.starts_with("v1."))
        );

        // Sparse ranges: range mode only (coverage <= 0.8, starts too sparse).
        let sparse = Candidate {
            track_id: 3,
            timing: CandidateTiming::Ranges(
                (0..40)
                    .map(|i| (f64::from(i) * 3000.0, f64::from(i) * 3000.0 + 1000.0))
                    .collect(),
            ),
        };
        let result = best_signature(Container::Matroska, &[sparse])
            .expect("ok")
            .expect("timing");
        assert_eq!(result.track_modes.as_deref(), Some(["range"].as_slice()));

        // No usable timing at all.
        let none = best_signature(Container::Mp4, &[starts_candidate(1, 2)]).expect("ok");
        assert!(none.is_none());
    }

    #[test]
    fn encode_signature_pops_until_it_fits() {
        // Incompressible bitmaps force the length cap to drop candidates.
        let mut state = 0x1234_5678u32;
        let mut next_byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        };
        let mut make = |track_id: u64| UsableCandidate {
            track_id,
            mode: 0,
            bitmap: (0..3000).map(|_| next_byte()).collect(),
            active_bins: 100,
        };
        let selected = vec![make(1), make(2), make(3)];
        let (signature, included) = encode_signature(&selected).expect("fits after popping");
        assert!(included < 3, "included count {included} must show popping");
        assert_eq!(included, 1);
        assert!(signature.len() <= MAX_SIGNATURE_LENGTH);
        // Decode and check the embedded candidate count byte by byte:
        // it must be < 3 because three random 3 KB bitmaps cannot all fit.
        let body = URL_SAFE_NO_PAD
            .decode(signature.trim_start_matches("v1."))
            .expect("b64");
        let mut decoder = flate2::read::DeflateDecoder::new(&body[..]);
        let mut raw = Vec::new();
        decoder.read_to_end(&mut raw).expect("inflate");
        assert!(raw[0] < 3, "count byte {} must show popping", raw[0]);
    }

    #[test]
    fn content_range_parsing() {
        let parsed = parse_content_range("bytes 100-199/1234").expect("parsed");
        assert_eq!(parsed.start, 100);
        assert_eq!(parsed.end, 199);
        assert_eq!(parsed.total, Some(1234));
        let parsed = parse_content_range("bytes 0-0/*").expect("parsed");
        assert_eq!(parsed.total, None);
        assert!(parse_content_range("items 0-1/2").is_none());
        assert!(parse_content_range("").is_none());
    }

    #[test]
    fn response_range_validation() {
        let range = |start: u64, end: u64, total: Option<u64>| ContentRange { start, end, total };
        // Exact span.
        assert!(validate_response_range(&range(100, 199, Some(1234)), 100, 199).is_ok());
        // Clipped at EOF: end below the request but at total - 1.
        assert!(validate_response_range(&range(100, 1233, Some(1234)), 100, 9999).is_ok());
        // Unknown total.
        assert!(validate_response_range(&range(0, 0, None), 0, 0).is_ok());
        // Start mismatch.
        assert!(validate_response_range(&range(99, 199, Some(1234)), 100, 199).is_err());
        // End beyond the requested span.
        assert!(validate_response_range(&range(100, 200, Some(1234)), 100, 199).is_err());
        // End at or beyond the known total.
        assert!(validate_response_range(&range(100, 1234, Some(1234)), 100, 9999).is_err());
        // Inverted span.
        assert!(validate_response_range(&range(200, 100, Some(1234)), 200, 300).is_err());
    }

    // -- minimal EBML file builders -------------------------------------------

    fn ebml_element(id: u64, payload: &[u8]) -> Vec<u8> {
        let id_bytes = id.to_be_bytes();
        let first_nonzero = id_bytes.iter().position(|&b| b != 0).unwrap_or(7);
        let mut out = id_bytes[first_nonzero..].to_vec();
        out.extend_from_slice(&ebml_size(payload.len() as u64));
        out.extend_from_slice(payload);
        out
    }

    fn ebml_size(size: u64) -> Vec<u8> {
        for len in 1..=8usize {
            let marker = 1u64 << (8 * len - len);
            let max = marker - 1;
            if size < max {
                let value = marker | size;
                return value.to_be_bytes()[(8 - len)..].to_vec();
            }
        }
        unreachable!("size too large for test builder")
    }

    fn ebml_uint(id: u64, value: u64) -> Vec<u8> {
        let bytes = value.to_be_bytes();
        let first = bytes.iter().position(|&b| b != 0).unwrap_or(7);
        ebml_element(id, &bytes[first..])
    }

    fn segment(children: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0x1853_8067u32.to_be_bytes());
        out.push(0xFF); // unknown size
        out.extend_from_slice(children);
        out
    }

    fn matroska_payloads() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let info = ebml_uint(0x2A_D7_B1, 1_000_000);
        let mut tracks_payload = Vec::new();
        for (number, track_type, default_duration) in
            [(1u64, 1u64, Some(41_666_666u64)), (2, 17, None)]
        {
            let mut entry = ebml_uint(0xD7, number);
            entry.extend(ebml_uint(0x83, track_type));
            if let Some(duration) = default_duration {
                entry.extend(ebml_uint(0x23E_383, duration));
            }
            tracks_payload.extend(ebml_element(0xAE, &entry));
        }
        let mut cues_payload = Vec::new();
        for i in 0..40u64 {
            let mut positions = ebml_uint(0xF7, 2);
            positions.extend(ebml_uint(0xB2, 1000));
            let mut point = ebml_uint(0xB3, i * 3000);
            point.extend(ebml_element(0xB7, &positions));
            cues_payload.extend(ebml_element(0xBB, &point));
        }
        (info, tracks_payload, cues_payload)
    }

    #[tokio::test]
    async fn matroska_signature_from_cues() {
        let (info, tracks_payload, cues_payload) = matroska_payloads();
        let mut segment_children = ebml_element(0x1549_A966, &info);
        segment_children.extend(ebml_element(0x1654_AE6B, &tracks_payload));
        segment_children.extend(ebml_element(0x1C53_BB6B, &cues_payload));

        let mut file = Vec::new();
        file.extend(ebml_element(0x1A45_DFA3, &[]));
        file.extend(segment(&segment_children));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sample.mkv");
        std::fs::write(&path, &file).expect("write fixture");
        let url = Url::from_file_path(&path)
            .expect("tempfile path")
            .to_string();
        let result = subtitle_signature(&url, "").await.expect("signature");
        assert_eq!(result.container, "matroska");
        assert_eq!(result.video_fps_milli, Some(24_000));
        assert_eq!(result.track_ids.as_deref(), Some([2].as_slice()));
        assert_eq!(result.track_modes.as_deref(), Some(["range"].as_slice()));
        assert!(
            result
                .signature
                .as_deref()
                .is_some_and(|s| s.starts_with("v1."))
        );
    }

    fn size8(value: u64) -> Vec<u8> {
        let mut out = vec![0x01];
        out.extend_from_slice(&value.to_be_bytes()[1..]);
        out
    }

    #[tokio::test]
    async fn matroska_eight_byte_sizes() {
        let (info, tracks_payload, cues_payload) = matroska_payloads();
        let mut children = ebml_element(0x1549_A966, &info);
        children.extend(ebml_element(0x1654_AE6B, &tracks_payload));
        // Cues with a known 8-byte size.
        children.extend_from_slice(&0x1C53_BB6Bu32.to_be_bytes());
        children.extend(size8(cues_payload.len() as u64));
        children.extend(&cues_payload);

        let mut file = ebml_element(0x1A45_DFA3, &[]);
        file.extend_from_slice(&0x1853_8067u32.to_be_bytes());
        // Segment with an unknown 8-byte size (all value bits set).
        file.extend([0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        file.extend(&children);

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("eight.mkv");
        std::fs::write(&path, &file).expect("write fixture");
        let url = Url::from_file_path(&path)
            .expect("tempfile path")
            .to_string();
        let result = subtitle_signature(&url, "").await.expect("signature");
        assert_eq!(result.container, "matroska");
        assert_eq!(result.video_fps_milli, Some(24_000));
        assert_eq!(result.track_ids.as_deref(), Some([2].as_slice()));
        assert_eq!(result.track_modes.as_deref(), Some(["range"].as_slice()));
    }

    #[tokio::test]
    async fn matroska_seekhead_jumps_over_clusters_to_cues() {
        let (info, tracks_payload, cues_payload) = matroska_payloads();
        let info_elem = ebml_element(0x1549_A966, &info);
        let tracks_elem = ebml_element(0x1654_AE6B, &tracks_payload);
        let cues_elem = ebml_element(0x1C53_BB6B, &cues_payload);
        // Cluster header claiming a 4000-byte payload with only 16 bytes
        // present: a sequential scan derails here, the seek jump must not.
        let mut junk = vec![0x1F, 0x43, 0xB6, 0x75, 0x4F, 0xA0];
        junk.extend([0xAB; 16]);
        let build_seekhead = |pos: u64| {
            let mut seek = ebml_element(0x53AB, &0x1C53_BB6Bu32.to_be_bytes());
            seek.extend(ebml_element(0x53AC, &pos.to_be_bytes()));
            ebml_element(0x114D_9B74, &ebml_element(0x4DBB, &seek))
        };
        let seekhead_len = build_seekhead(0).len();
        // Segment header from segment() is 5 bytes (ID + 1-byte size), and
        // SeekPosition is relative to the Segment element start.
        let cues_pos = 5 + seekhead_len + info_elem.len() + tracks_elem.len() + junk.len();
        let seekhead = build_seekhead(cues_pos as u64);
        assert_eq!(seekhead.len(), seekhead_len);

        let mut children = seekhead;
        children.extend(&info_elem);
        children.extend(&tracks_elem);
        children.extend(&junk);
        children.extend(&cues_elem);

        let mut file = ebml_element(0x1A45_DFA3, &[]);
        file.extend(segment(&children));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("seek.mkv");
        std::fs::write(&path, &file).expect("write fixture");
        let url = Url::from_file_path(&path)
            .expect("tempfile path")
            .to_string();
        let result = subtitle_signature(&url, "").await.expect("signature");
        assert_eq!(result.container, "matroska");
        assert_eq!(result.video_fps_milli, Some(24_000));
        assert_eq!(result.track_ids.as_deref(), Some([2].as_slice()));
        assert_eq!(result.track_modes.as_deref(), Some(["range"].as_slice()));
        assert!(
            result
                .signature
                .as_deref()
                .is_some_and(|s| s.starts_with("v1."))
        );
    }

    // -- minimal MP4 builders ---------------------------------------------------

    fn mp4_box(typ: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
        out.extend_from_slice(&typ);
        out.extend_from_slice(payload);
        out
    }

    fn header_box(timescale: u32, duration: u32) -> Vec<u8> {
        // Version-0 header layout: version/flags + creation + modification
        // (12 bytes), then timescale at +12 and duration at +16.
        let mut payload = vec![0u8; 20];
        payload[12..16].copy_from_slice(&timescale.to_be_bytes());
        payload[16..20].copy_from_slice(&duration.to_be_bytes());
        payload
    }

    fn tkhd_box(track_id: u32) -> Vec<u8> {
        let mut payload = vec![0u8; 24];
        payload[12..16].copy_from_slice(&track_id.to_be_bytes());
        mp4_box(*b"tkhd", &payload)
    }

    fn stsd_box(entry: [u8; 4]) -> Vec<u8> {
        let mut payload = vec![0u8; 8];
        payload[4..8].copy_from_slice(&1u32.to_be_bytes());
        payload.extend_from_slice(&12u32.to_be_bytes());
        payload.extend_from_slice(&entry);
        mp4_box(*b"stsd", &payload)
    }

    fn stts_box(runs: &[(u32, i32)]) -> Vec<u8> {
        let mut payload = vec![0u8; 8];
        payload[4..8].copy_from_slice(&(runs.len() as u32).to_be_bytes());
        for (count, delta) in runs {
            payload.extend_from_slice(&count.to_be_bytes());
            payload.extend_from_slice(&delta.to_be_bytes());
        }
        mp4_box(*b"stts", &payload)
    }

    fn stsz_box(sizes: &[u32]) -> Vec<u8> {
        let mut payload = vec![0u8; 12];
        payload[8..12].copy_from_slice(&(sizes.len() as u32).to_be_bytes());
        for size in sizes {
            payload.extend_from_slice(&size.to_be_bytes());
        }
        mp4_box(*b"stsz", &payload)
    }

    fn trak_box(
        track_id: u32,
        timescale: u32,
        duration: u32,
        entry: [u8; 4],
        stts: &[(u32, i32)],
        sample_sizes: &[u32],
    ) -> Vec<u8> {
        let mut stbl = stsd_box(entry);
        stbl.extend(stts_box(stts));
        stbl.extend(stsz_box(sample_sizes));
        let mut minf = mp4_box(*b"minf", &mp4_box(*b"stbl", &stbl));
        let mut mdhd_payload = vec![0u8; 20];
        mdhd_payload[12..16].copy_from_slice(&timescale.to_be_bytes());
        mdhd_payload[16..20].copy_from_slice(&duration.to_be_bytes());
        let mut mdia = mp4_box(*b"mdhd", &mdhd_payload);
        mdia.extend(std::mem::take(&mut minf));
        let mdia = mp4_box(*b"mdia", &mdia);
        let mut trak = tkhd_box(track_id);
        trak.extend(mdia);
        mp4_box(*b"trak", &trak)
    }

    #[tokio::test]
    async fn mp4_signature_from_tx3g_samples() {
        let mut file = mp4_box(*b"ftyp", b"isom\0\0\0\0isomiso2");
        let mut moov = mp4_box(*b"mvhd", &header_box(1000, 120_000));
        // Video track: 48 samples, timescale 24000, delta 1001 (~23.976 fps).
        moov.extend(trak_box(
            1,
            24_000,
            48_048,
            *b"avc1",
            &[(48, 1001)],
            &[100u32; 48],
        ));
        // Text track: 40 samples of 10 bytes every 3000 ms (timescale 1000).
        moov.extend(trak_box(
            3,
            1000,
            120_000,
            *b"tx3g",
            &[(40, 3000)],
            &[10u32; 40],
        ));
        file.extend(mp4_box(*b"moov", &moov));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sample.mp4");
        std::fs::write(&path, &file).expect("write fixture");
        let url = Url::from_file_path(&path)
            .expect("tempfile path")
            .to_string();
        let result = subtitle_signature(&url, "").await.expect("signature");
        assert_eq!(result.container, "mp4");
        assert_eq!(result.video_fps_milli, Some(23_976));
        assert_eq!(result.track_ids.as_deref(), Some([3].as_slice()));
        assert_eq!(result.track_modes.as_deref(), Some(["event"].as_slice()));
    }

    #[tokio::test]
    async fn mp4_tx3g_with_v1_edit_list() {
        let mut file = mp4_box(*b"ftyp", b"isom\0\0\0\0isomiso2");
        let mut moov = mp4_box(*b"mvhd", &header_box(1000, 120_000));
        moov.extend(trak_box(
            1,
            24_000,
            48_048,
            *b"avc1",
            &[(48, 1001)],
            &[100u32; 48],
        ));
        // Version-1 edit list: an empty edit (media_time = -1) shifting the
        // media edit by (2000 - 1000) ms at timescale 1000.
        let mut elst = vec![1u8, 0, 0, 0];
        elst.extend(2u32.to_be_bytes());
        elst.extend(2000u64.to_be_bytes());
        elst.extend(u64::MAX.to_be_bytes());
        elst.extend(1i16.to_be_bytes());
        elst.extend(0i16.to_be_bytes());
        elst.extend(5000u64.to_be_bytes());
        elst.extend(1000u64.to_be_bytes());
        elst.extend(1i16.to_be_bytes());
        elst.extend(0i16.to_be_bytes());
        let edts = mp4_box(*b"edts", &mp4_box(*b"elst", &elst));

        let mut stbl = stsd_box(*b"tx3g");
        stbl.extend(stts_box(&[(40, 3000)]));
        stbl.extend(stsz_box(&[10u32; 40]));
        let minf = mp4_box(*b"minf", &mp4_box(*b"stbl", &stbl));
        let mut mdhd_payload = vec![0u8; 20];
        mdhd_payload[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mdhd_payload[16..20].copy_from_slice(&120_000u32.to_be_bytes());
        let mut mdia_inner = mp4_box(*b"mdhd", &mdhd_payload);
        mdia_inner.extend(minf);
        let mut trak = tkhd_box(3);
        trak.extend(edts);
        trak.extend(mp4_box(*b"mdia", &mdia_inner));
        moov.extend(mp4_box(*b"trak", &trak));
        file.extend(mp4_box(*b"moov", &moov));

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("edits.mp4");
        std::fs::write(&path, &file).expect("write fixture");
        let url = Url::from_file_path(&path)
            .expect("tempfile path")
            .to_string();
        let result = subtitle_signature(&url, "").await.expect("signature");
        assert_eq!(result.container, "mp4");
        assert_eq!(result.video_fps_milli, Some(23_976));
        assert_eq!(result.track_ids.as_deref(), Some([3].as_slice()));
        assert!(
            result
                .signature
                .as_deref()
                .is_some_and(|s| s.starts_with("v1.")),
            "v1 empty edit must not drop the text track"
        );
    }

    #[tokio::test]
    async fn invalid_urls_are_rejected() {
        for url in ["", "ftp://example.com/a.mkv", "magnet:?xt=urn:btih:abc"] {
            let error = subtitle_signature(url, "").await.expect_err("rejected");
            assert!(
                matches!(error, SubtitleSignatureError::InvalidRequest),
                "url {url:?} gave {error:?}"
            );
            assert_eq!(error.to_string(), "videoUrl is required");
        }
    }
}
