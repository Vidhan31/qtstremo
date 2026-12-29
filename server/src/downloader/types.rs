//! Wire types, persistent records, and progress events for the download manager.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

/// Maximum JSON request body size accepted by `POST /{ipc_key}/downloader/add`
/// (matches upstream server.js 4.25.2).
pub const MAX_ADD_BODY_BYTES: usize = 3 * 1024 * 1024;

/// Maximum asset body size fetched from a remote URL (10 MiB, matching upstream).
pub const MAX_ASSET_BYTES: usize = 10 * 1024 * 1024;

/// Regex validating asset keys (`^[a-z0-9][a-z0-9_-]{0,63}$`).
pub static ASSET_KEY_REGEX: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^[a-z0-9][a-z0-9_-]{0,63}$").expect("valid asset key regex")
});

/// Download status wire representation matching `stremio-core` 0.72.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadWireStatus {
    /// Actively transferring or queued to run.
    Running,
    /// Paused by user, suspend, or shutdown.
    Paused,
    /// Media file is complete, verified, and published.
    Finished,
    /// Transfer failed with an error message.
    Error,
}

/// Asset status wire representation matching `stremio-core` 0.72.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadAssetWireStatus {
    /// Asset has not finished downloading or persisting yet.
    Pending,
    /// Asset is saved and servable from `/downloader/asset`.
    Finished,
    /// Asset fetch or validation failed.
    Error,
}

/// Internal reason explaining why a job is queued, paused, or unavailable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueueReason {
    /// No special condition.
    #[default]
    None,
    /// Waiting for an active playback session on the same torrent to finish.
    WaitingForPlayback,
    /// Waiting for a global concurrency slot.
    WaitingForSlot,
    /// Waiting for another episode in the same torrent pack to finish.
    WaitingForPackTurn,
    /// Explicitly paused by the user.
    PausedByUser,
    /// Checkpointed because the system is entering sleep/suspend.
    PausedForSleep,
    /// Checkpointed during application shutdown.
    PausedForShutdown,
    /// Destination drive or volume is currently unavailable.
    DriveUnavailable,
    /// Finished file is missing on disk.
    FileMissing,
    /// Removal is deferred while offline playback holds the file open.
    RemovalDeferred,
}

/// Wire payload accepted by `POST /{ipc_key}/downloader/add`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddDownloadPayload {
    /// Primary transfer URL (HTTP(S), torrent loopback, proxy loopback, etc.).
    pub url: String,
    /// Optional opaque Stremio Core package object.
    #[serde(default)]
    pub package: Option<Value>,
    /// Optional list of inline or URL assets to save alongside the media.
    #[serde(default)]
    pub assets: Option<Vec<AddAssetPayload>>,
    /// Optional legacy player URL.
    #[serde(default)]
    pub player_url: Option<String>,
}

/// Single asset entry in [`AddDownloadPayload`].
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddAssetPayload {
    /// Unique asset key matching `^[a-z0-9][a-z0-9_-]{0,63}$`.
    pub key: String,
    /// Optional remote HTTP(S) URL.
    #[serde(default)]
    pub url: Option<String>,
    /// Optional inline JSON content (e.g. `meta` snapshot).
    #[serde(default)]
    pub content: Option<Value>,
    /// Optional subtitle language code.
    #[serde(default)]
    pub lang: Option<String>,
    /// Optional subtitle label.
    #[serde(default)]
    pub label: Option<String>,
    /// Optional subtitle ID.
    #[serde(default)]
    pub id: Option<String>,
}

/// Asset descriptor returned on wire download records (inline content omitted).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAssetWire {
    /// Asset key.
    pub key: String,
    /// Current asset status.
    pub status: DownloadAssetWireStatus,
    /// Original remote URL, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Subtitle language, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Subtitle label, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Subtitle ID, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Persisted byte size once finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// MIME content type once known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

/// Wire download record compatible with `stremio-core` 0.72.0 and server.js 4.25.2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadWire {
    /// Unique opaque download ID.
    pub id: String,
    /// Transfer URL as recorded for compatibility.
    pub url: String,
    /// Lowercase status string (`running`, `paused`, `finished`, `error`).
    pub status: DownloadWireStatus,
    /// Completion percent (`0.0..=100.0`).
    pub progress: f64,
    /// Expected total size in bytes (`0` when unknown).
    pub total: u64,
    /// Downloaded bytes persisted so far.
    pub downloaded: u64,
    /// Current transfer speed in bytes per second.
    pub speed: u64,
    /// Error message when `status == error`.
    pub error: Option<String>,
    /// Original display filename.
    pub file_name: Option<String>,
    /// Optional friendly name matching upstream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional legacy player URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_url: Option<String>,
    /// Creation timestamp in Unix milliseconds.
    pub created_at: i64,
    /// Preserved Core package object, when supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<Value>,
    /// Asset descriptors (inline `content` stripped).
    pub assets: Vec<DownloadAssetWire>,
}

/// Source kind resolved once on admission and persisted for safe restarts.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ResolvedSource {
    /// Direct HTTP(S) file with optional validated request headers (HTTPS only).
    Http {
        /// Target URL (secrets never logged).
        url: String,
        /// Optional validated request headers for HTTPS origins.
        #[serde(default)]
        headers: Vec<(String, String)>,
        /// Strong `ETag` validator returned by server for safe Range resumes.
        #[serde(default)]
        etag: Option<String>,
        /// Last-Modified validator fallback when no strong `ETag` exists.
        #[serde(default)]
        last_modified: Option<String>,
    },
    /// `BitTorrent` file resolved to an exact `(info_hash, file_idx)`.
    Torrent {
        /// Lowercase 40-char hex info hash.
        info_hash: String,
        /// Requested index string (`"-1"` or decimal index) before resolution.
        requested_idx: String,
        /// Resolved concrete file index once metadata was acquired.
        #[serde(default)]
        resolved_file_idx: Option<usize>,
        /// Optional file filters recovered from `package.stream`.
        #[serde(default)]
        filters: Vec<String>,
        /// Tracker announce URLs recovered from `package.stream` or query.
        #[serde(default)]
        trackers: Vec<String>,
    },
    /// Unsupported or unrecoverable source rejected on admission/restart.
    Unsupported {
        /// Safe user-facing reason.
        reason: String,
    },
}

/// Persistent asset entry stored in `index.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAsset {
    /// Validated asset key.
    pub key: String,
    /// Asset status.
    pub status: DownloadAssetWireStatus,
    /// Optional remote URL.
    #[serde(default)]
    pub url: Option<String>,
    /// Whether this asset was originally supplied inline.
    #[serde(default)]
    pub inline: bool,
    /// Optional subtitle language.
    #[serde(default)]
    pub lang: Option<String>,
    /// Optional subtitle label.
    #[serde(default)]
    pub label: Option<String>,
    /// Optional subtitle ID.
    #[serde(default)]
    pub id: Option<String>,
    /// Persisted byte size.
    #[serde(default)]
    pub size: Option<u64>,
    /// Detected MIME type.
    #[serde(default)]
    pub content_type: Option<String>,
    /// Content hash if stored in profile-scoped shared asset storage.
    #[serde(default)]
    pub shared_hash: Option<String>,
    /// Last asset error message, if any.
    #[serde(default)]
    pub error: Option<String>,
}

impl StoredAsset {
    /// Converts to the wire descriptor (without inline content or internal errors).
    pub fn to_wire(&self) -> DownloadAssetWire {
        DownloadAssetWire {
            key: self.key.clone(),
            status: self.status,
            url: self.url.clone(),
            lang: self.lang.clone(),
            label: self.label.clone(),
            id: self.id.clone(),
            size: self.size,
            content_type: self.content_type.clone(),
        }
    }
}

/// Volume identity snapshot used to detect missing or replaced removable drives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeIdentity {
    /// Unix device ID (`st_dev`) or Windows volume identifier string.
    pub device_id: String,
}

/// Persistent record for one managed download.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredDownload {
    /// Unique opaque ID (used for disk filenames and API queries).
    pub id: String,
    /// Original URL (kept for compatibility; never logged).
    pub url: String,
    /// Resolved durable transfer source.
    pub source: ResolvedSource,
    /// Wire status.
    pub status: DownloadWireStatus,
    /// Internal scheduling/pause/availability reason.
    #[serde(default)]
    pub queue_reason: QueueReason,
    /// Completion percent (`0.0..=100.0`).
    pub progress: f64,
    /// Expected total bytes (`0` if unknown).
    pub total: u64,
    /// Bytes persisted on disk so far.
    pub downloaded: u64,
    /// Transient transfer speed in bytes/sec (reset to `0` on persist load).
    #[serde(skip)]
    pub speed: u64,
    /// Error message when `status == Error`.
    #[serde(default)]
    pub error: Option<String>,
    /// Original display filename (never used as a filesystem path).
    #[serde(default)]
    pub file_name: Option<String>,
    /// Optional friendly name.
    #[serde(default)]
    pub name: Option<String>,
    /// Optional legacy player URL.
    #[serde(default)]
    pub player_url: Option<String>,
    /// Creation timestamp in Unix milliseconds.
    pub created_at: i64,
    /// MIME content type of the finished media file.
    #[serde(default)]
    pub content_type: Option<String>,
    /// Owner profile ID extracted from `package.owner.profileId`, if present.
    #[serde(default)]
    pub owner_profile_id: Option<String>,
    /// Preserved Core package JSON.
    #[serde(default)]
    pub package: Option<Value>,
    /// Associated assets.
    #[serde(default)]
    pub assets: Vec<StoredAsset>,
    /// Confirmed tracks probed from the exact finished file via `ffprobe`.
    #[serde(default)]
    pub probed_tracks: Option<enginefs::engine::ProbedTracks>,
    /// Volume identity captured when the download was created.
    #[serde(default)]
    pub volume_id: Option<VolumeIdentity>,
    /// Whether this download is marked for deferred removal once playback closes.
    #[serde(default)]
    pub pending_removal: bool,
    /// Whether the finished media file is currently known to exist on disk.
    #[serde(default)]
    pub media_published: bool,
    /// Episode sort key `(season, episode)` extracted from package for pack scheduling.
    #[serde(default)]
    pub episode_order: Option<(u32, u32)>,
}

impl StoredDownload {
    /// Converts this record to the Core-compatible wire format.
    pub fn to_wire(&self) -> DownloadWire {
        DownloadWire {
            id: self.id.clone(),
            url: self.url.clone(),
            status: self.status,
            progress: self.progress,
            total: self.total,
            downloaded: self.downloaded,
            speed: self.speed,
            error: self.error.clone(),
            file_name: self.file_name.clone(),
            name: self.name.clone(),
            player_url: self.player_url.clone(),
            created_at: self.created_at,
            package: self.package.clone(),
            assets: self.assets.iter().map(StoredAsset::to_wire).collect(),
        }
    }

    /// Converts this record to extended native metadata (omitting secret URLs/headers).
    pub fn to_details(&self) -> DownloadNativeDetails {
        let mut offline_subtitle_languages: Vec<String> = self
            .assets
            .iter()
            .filter(|a| {
                a.key.starts_with("subtitles-") && a.status == DownloadAssetWireStatus::Finished
            })
            .filter_map(|a| a.lang.clone())
            .collect();
        if let Some(tracks) = &self.probed_tracks {
            for track in &tracks.subtitles {
                if let Some(lang) = &track.language {
                    offline_subtitle_languages.push(lang.clone());
                }
            }
        }
        offline_subtitle_languages.sort();
        offline_subtitle_languages.dedup();

        let failed_assets = self
            .assets
            .iter()
            .filter(|a| a.status == DownloadAssetWireStatus::Error)
            .count();

        let audio_languages: Vec<String> = self
            .probed_tracks
            .as_ref()
            .map(|tracks| {
                let mut langs: Vec<String> = tracks
                    .audio
                    .iter()
                    .filter_map(|t| t.language.clone())
                    .collect();
                langs.sort();
                langs.dedup();
                langs
            })
            .unwrap_or_default();

        DownloadNativeDetails {
            id: self.id.clone(),
            status: self.status,
            queue_reason: self.queue_reason,
            progress: self.progress,
            total: self.total,
            downloaded: self.downloaded,
            speed: self.speed,
            error: self.error.clone(),
            file_available: self.media_published
                && !matches!(
                    self.queue_reason,
                    QueueReason::FileMissing | QueueReason::DriveUnavailable
                ),
            drive_available: self.queue_reason != QueueReason::DriveUnavailable,
            failed_asset_count: failed_assets,
            tracks_probed: self.probed_tracks.is_some(),
            audio_languages,
            offline_subtitle_languages,
            probed_tracks: self.probed_tracks.clone(),
        }
    }
}

/// Extended native metadata exposed to `client-core` without leaking secrets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadNativeDetails {
    /// Download ID.
    pub id: String,
    /// Wire status.
    pub status: DownloadWireStatus,
    /// Internal scheduling/pause/drive reason.
    pub queue_reason: QueueReason,
    /// Completion percent (`0.0..=100.0`).
    pub progress: f64,
    /// Expected total bytes.
    pub total: u64,
    /// Downloaded bytes.
    pub downloaded: u64,
    /// Current speed bytes/sec.
    pub speed: u64,
    /// Error message when failed.
    pub error: Option<String>,
    /// Whether the finished media file is available on a mounted volume.
    pub file_available: bool,
    /// Whether the backing volume is currently available.
    pub drive_available: bool,
    /// Number of assets in `error` state (eligible for retry).
    pub failed_asset_count: usize,
    /// Whether `ffprobe` successfully probed this finished file.
    pub tracks_probed: bool,
    /// Confirmed audio language tags inside the saved file.
    pub audio_languages: Vec<String>,
    /// Combined confirmed offline subtitle language tags (embedded + sidecar).
    pub offline_subtitle_languages: Vec<String>,
    /// Raw probed tracks when available.
    pub probed_tracks: Option<enginefs::engine::ProbedTracks>,
}

/// Disk usage and volume health summary for the persistent downloads directory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsDiskUsage {
    /// Total bytes occupied by published and partial media files.
    pub media_bytes: u64,
    /// Total bytes occupied by saved assets (deduplicated).
    pub asset_bytes: u64,
    /// Total bytes reserved by in-flight downloads.
    pub reserved_bytes: u64,
    /// Available free space on the downloads volume (`None` if unmounted/unknown).
    pub available_bytes: Option<u64>,
    /// Whether the downloads directory is currently writable and mounted.
    pub drive_available: bool,
    /// Number of downloads currently occupying space.
    pub download_count: usize,
}

/// Storage and cache-reuse estimate for adding a stream.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEstimate {
    /// Total expected media bytes (`0` if unknown).
    pub total_bytes: u64,
    /// Verified bytes already present in the local torrent cache.
    pub cached_bytes: u64,
    /// Remaining media bytes that would be fetched from the network.
    pub remaining_network_bytes: u64,
    /// Additional permanent destination space required (full independent copy).
    pub required_destination_bytes: u64,
    /// Free space currently available on the destination volume.
    pub available_bytes: Option<u64>,
    /// Whether sufficient space appears available.
    pub has_enough_space: bool,
}

/// Lightweight real-time update pushed to embedded clients over a broadcast channel.
#[derive(Clone, Debug, PartialEq)]
pub enum DownloadManagerEvent {
    /// Fast incremental byte/speed update (does NOT require a Core `getAll` refresh).
    Progress {
        /// Download ID.
        id: String,
        /// Owner profile ID if any.
        owner_profile_id: Option<String>,
        /// Percent complete (`0.0..=100.0`).
        progress: f64,
        /// Bytes persisted on disk.
        downloaded: u64,
        /// Expected total bytes (`0` if unknown).
        total: u64,
        /// Transfer speed in bytes/sec.
        speed: u64,
        /// Current internal queue reason.
        queue_reason: QueueReason,
    },
    /// Membership, status, asset, or track change requiring a Core refresh.
    StateChanged {
        /// Affected download ID.
        id: String,
        /// Current wire status (`None` if removed).
        status: Option<DownloadWireStatus>,
        /// Current queue reason.
        queue_reason: QueueReason,
        /// Whether the job was removed.
        removed: bool,
    },
}

/// Versioned on-disk index schema.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsIndexFile {
    /// Schema version (`1`).
    pub version: u32,
    /// Stable map of download ID -> record (insertion/creation ordered for deterministic output).
    pub items: std::collections::BTreeMap<String, StoredDownload>,
    /// Profile-scoped shared immutable assets: key = `"<profile_scope>:<sha256>"`.
    #[serde(default)]
    pub shared_assets: std::collections::BTreeMap<String, SharedAssetEntry>,
}

/// Reference-counted entry for a deduplicated immutable asset.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedAssetEntry {
    /// Relative filename under `shared-assets/`.
    pub file_name: String,
    /// Byte size on disk.
    pub size: u64,
    /// MIME content type.
    pub content_type: String,
    /// Number of download records referencing this shared asset.
    pub ref_count: usize,
}

impl Default for DownloadsIndexFile {
    fn default() -> Self {
        Self {
            version: 1,
            items: std::collections::BTreeMap::new(),
            shared_assets: std::collections::BTreeMap::new(),
        }
    }
}

/// Computes `progress` in `0.0..=100.0` with finite bounds (`0.0` for unknown total).
#[must_use]
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "percentage ratio in 0..=100 fits comfortably in f64"
)]
pub fn compute_progress(downloaded: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((downloaded.min(total) as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
}

/// Validates an asset key against upstream's `^[a-z0-9][a-z0-9_-]{0,63}$`.
#[must_use]
pub fn is_valid_asset_key(key: &str) -> bool {
    ASSET_KEY_REGEX.is_match(key)
}

/// Validates a download ID (strictly ASCII alphanumeric, `-`, `_`, bounded length).
#[must_use]
pub fn is_valid_download_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validates `POST add` payload and returns a descriptive 400 error on failure.
///
/// # Errors
///
/// Returns an error message when the URL is empty, `package` is not an object,
/// or any asset has an invalid/duplicate key or does not specify exactly one of `url` / `content`.
pub fn validate_add_payload(payload: &AddDownloadPayload) -> Result<(), String> {
    if payload.url.trim().is_empty() {
        return Err("url is required".to_owned());
    }
    if let Some(pkg) = &payload.package {
        if !pkg.is_object() {
            return Err("package must be an object".to_owned());
        }
        if let Some(owner) = pkg.get("owner")
            && !owner.is_null()
        {
            let Some(obj) = owner.as_object() else {
                return Err("package.owner must be an object".to_owned());
            };
            let profile_ok = obj
                .get("profileId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            let account_ok = obj
                .get("accountId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            if !profile_ok || !account_ok {
                return Err(
                    "package.owner must contain non-empty profileId and accountId".to_owned(),
                );
            }
        }
    }
    if let Some(assets) = &payload.assets {
        let mut seen = std::collections::HashSet::with_capacity(assets.len());
        for asset in assets {
            if !is_valid_asset_key(&asset.key) {
                return Err(format!("invalid asset key: {}", asset.key));
            }
            if !seen.insert(asset.key.as_str()) {
                return Err(format!("duplicate asset key: {}", asset.key));
            }
            match (&asset.url, &asset.content) {
                (Some(url), None) => {
                    let Ok(parsed) = url::Url::parse(url) else {
                        return Err(format!("asset {} has invalid url", asset.key));
                    };
                    if !matches!(parsed.scheme(), "http" | "https") {
                        return Err(format!("asset {} url must use http or https", asset.key));
                    }
                }
                (None, Some(_)) => {}
                _ => {
                    return Err(format!(
                        "asset {} must provide exactly one of url or content",
                        asset.key
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Computes a safe content-type fallback for media filenames.
#[must_use]
pub fn guess_media_content_type(file_name: Option<&str>) -> &'static str {
    let Some(name) = file_name else {
        return "application/octet-stream";
    };
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("m4v") {
        "video/mp4"
    } else if ext.eq_ignore_ascii_case("mkv") {
        "video/x-matroska"
    } else if ext.eq_ignore_ascii_case("webm") {
        "video/webm"
    } else if ext.eq_ignore_ascii_case("mov") {
        "video/quicktime"
    } else if ext.eq_ignore_ascii_case("avi") {
        "video/x-msvideo"
    } else if ext.eq_ignore_ascii_case("ts") {
        "video/mp2t"
    } else if ext.eq_ignore_ascii_case("wmv") {
        "video/x-ms-wmv"
    } else if ext.eq_ignore_ascii_case("mp3") {
        "audio/mpeg"
    } else if ext.eq_ignore_ascii_case("m4a") {
        "audio/mp4"
    } else if ext.eq_ignore_ascii_case("flac") {
        "audio/flac"
    } else if ext.eq_ignore_ascii_case("ogg") {
        "audio/ogg"
    } else if ext.eq_ignore_ascii_case("opus") {
        "audio/opus"
    } else if ext.eq_ignore_ascii_case("wav") {
        "audio/wav"
    } else if ext.eq_ignore_ascii_case("srt") {
        "application/x-subrip"
    } else if ext.eq_ignore_ascii_case("vtt") {
        "text/vtt"
    } else if ext.eq_ignore_ascii_case("ass") || ext.eq_ignore_ascii_case("ssa") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}

/// Restricts an asset MIME type to a safe non-executable allowlist for its asset kind.
#[must_use]
pub fn sanitize_asset_content_type(key: &str, raw_content_type: &str) -> &'static str {
    let essence = raw_content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(key, "poster" | "background" | "logo" | "thumbnail") {
        match essence.as_str() {
            "image/png" => "image/png",
            "image/jpeg" | "image/jpg" => "image/jpeg",
            "image/gif" => "image/gif",
            "image/webp" => "image/webp",
            "image/bmp" => "image/bmp",
            "image/avif" => "image/avif",
            _ => "application/octet-stream",
        }
    } else if key == "meta" {
        match essence.as_str() {
            "application/json" => "application/json",
            _ => "application/octet-stream",
        }
    } else if key.starts_with("subtitles-") {
        match essence.as_str() {
            "text/vtt" => "text/vtt",
            "application/x-subrip" => "application/x-subrip",
            "application/ttml+xml" => "application/ttml+xml",
            "text/x-ssa" => "text/x-ssa",
            "text/x-ass" => "text/x-ass",
            _ => "text/plain; charset=utf-8",
        }
    } else {
        "application/octet-stream"
    }
}

/// Computes a safe MIME type for an asset given response header, key, and filename/url.
#[must_use]
pub fn guess_asset_content_type(
    response_content_type: Option<&str>,
    key: &str,
    url: Option<&str>,
) -> String {
    if let Some(ct) = response_content_type
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return sanitize_asset_content_type(key, ct).to_owned();
    }
    if key == "meta" {
        return "application/json".to_owned();
    }
    if let Some(raw_url) = url
        && let Ok(parsed) = url::Url::parse(raw_url)
    {
        let guess = mime_guess::from_path(parsed.path()).first_or_octet_stream();
        if guess != mime_guess::mime::APPLICATION_OCTET_STREAM {
            return sanitize_asset_content_type(key, guess.essence_str()).to_owned();
        }
    }
    if key.starts_with("subtitles-") {
        "application/x-subrip".to_owned()
    } else {
        "application/octet-stream".to_owned()
    }
}
