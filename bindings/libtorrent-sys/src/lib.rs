//! Comprehensive FFI bindings to `libtorrent-rasterbar` via `cxx`.
//!
//! This crate provides safe Rust bindings to the full `libtorrent` C++ library API.

#![allow(
    missing_docs,
    missing_debug_implementations,
    clippy::multiple_unsafe_ops_per_block,
    clippy::missing_errors_doc,
    clippy::fn_params_excessive_bools,
    clippy::undocumented_unsafe_blocks,
    clippy::needless_pass_by_value,
    clippy::semicolon_if_nothing_returned,
    clippy::missing_safety_doc,
    clippy::uninlined_format_args,
    clippy::must_use_candidate,
    reason = "Generated cxx FFI bridge and C++ wrapper re-exports"
)]

#[cxx::bridge(namespace = "libtorrent_wrapper")]
mod ffi {
    // ============================================================================
    // STRUCTS - Data types shared between Rust and C++
    // ============================================================================

    /// Session configuration settings
    #[derive(Debug, Clone, Default)]
    struct SessionSettings {
        /// Listen interfaces (e.g., "0.0.0.0:6881,[::]:6881")
        listen_interfaces: String,
        /// Outgoing interfaces (comma-separated IP addresses or device names)
        outgoing_interfaces: String,
        /// User agent string
        user_agent: String,
        /// Enable DHT
        enable_dht: bool,
        /// Enable Peer Exchange (`PeX`)
        enable_pex: bool,
        /// Enable LSD (Local Service Discovery)
        enable_lsd: bool,
        /// Enable `UPnP`
        enable_upnp: bool,
        /// Enable NAT-PMP
        enable_natpmp: bool,
        /// Maximum connections total
        max_connections: i32,
        /// Maximum connections per torrent
        max_connections_per_torrent: i32,
        /// Download rate limit in bytes/sec (0 = unlimited)
        download_rate_limit: i32,
        /// Upload rate limit in bytes/sec (0 = unlimited)
        upload_rate_limit: i32,
        /// Active downloads limit
        active_downloads: i32,
        /// Active seeds limit
        active_seeds: i32,
        /// Active limit (downloads + seeds)
        active_limit: i32,
        /// Encryption mode: 0=allow, 1=require, 2=disable
        encryption_mode: i32,
        /// Enable anonymous mode
        anonymous_mode: bool,
        /// Allow multiple peer connections from the same IP address
        allow_multiple_connections_per_ip: bool,
        /// First local outgoing port (0 = OS chooses)
        outgoing_port: i32,
        /// Number of outgoing ports in the local bind range
        num_outgoing_ports: i32,
        /// Proxy host (empty = no proxy)
        proxy_host: String,
        /// Proxy port
        proxy_port: i32,
        /// Proxy type (0=none, 1=socks4, 2=socks5, `3=socks5_pw`, 4=http, `5=http_pw`)
        proxy_type: i32,
        /// Proxy username
        proxy_username: String,
        /// Proxy password
        proxy_password: String,
        /// Resolve hostnames through the proxy when supported
        proxy_hostnames: bool,
        /// Proxy `BitTorrent` peer payload connections
        proxy_peer_connections: bool,
        /// Proxy tracker connections
        proxy_tracker_connections: bool,
        /// Send target hostname in HTTP CONNECT requests
        proxy_send_host_in_connect: bool,
        /// Validate HTTPS tracker certificates
        validate_https_trackers: bool,
        /// Apply SSRF mitigation to tracker and web seed requests
        ssrf_mitigation: bool,
        /// Announce to all trackers in a tier
        announce_to_all_trackers: bool,
        /// Announce to all tiers
        announce_to_all_tiers: bool,
    }

    /// Torrent addition parameters
    #[derive(Debug, Clone, Default)]
    struct AddTorrentParams {
        /// Magnet URI or empty
        magnet_uri: String,
        /// Torrent file data or empty
        torrent_data: Vec<u8>,
        /// Bencoded fastresume data or empty
        resume_data: Vec<u8>,
        /// Save path on disk
        save_path: String,
        /// Torrent name override
        name: String,
        /// Initial trackers to add
        trackers: Vec<String>,
        /// Start paused
        paused: bool,
        /// Auto-managed
        auto_managed: bool,
        /// Upload limit bytes/sec (0 = unlimited)
        upload_limit: i32,
        /// Download limit bytes/sec (0 = unlimited)
        download_limit: i32,
        /// Sequential download mode
        sequential_download: bool,
        /// Info hash (v1)
        info_hash: String,
        /// Info hash (v2)
        info_hash_v2: String,
    }

    /// Sparse piece-priority update submitted as one libtorrent operation.
    #[derive(Debug, Clone, Copy)]
    struct PiecePriority {
        piece: i32,
        priority: i32,
    }

    /// Torrent status information
    #[derive(Debug, Clone)]
    struct TorrentStatus {
        /// Info hash as hex string (v1)
        info_hash: String,
        /// Info hash v2 (empty if not v2)
        info_hash_v2: String,
        /// Torrent name
        name: String,
        /// Save path on disk
        save_path: String,
        /// State (`0=checking_files`, `1=downloading_metadata`, 2=downloading, 3=finished, 4=seeding, 5=unused, `6=checking_resume_data`)
        state: i32,
        /// Total size in bytes
        total_size: i64,
        /// Total done (downloaded and verified)
        total_done: i64,
        /// Total downloaded (including failed)
        total_downloaded: i64,
        /// Total uploaded
        total_uploaded: i64,
        /// Total wanted (selected files)
        total_wanted: i64,
        /// Total wanted done
        total_wanted_done: i64,
        /// Download rate in bytes/sec
        download_rate: i32,
        /// Upload rate in bytes/sec
        upload_rate: i32,
        /// Download payload rate
        download_payload_rate: i32,
        /// Upload payload rate
        upload_payload_rate: i32,
        /// Number of connected peers
        num_peers: i32,
        /// Number of connected seeds
        num_seeds: i32,
        /// Number of peers in swarm (incomplete)
        num_incomplete: i32,
        /// Number of seeds in swarm (complete)
        num_complete: i32,
        /// Progress from 0.0 to 1.0
        progress: f32,
        /// Progress parts per million
        progress_ppm: i32,
        /// Is paused
        is_paused: bool,
        /// Is auto-managed
        is_auto_managed: bool,
        /// Is finished
        is_finished: bool,
        /// Is seeding
        is_seeding: bool,
        /// Has metadata
        has_metadata: bool,
        /// Sequential download enabled
        sequential_download: bool,
        /// Current tracker
        current_tracker: String,
        /// Next announce time in seconds
        next_announce_seconds: i32,
        /// Number of pieces
        num_pieces: i32,
        /// Piece length in bytes
        piece_length: i32,
        /// Added time (unix timestamp)
        added_time: i64,
        /// Completed time (unix timestamp, 0 if not complete)
        completed_time: i64,
        /// Last seen complete (unix timestamp)
        last_seen_complete: i64,
        /// Queue position (-1 if not queued)
        queue_position: i32,
        /// Error string (empty if no error)
        error: String,
    }

    /// File information
    #[derive(Debug, Clone)]
    struct FileInfo {
        /// File index
        index: i32,
        /// File path (relative to `save_path`)
        path: String,
        /// Absolute path
        absolute_path: String,
        /// File size in bytes
        size: i64,
        /// Downloaded bytes
        downloaded: i64,
        /// Priority (0=skip, 1=low, 4=normal, 7=high)
        priority: i32,
        /// Progress 0.0 to 1.0
        progress: f32,
        /// First piece index
        first_piece: i32,
        /// Last piece index
        last_piece: i32,
        /// File offset in the torrent (global byte offset)
        offset: i64,
    }

    /// Peer information
    #[derive(Debug, Clone)]
    struct PeerInfo {
        /// IP address
        ip: String,
        /// Port
        port: u16,
        /// Client name
        client: String,
        /// Download rate from this peer
        download_rate: i32,
        /// Upload rate to this peer
        upload_rate: i32,
        /// Total downloaded from this peer
        total_download: i64,
        /// Total uploaded to this peer
        total_upload: i64,
        /// Progress 0.0 to 1.0
        progress: f32,
        /// Is seed
        is_seed: bool,
        /// Is connecting
        is_connecting: bool,
        /// Is handshake
        is_handshake: bool,
        /// Connection type (0=bt, `1=web_seed`, `2=http_seed`)
        connection_type: i32,
        /// Country code (2 chars)
        country: String,
    }

    /// Tracker info
    #[derive(Debug, Clone)]
    struct TrackerInfo {
        /// Tracker URL
        url: String,
        /// Tier
        tier: i32,
        /// Status (0=disabled, 1=enabled)
        status: i32,
        /// Last error
        message: String,
        /// Number of peers from tracker
        num_peers: i32,
        /// Scrape incomplete
        scrape_incomplete: i32,
        /// Scrape complete
        scrape_complete: i32,
        /// Next announce in seconds
        next_announce_seconds: i32,
    }

    /// Tracker URL with an explicit tier for bulk replacement.
    #[derive(Debug, Clone)]
    struct TrackerEntry {
        /// Tracker URL
        url: String,
        /// Tier (0 = highest priority)
        tier: i32,
    }

    /// Alert info. `Debug` is hand-written below `pub use ffi::*`:
    /// `piece_data` carries raw piece bytes and must never render.
    #[derive(Clone)]
    struct AlertInfo {
        /// Alert type (numeric)
        alert_type: i32,
        /// Alert category
        category: i32,
        /// What triggered it (usually `info_hash`)
        what: String,
        /// Human-readable message
        message: String,
        /// Timestamp
        timestamp: i64,
        /// Associated `info_hash` (if any)
        info_hash: String,
        /// Piece index (for `piece_finished_alert` and `read_piece_alert`, -1 otherwise)
        piece_index: i32,
        /// Piece data (for `read_piece_alert` only, empty otherwise)
        piece_data: Vec<u8>,
    }

    /// DHT stats
    #[derive(Debug, Clone)]
    struct DhtStats {
        /// Nodes in routing table
        dht_nodes: i32,
        /// Global nodes estimate
        dht_node_cache: i32,
        /// Total DHT torrents tracked
        dht_torrents: i32,
        /// Total peers stored
        total_peers: i32,
    }

    /// Session stats
    #[derive(Debug, Clone)]
    struct SessionStats {
        /// Total download rate
        download_rate: i32,
        /// Total upload rate
        upload_rate: i32,
        /// Total payload download
        total_download: i64,
        /// Total payload upload
        total_upload: i64,
        /// Number of torrents
        num_torrents: i32,
        /// Number of peers
        num_peers: i32,
        /// DHT enabled
        dht_enabled: bool,
        /// DHT nodes
        dht_nodes: i32,
    }

    #[derive(Debug, Clone)]
    struct MemoryStorageTorrentStats {
        info_hash: String,
        bytes: u64,
        pieces: u64,
    }

    #[derive(Debug, Clone)]
    struct MemoryStorageStats {
        total_bytes: u64,
        total_pieces: u64,
        total_read_bytes: u64,
        total_write_bytes: u64,
        torrents: Vec<MemoryStorageTorrentStats>,
    }

    // ============================================================================
    // EXTERN C++ - Functions implemented in C++
    // ============================================================================

    unsafe extern "C++" {
        include!("libtorrent-sys/cpp/wrapper.h");

        // Opaque types
        type Session;
        type TorrentHandle;

        // ------------------------------------------------------------------------
        // Session lifecycle
        // ------------------------------------------------------------------------
        fn create_session(settings: &SessionSettings) -> Result<UniquePtr<Session>>;
        /// Create session with normal filesystem-backed storage.
        fn create_session_disk_backed(settings: &SessionSettings) -> Result<UniquePtr<Session>>;
        /// Create session with memory-only storage (no disk writes when `cache_size=0`)
        fn create_session_memory_only(settings: &SessionSettings) -> Result<UniquePtr<Session>>;
        fn session_abort(session: Pin<&mut Session>);
        fn session_pause(session: Pin<&mut Session>);
        fn session_resume(session: Pin<&mut Session>);
        fn session_is_paused(session: &Session) -> bool;
        fn session_listen_port(session: &Session) -> u16;

        // ------------------------------------------------------------------------
        // Session settings
        // ------------------------------------------------------------------------
        fn session_apply_settings(
            session: Pin<&mut Session>,
            settings: &SessionSettings,
        ) -> Result<()>;
        fn session_get_download_rate_limit(session: &Session) -> i32;
        fn session_get_upload_rate_limit(session: &Session) -> i32;
        fn session_set_download_rate_limit(session: Pin<&mut Session>, limit: i32);
        fn session_set_upload_rate_limit(session: Pin<&mut Session>, limit: i32);

        // ------------------------------------------------------------------------
        // Add/Remove torrents
        // ------------------------------------------------------------------------
        fn session_add_torrent(
            session: Pin<&mut Session>,
            params: &AddTorrentParams,
        ) -> Result<UniquePtr<TorrentHandle>>;
        fn session_add_magnet(
            session: Pin<&mut Session>,
            magnet_uri: &str,
            save_path: &str,
        ) -> Result<UniquePtr<TorrentHandle>>;
        fn session_remove_torrent(
            session: Pin<&mut Session>,
            handle: &TorrentHandle,
            delete_files: bool,
        ) -> Result<()>;

        // ------------------------------------------------------------------------
        // Torrent queries
        // ------------------------------------------------------------------------
        fn session_get_torrents(session: &Session) -> Vec<TorrentStatus>;
        fn session_find_torrent(
            session: &Session,
            info_hash: &str,
        ) -> Result<UniquePtr<TorrentHandle>>;
        fn session_get_torrent_status(session: &Session, info_hash: &str) -> Result<TorrentStatus>;

        // ------------------------------------------------------------------------
        // Session stats
        // ------------------------------------------------------------------------
        fn session_get_stats(session: &Session) -> SessionStats;
        fn session_get_dht_stats(session: &Session) -> DhtStats;

        // ------------------------------------------------------------------------
        // DHT
        // ------------------------------------------------------------------------
        fn session_is_dht_running(session: &Session) -> bool;
        fn session_add_dht_node(session: Pin<&mut Session>, host: &str, port: i32) -> Result<()>;
        fn session_dht_get_peers(session: Pin<&mut Session>, info_hash: &str) -> Result<()>;

        // ------------------------------------------------------------------------
        // Alerts
        // ------------------------------------------------------------------------
        fn session_pop_alerts(session: Pin<&mut Session>) -> Vec<AlertInfo>;
        fn session_wait_for_alert(session: &Session, timeout_ms: i32) -> bool;
        fn session_set_alert_mask(session: Pin<&mut Session>, mask: u32);

        // ------------------------------------------------------------------------
        // State persistence
        // ------------------------------------------------------------------------
        fn session_save_state(session: &Session) -> Vec<u8>;
        fn session_load_state(session: Pin<&mut Session>, state: &[u8]) -> Result<()>;
        fn session_save_dht_state(session: &Session) -> Vec<u8>;
        fn session_load_dht_state(session: Pin<&mut Session>, state: &[u8]) -> Result<()>;

        // ------------------------------------------------------------------------
        // TorrentHandle - Basic info
        // ------------------------------------------------------------------------
        fn handle_is_valid(handle: &TorrentHandle) -> bool;
        fn handle_clone(handle: &TorrentHandle) -> UniquePtr<TorrentHandle>;
        fn handle_get_info_hash(handle: &TorrentHandle) -> String;
        fn handle_get_info_hash_v2(handle: &TorrentHandle) -> String;
        fn handle_has_v1_info_hash(handle: &TorrentHandle) -> bool;
        fn handle_get_name(handle: &TorrentHandle) -> String;
        fn handle_get_status(handle: &TorrentHandle) -> TorrentStatus;

        // ------------------------------------------------------------------------
        // TorrentHandle - Control
        // ------------------------------------------------------------------------
        fn handle_pause(handle: Pin<&mut TorrentHandle>);
        fn handle_resume(handle: Pin<&mut TorrentHandle>);
        fn handle_set_upload_limit(handle: Pin<&mut TorrentHandle>, limit: i32);
        fn handle_set_download_limit(handle: Pin<&mut TorrentHandle>, limit: i32);
        fn handle_get_upload_limit(handle: &TorrentHandle) -> i32;
        fn handle_get_download_limit(handle: &TorrentHandle) -> i32;
        fn handle_force_recheck(handle: Pin<&mut TorrentHandle>);
        fn handle_force_reannounce(handle: Pin<&mut TorrentHandle>);
        fn handle_force_reannounce_with_flags(
            handle: Pin<&mut TorrentHandle>,
            high_priority: bool,
            ignore_min_interval: bool,
        );
        fn handle_force_dht_announce(handle: Pin<&mut TorrentHandle>);
        fn handle_flush_cache(handle: Pin<&mut TorrentHandle>);

        // ------------------------------------------------------------------------
        // TorrentHandle - Sequential/Streaming
        // ------------------------------------------------------------------------
        fn handle_set_sequential_download(handle: Pin<&mut TorrentHandle>, enable: bool);
        fn handle_is_sequential_download(handle: &TorrentHandle) -> bool;
        fn handle_set_piece_deadline(handle: Pin<&mut TorrentHandle>, piece: i32, deadline_ms: i32);
        fn handle_set_piece_deadline_with_alert(
            handle: Pin<&mut TorrentHandle>,
            piece: i32,
            deadline_ms: i32,
            alert_when_available: bool,
        );
        fn handle_reset_piece_deadline(handle: Pin<&mut TorrentHandle>, piece: i32);
        fn handle_clear_piece_deadlines(handle: Pin<&mut TorrentHandle>);

        // ------------------------------------------------------------------------
        // TorrentHandle - Files
        // ------------------------------------------------------------------------
        fn handle_get_files(handle: &TorrentHandle) -> Vec<FileInfo>;
        fn handle_get_file_priorities(handle: &TorrentHandle) -> Vec<i32>;
        fn handle_set_file_priority(handle: Pin<&mut TorrentHandle>, index: i32, priority: i32);
        fn handle_set_file_priorities(handle: Pin<&mut TorrentHandle>, priorities: &[i32]);
        fn handle_rename_file(
            handle: Pin<&mut TorrentHandle>,
            index: i32,
            new_name: &str,
        ) -> Result<()>;
        fn handle_move_storage(handle: Pin<&mut TorrentHandle>, new_path: &str) -> Result<()>;

        // ------------------------------------------------------------------------
        // TorrentHandle - Pieces
        // ------------------------------------------------------------------------
        fn handle_num_pieces(handle: &TorrentHandle) -> i32;
        fn handle_piece_length(handle: &TorrentHandle) -> i32;
        fn handle_have_piece(handle: &TorrentHandle, piece: i32) -> bool;
        fn handle_get_piece_presence(handle: &TorrentHandle, first: i32, last: i32) -> Vec<u8>;
        fn handle_get_piece_availability(handle: &TorrentHandle) -> Vec<i32>;
        fn handle_set_piece_priority(handle: Pin<&mut TorrentHandle>, piece: i32, priority: i32);
        fn handle_set_piece_priorities(
            handle: Pin<&mut TorrentHandle>,
            priorities: &[PiecePriority],
        );
        fn handle_get_piece_priorities(handle: &TorrentHandle) -> Vec<i32>;
        fn handle_read_piece(handle: Pin<&mut TorrentHandle>, piece: i32) -> Result<()>; // Async via alert

        // ------------------------------------------------------------------------
        // TorrentHandle - Peers
        // ------------------------------------------------------------------------
        fn handle_get_peers(handle: &TorrentHandle) -> Vec<PeerInfo>;
        fn handle_connect_peer(handle: Pin<&mut TorrentHandle>, ip: &str, port: u16) -> Result<()>;

        // ------------------------------------------------------------------------
        // TorrentHandle - Trackers
        // ------------------------------------------------------------------------
        fn handle_get_trackers(handle: &TorrentHandle) -> Vec<TrackerInfo>;
        fn handle_add_tracker(handle: Pin<&mut TorrentHandle>, url: &str, tier: i32);
        fn handle_remove_tracker(handle: Pin<&mut TorrentHandle>, url: &str);
        fn handle_replace_trackers(handle: Pin<&mut TorrentHandle>, urls: &[String]);
        fn handle_replace_trackers_with_tiers(
            handle: Pin<&mut TorrentHandle>,
            trackers: &[TrackerEntry],
        );

        // ------------------------------------------------------------------------
        // TorrentHandle - Save/Resume
        // ------------------------------------------------------------------------
        fn handle_save_resume_data(handle: Pin<&mut TorrentHandle>) -> Result<()>; // Async via alert
        fn handle_need_save_resume_data(handle: &TorrentHandle) -> bool;

        // ------------------------------------------------------------------------
        // Utilities
        // ------------------------------------------------------------------------
        fn parse_magnet_uri(uri: &str) -> Result<AddTorrentParams>;
        fn handle_get_metadata(handle: &TorrentHandle) -> Vec<u8>;
        fn handle_get_resume_data(handle: &TorrentHandle) -> Vec<u8>;
        fn make_magnet_uri(handle: &TorrentHandle) -> String;
        fn libtorrent_version() -> String;

        fn get_piece_finished_alert_type() -> i32;
        fn get_read_piece_alert_type() -> i32;
        fn get_metadata_received_alert_type() -> i32;
        fn get_hash_failed_alert_type() -> i32;
        fn get_file_prio_alert_type() -> i32;
        fn get_torrent_paused_alert_type() -> i32;
        fn get_torrent_resumed_alert_type() -> i32;
        fn get_file_error_alert_type() -> i32;
        fn get_performance_alert_type() -> i32;

        /// Token of a session's memory-storage instance (0 for disk-backed
        /// sessions). Scopes the memory_* functions below to one session.
        fn session_memory_token(session: &Session) -> u64;
        fn handle_memory_session_token(handle: &TorrentHandle) -> u64;

        /// Read piece data directly from memory storage, bypassing libtorrent's
        /// internal `read_piece()` which fails with custom disk interfaces.
        /// Scoped to the session identified by `token` (0 returns empty).
        /// Split into size + copy: Rust preallocates the buffer once and
        /// C++ memcpy's into it (a `rust::Vec` has no `resize()`, so the old
        /// single-call shape forced a per-byte `push_back` loop under the
        /// global storage mutex).
        fn memory_piece_size_direct(token: u64, info_hash: &str, piece: i32) -> i32;
        fn memory_copy_piece_direct(token: u64, info_hash: &str, piece: i32, out: &mut [u8])
        -> i32;
        fn memory_label_last_unlabeled_storage(token: u64, info_hash: &str);
        fn memory_clear_torrent(token: u64, info_hash: &str);
        fn memory_storage_stats() -> MemoryStorageStats;
    }
}

pub use ffi::*;

/// Reads a complete piece directly from memory storage (see the ffi
/// declarations for scoping rules). Returns an empty vec when the piece
/// is absent or incomplete. The buffer is preallocated at the exact
/// piece size from the size query and truncated to the copied count, so
/// a piece cleared/rewritten between the two calls can never leak
/// zero-filled bytes as if they were piece data.
#[must_use]
/// Error returned by the hand-written libtorrent wrappers.
///
/// Wraps the `cxx` exception message so the public API does not leak
/// `cxx::Exception`; `Display` forwards the native message verbatim.
#[derive(Debug, Clone)]
pub struct LibtorrentError {
    message: String,
}

impl std::fmt::Display for LibtorrentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LibtorrentError {}

impl From<cxx::Exception> for LibtorrentError {
    fn from(error: cxx::Exception) -> Self {
        Self {
            message: error.to_string(),
        }
    }
}

/// Result type for the libtorrent wrappers.
pub type Result<T> = std::result::Result<T, LibtorrentError>;

pub fn memory_read_piece_direct(token: u64, info_hash: &str, piece: i32) -> Vec<u8> {
    let Ok(size) = usize::try_from(ffi::memory_piece_size_direct(token, info_hash, piece)) else {
        return Vec::new();
    };
    if size == 0 {
        return Vec::new();
    }
    let mut out = vec![0_u8; size];
    let Ok(copied) = usize::try_from(ffi::memory_copy_piece_direct(
        token, info_hash, piece, &mut out,
    )) else {
        return Vec::new();
    };
    out.truncate(copied.min(out.len()));
    out
}

/// `piece_data` renders as its length only: one `{:?}` of an alert must
/// never dump raw torrent bytes into a log.
impl std::fmt::Debug for AlertInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlertInfo")
            .field("alert_type", &self.alert_type)
            .field("category", &self.category)
            .field("what", &self.what)
            .field("message", &self.message)
            .field("timestamp", &self.timestamp)
            .field("info_hash", &self.info_hash)
            .field("piece_index", &self.piece_index)
            .field("piece_data_len", &self.piece_data.len())
            .finish()
    }
}

// ============================================================================
// HIGH-LEVEL RUST WRAPPERS
// ============================================================================

/// High-level wrapper around the FFI session
pub struct LibtorrentSession {
    inner: cxx::UniquePtr<ffi::Session>,
    /// Token of this session's memory-storage instance (0 = disk-backed).
    /// Scopes direct memory reads/labels/clears to this session.
    memory_token: u64,
}

impl std::fmt::Debug for LibtorrentSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibtorrentSession").finish_non_exhaustive()
    }
}

// SAFETY: LibtorrentSession uniquely owns the C++ session via its
// UniquePtr; libtorrent's session serializes its internal state, and
// the &self methods exposed here only read or forward to that
// synchronized C++ object, so sharing across threads is sound.
unsafe impl Send for LibtorrentSession {}
// SAFETY: same justification as the Send impl above.
unsafe impl Sync for LibtorrentSession {}

impl LibtorrentSession {
    /// Create a new libtorrent session with the given settings
    pub fn new(settings: SessionSettings) -> Result<Self> {
        let inner = ffi::create_session(&settings)?;
        let memory_token = ffi::session_memory_token(&inner);
        Ok(Self {
            inner,
            memory_token,
        })
    }

    /// Create a new session with memory-only storage (no disk writes)
    /// Use this when `cache_size` = 0 to avoid any disk I/O
    pub fn new_memory_only(settings: SessionSettings) -> Result<Self> {
        let inner = ffi::create_session_memory_only(&settings)?;
        let memory_token = ffi::session_memory_token(&inner);
        Ok(Self {
            inner,
            memory_token,
        })
    }

    /// Create a new session with normal filesystem-backed storage.
    pub fn new_disk_backed(settings: SessionSettings) -> Result<Self> {
        let inner = ffi::create_session_disk_backed(&settings)?;
        let memory_token = ffi::session_memory_token(&inner);
        Ok(Self {
            inner,
            memory_token,
        })
    }

    /// Token of this session's memory-storage instance (0 = disk-backed).
    /// Pass to `memory_read_piece_direct` / label / clear free functions so
    /// they only touch this session's storage.
    pub fn memory_session_token(&self) -> u64 {
        self.memory_token
    }

    /// Add a torrent using full params
    pub fn add_torrent(&mut self, params: &AddTorrentParams) -> Result<LibtorrentHandle> {
        let handle = ffi::session_add_torrent(self.inner.pin_mut(), params)?;
        Ok(LibtorrentHandle { inner: handle })
    }

    /// Add a torrent from a magnet URI
    pub fn add_magnet(&mut self, magnet_uri: &str, save_path: &str) -> Result<LibtorrentHandle> {
        let handle = ffi::session_add_magnet(self.inner.pin_mut(), magnet_uri, save_path)?;
        Ok(LibtorrentHandle { inner: handle })
    }

    /// Remove a torrent
    pub fn remove_torrent(&mut self, handle: &LibtorrentHandle, delete_files: bool) -> Result<()> {
        ffi::session_remove_torrent(self.inner.pin_mut(), &handle.inner, delete_files)
            .map_err(LibtorrentError::from)
    }

    /// Get all torrents
    pub fn get_torrents(&self) -> Vec<TorrentStatus> {
        ffi::session_get_torrents(&self.inner)
    }

    /// Find a torrent by info hash
    pub fn find_torrent(&self, info_hash: &str) -> Result<LibtorrentHandle> {
        let handle = ffi::session_find_torrent(&self.inner, info_hash)?;
        Ok(LibtorrentHandle { inner: handle })
    }

    /// Get session stats
    pub fn stats(&self) -> SessionStats {
        ffi::session_get_stats(&self.inner)
    }

    /// Get DHT stats
    pub fn dht_stats(&self) -> DhtStats {
        ffi::session_get_dht_stats(&self.inner)
    }

    /// Pop alerts
    pub fn pop_alerts(&mut self) -> Vec<AlertInfo> {
        ffi::session_pop_alerts(self.inner.pin_mut())
    }

    /// Wait for an alert
    pub fn wait_for_alert(&self, timeout_ms: i32) -> bool {
        ffi::session_wait_for_alert(&self.inner, timeout_ms)
    }

    /// Save session state
    pub fn save_state(&self) -> Vec<u8> {
        ffi::session_save_state(&self.inner)
    }

    /// Load session state
    pub fn load_state(&mut self, state: &[u8]) -> Result<()> {
        ffi::session_load_state(self.inner.pin_mut(), state).map_err(LibtorrentError::from)
    }

    /// Pause session
    pub fn pause(&mut self) {
        ffi::session_pause(self.inner.pin_mut())
    }

    /// Resume session
    pub fn resume(&mut self) {
        ffi::session_resume(self.inner.pin_mut())
    }

    /// Is paused
    pub fn is_paused(&self) -> bool {
        ffi::session_is_paused(&self.inner)
    }

    /// TCP port the session is currently listening on (0 if not bound yet)
    pub fn listen_port(&self) -> u16 {
        ffi::session_listen_port(&self.inner)
    }

    /// Apply new settings
    pub fn apply_settings(&mut self, settings: &SessionSettings) -> Result<()> {
        ffi::session_apply_settings(self.inner.pin_mut(), settings).map_err(LibtorrentError::from)
    }

    /// Set download rate limit (0 = unlimited)
    pub fn set_download_rate_limit(&mut self, limit: i32) {
        ffi::session_set_download_rate_limit(self.inner.pin_mut(), limit)
    }

    /// Set upload rate limit (0 = unlimited)
    pub fn set_upload_rate_limit(&mut self, limit: i32) {
        ffi::session_set_upload_rate_limit(self.inner.pin_mut(), limit)
    }

    /// Get download rate limit
    pub fn get_download_rate_limit(&self) -> i32 {
        ffi::session_get_download_rate_limit(&self.inner)
    }

    /// Get upload rate limit
    pub fn get_upload_rate_limit(&self) -> i32 {
        ffi::session_get_upload_rate_limit(&self.inner)
    }
}

impl Drop for LibtorrentSession {
    fn drop(&mut self) {
        // Abort the session on drop to ensure clean shutdown
        ffi::session_abort(self.inner.pin_mut());
    }
}

/// High-level wrapper around a torrent handle
pub struct LibtorrentHandle {
    inner: cxx::UniquePtr<ffi::TorrentHandle>,
}

impl std::fmt::Debug for LibtorrentHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibtorrentHandle").finish_non_exhaustive()
    }
}

// SAFETY: LibtorrentHandle uniquely owns the C++ torrent handle via
// its UniquePtr and holds no Rust-side mutable state; libtorrent
// torrent handles synchronize their internal state in C++.
unsafe impl Send for LibtorrentHandle {}
// SAFETY: same justification as the Send impl above.
unsafe impl Sync for LibtorrentHandle {}

impl Clone for LibtorrentHandle {
    fn clone(&self) -> Self {
        Self {
            inner: ffi::handle_clone(&self.inner),
        }
    }
}

impl LibtorrentHandle {
    /// Is this handle valid
    pub fn is_valid(&self) -> bool {
        ffi::handle_is_valid(&self.inner)
    }

    /// Get info hash (v1)
    pub fn info_hash(&self) -> String {
        ffi::handle_get_info_hash(&self.inner)
    }

    /// Token of the owning session's memory-storage instance (0 =
    /// disk-backed). Scopes direct memory reads for this handle's torrent.
    pub fn memory_session_token(&self) -> u64 {
        ffi::handle_memory_session_token(&self.inner)
    }

    /// Whether this torrent has a v1 (SHA-1) info-hash. v1/hybrid memory
    /// storages are labeled exactly at creation; the unlabeled-storage
    /// fallback must only ever run for v2-only torrents.
    pub fn has_v1_info_hash(&self) -> bool {
        ffi::handle_has_v1_info_hash(&self.inner)
    }

    /// Get name
    pub fn name(&self) -> String {
        ffi::handle_get_name(&self.inner)
    }

    /// Get status
    pub fn status(&self) -> TorrentStatus {
        ffi::handle_get_status(&self.inner)
    }

    /// Get files
    pub fn files(&self) -> Vec<FileInfo> {
        ffi::handle_get_files(&self.inner)
    }

    /// Pause
    pub fn pause(&mut self) {
        ffi::handle_pause(self.inner.pin_mut())
    }

    /// Resume
    pub fn resume(&mut self) {
        ffi::handle_resume(self.inner.pin_mut())
    }

    /// Set sequential download mode
    pub fn set_sequential_download(&mut self, enable: bool) {
        ffi::handle_set_sequential_download(self.inner.pin_mut(), enable)
    }

    /// Set piece deadline for streaming
    pub fn set_piece_deadline(&mut self, piece: i32, deadline_ms: i32) {
        ffi::handle_set_piece_deadline(self.inner.pin_mut(), piece, deadline_ms)
    }

    /// Set a streaming deadline and optionally request a `read_piece_alert`
    /// containing the piece bytes as soon as the piece becomes available.
    pub fn set_piece_deadline_with_alert(
        &mut self,
        piece: i32,
        deadline_ms: i32,
        alert_when_available: bool,
    ) {
        ffi::handle_set_piece_deadline_with_alert(
            self.inner.pin_mut(),
            piece,
            deadline_ms,
            alert_when_available,
        );
    }

    /// Reset piece deadline
    pub fn reset_piece_deadline(&mut self, piece: i32) {
        ffi::handle_reset_piece_deadline(self.inner.pin_mut(), piece)
    }

    /// Clear all piece deadlines
    pub fn clear_piece_deadlines(&mut self) {
        ffi::handle_clear_piece_deadlines(self.inner.pin_mut())
    }

    /// Set piece priority (0=skip, 1=low, 4=normal, 7=highest)
    pub fn set_piece_priority(&mut self, piece: i32, priority: i32) {
        ffi::handle_set_piece_priority(self.inner.pin_mut(), piece, priority)
    }

    /// Update selected piece priorities with a single native libtorrent call.
    pub fn set_piece_priorities(&mut self, priorities: impl IntoIterator<Item = (i32, i32)>) {
        let priorities = priorities
            .into_iter()
            .map(|(piece, priority)| ffi::PiecePriority { piece, priority })
            .collect::<Vec<_>>();
        if !priorities.is_empty() {
            ffi::handle_set_piece_priorities(self.inner.pin_mut(), &priorities);
        }
    }

    /// Current availability count for each piece.
    pub fn piece_availability(&self) -> Vec<i32> {
        ffi::handle_get_piece_availability(&self.inner)
    }

    /// Current libtorrent priority for each piece.
    pub fn piece_priorities(&self) -> Vec<i32> {
        ffi::handle_get_piece_priorities(&self.inner)
    }

    /// Check if piece is downloaded
    pub fn have_piece(&self, piece: i32) -> bool {
        ffi::handle_have_piece(&self.inner, piece)
    }

    /// Return one byte per piece in the inclusive range (1 = present).
    ///
    /// Unlike repeated `have_piece` calls, this takes one native status
    /// snapshot and therefore blocks libtorrent's internal thread only once.
    pub fn piece_presence(&self, first: i32, last: i32) -> Vec<u8> {
        ffi::handle_get_piece_presence(&self.inner, first, last)
    }

    /// Number of pieces
    pub fn num_pieces(&self) -> i32 {
        ffi::handle_num_pieces(&self.inner)
    }

    /// Piece length
    pub fn piece_length(&self) -> i32 {
        ffi::handle_piece_length(&self.inner)
    }

    /// Set file priority
    pub fn set_file_priority(&mut self, index: i32, priority: i32) {
        ffi::handle_set_file_priority(self.inner.pin_mut(), index, priority)
    }

    /// Set all file priorities in one asynchronous libtorrent operation.
    ///
    /// Completion is reported through `file_prio_alert`.
    pub fn set_file_priorities(&mut self, priorities: &[i32]) {
        ffi::handle_set_file_priorities(self.inner.pin_mut(), priorities)
    }

    /// Get file priorities
    pub fn get_file_priorities(&self) -> Vec<i32> {
        ffi::handle_get_file_priorities(&self.inner)
    }

    /// Get peers
    pub fn peers(&self) -> Vec<PeerInfo> {
        ffi::handle_get_peers(&self.inner)
    }

    /// Get trackers
    pub fn trackers(&self) -> Vec<TrackerInfo> {
        ffi::handle_get_trackers(&self.inner)
    }

    /// Add tracker
    pub fn add_tracker(&mut self, url: &str, tier: i32) {
        ffi::handle_add_tracker(self.inner.pin_mut(), url, tier)
    }

    /// Replace trackers
    pub fn replace_trackers(&mut self, urls: &[String]) {
        ffi::handle_replace_trackers(self.inner.pin_mut(), urls)
    }

    /// Replace trackers while preserving each entry's tier and order.
    pub fn replace_trackers_with_tiers(&mut self, trackers: &[TrackerEntry]) {
        ffi::handle_replace_trackers_with_tiers(self.inner.pin_mut(), trackers)
    }

    /// Force recheck
    pub fn force_recheck(&mut self) {
        ffi::handle_force_recheck(self.inner.pin_mut())
    }

    /// Force reannounce
    pub fn force_reannounce(&mut self) {
        ffi::handle_force_reannounce(self.inner.pin_mut())
    }

    /// Force a tracker announce with libtorrent's reannounce flags.
    pub fn force_reannounce_with_flags(&mut self, high_priority: bool, ignore_min_interval: bool) {
        ffi::handle_force_reannounce_with_flags(
            self.inner.pin_mut(),
            high_priority,
            ignore_min_interval,
        )
    }

    /// Force DHT announce
    pub fn force_dht_announce(&mut self) {
        ffi::handle_force_dht_announce(self.inner.pin_mut())
    }

    /// Ask libtorrent to flush its disk cache to the OS files. Verified
    /// pieces can otherwise sit in the write cache while direct file reads
    /// observe preallocated zeros.
    pub fn flush_cache(&mut self) {
        ffi::handle_flush_cache(self.inner.pin_mut())
    }

    /// Move storage to new path
    pub fn move_storage(&mut self, new_path: &str) -> Result<()> {
        ffi::handle_move_storage(self.inner.pin_mut(), new_path).map_err(LibtorrentError::from)
    }

    /// Set upload limit
    pub fn set_upload_limit(&mut self, limit: i32) {
        ffi::handle_set_upload_limit(self.inner.pin_mut(), limit)
    }

    /// Set download limit
    pub fn set_download_limit(&mut self, limit: i32) {
        ffi::handle_set_download_limit(self.inner.pin_mut(), limit)
    }

    /// Get metadata as .torrent bytes
    pub fn get_metadata(&self) -> Vec<u8> {
        ffi::handle_get_metadata(&self.inner)
    }

    /// Returns true if libtorrent has unsaved resume-data changes.
    pub fn need_save_resume_data(&self) -> bool {
        ffi::handle_need_save_resume_data(&self.inner)
    }

    /// Get bencoded fastresume data bytes for persisting piece availability.
    pub fn get_resume_data(&self) -> Vec<u8> {
        ffi::handle_get_resume_data(&self.inner)
    }

    /// Make magnet URI
    pub fn make_magnet_uri(&self) -> String {
        ffi::make_magnet_uri(&self.inner)
    }

    /// Request piece data asynchronously (result comes via `read_piece_alert`)
    /// This is used for memory-first streaming - libtorrent reads the piece
    /// and sends the data via alert before/without disk I/O
    pub fn read_piece(&mut self, piece: i32) -> Result<()> {
        ffi::handle_read_piece(self.inner.pin_mut(), piece).map_err(LibtorrentError::from)
    }

    /// Connect this torrent to a peer at `ip`:`port` (e.g. a local seeder
    /// session, bypassing trackers/DHT).
    pub fn connect_peer(&mut self, ip: &str, port: u16) -> Result<()> {
        ffi::handle_connect_peer(self.inner.pin_mut(), ip, port).map_err(LibtorrentError::from)
    }
}

/// Get libtorrent version string
pub fn version() -> String {
    ffi::libtorrent_version()
}

/// Parse a magnet URI into `AddTorrentParams`
pub fn parse_magnet(uri: &str) -> Result<AddTorrentParams> {
    ffi::parse_magnet_uri(uri).map_err(LibtorrentError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_info_debug_never_renders_piece_bytes() {
        let alert = AlertInfo {
            alert_type: 1,
            category: 2,
            what: "read_piece_alert".to_owned(),
            message: "ok".to_owned(),
            timestamp: 3,
            info_hash: "abc".to_owned(),
            piece_index: 7,
            piece_data: vec![0xDE, 0xAD, 0xBE, 0xEF],
        };
        let rendered = format!("{alert:?}");
        assert!(rendered.contains("piece_data_len: 4"), "{rendered}");
        assert!(
            !rendered.contains("3735928559"),
            "raw bytes leaked: {rendered}"
        );
        assert!(
            !rendered.contains("222, 173"),
            "raw bytes leaked: {rendered}"
        );
    }

    /// RFC 4648 base32 without padding (magnet `btmh`/`btih` form).
    fn base32_encode(data: &[u8]) -> String {
        const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut encoded = String::new();
        for chunk in data.chunks(5) {
            let mut buffer = [0_u8; 5];
            buffer[..chunk.len()].copy_from_slice(chunk);
            let value = u64::from_be_bytes([
                0, 0, 0, buffer[0], buffer[1], buffer[2], buffer[3], buffer[4],
            ]);
            let chars = match chunk.len() {
                1 => 2,
                2 => 4,
                3 => 5,
                4 => 7,
                _ => 8,
            };
            for i in 0..chars {
                let shift = 35 - 5 * i;
                let index = usize::try_from((value >> shift) & 0x1F).unwrap_or_default();
                encoded.push(char::from(ALPHABET[index]));
            }
        }
        encoded
    }

    #[test]
    fn parse_magnet_populates_v1_info_hash_name_and_trackers() {
        let params = parse_magnet(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567\
             &dn=Some%20Name&tr=udp%3A%2F%2Ftracker.example%3A1337%2Fannounce",
        )
        .expect("parse v1 magnet");
        assert_eq!(params.info_hash, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(params.info_hash_v2, "");
        assert_eq!(params.name, "Some Name");
        assert_eq!(params.trackers, ["udp://tracker.example:1337/announce"]);
    }

    #[test]
    fn parse_magnet_populates_v1_info_hash_from_base32() {
        // Bytes 0x00..=0x13 encoded as base32 magnet hash.
        let raw: Vec<u8> = (0_u8..=0x13).collect();
        let encoded = base32_encode(&raw);
        assert_eq!(encoded.len(), 32);
        let params = parse_magnet(&format!("magnet:?xt=urn:btih:{encoded}"))
            .expect("parse base32 v1 magnet");
        assert_eq!(params.info_hash, "000102030405060708090a0b0c0d0e0f10111213");
    }

    #[test]
    fn parse_magnet_populates_v2_info_hash_from_btmh() {
        // libtorrent's btmh form is hex: "1220" multihash prefix + 64 hex
        // chars (same vector shape as libtorrent's own test_magnet.cpp).
        let params = parse_magnet(
            "magnet:?xt=urn:btmh:1220abababababababababababababababababababababababababababababababab",
        )
        .expect("parse v2 magnet");
        assert_eq!(
            params.info_hash_v2,
            "abababababababababababababababababababababababababababababababab"
        );
        assert_eq!(params.info_hash, "");
    }

    #[test]
    fn parse_magnet_populates_both_hashes_for_hybrid_magnet() {
        let params = parse_magnet(
            "magnet:?xt=urn:btmh:1220cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd\
             &xt=urn:btih:cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd",
        )
        .expect("parse hybrid magnet");
        assert_eq!(params.info_hash, "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd");
        assert_eq!(
            params.info_hash_v2,
            "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd"
        );
    }

    #[test]
    fn parse_magnet_rejects_garbage() {
        assert!(parse_magnet("magnet:?dn=no-hash").is_err());
        assert!(parse_magnet("https://example.com/not-a-magnet").is_err());
    }

    #[test]
    fn replace_trackers_with_tiers_round_trips_tiers_and_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        let content = b"tracker-tier-test-payload";
        std::fs::write(dir.path().join("trackers.bin"), content).expect("write torrent payload");
        let (torrent, _hash) = torrent_for("trackers.bin", content);
        let (mut session, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "tracker tiers");
        let mut params = add_params(torrent, dir.path(), "trackers.bin");
        params.paused = true;
        let mut handle = session
            .add_torrent(&params)
            .expect("add tracker-tier torrent");

        let entries = vec![
            TrackerEntry {
                url: "udp://second.example:1337/announce".to_owned(),
                tier: 3,
            },
            TrackerEntry {
                url: "udp://first.example:1337/announce".to_owned(),
                tier: 0,
            },
            TrackerEntry {
                url: "https://third.example/announce".to_owned(),
                tier: 1,
            },
        ];
        handle.replace_trackers_with_tiers(&entries);
        let got: Vec<(String, i32)> = handle
            .trackers()
            .into_iter()
            .map(|info| (info.url, info.tier))
            .collect();
        // libtorrent groups announce entries by tier on readback; the explicit
        // tiers (not positional defaults) must round-trip for each URL.
        assert_eq!(
            got,
            vec![
                ("udp://first.example:1337/announce".to_owned(), 0),
                ("https://third.example/announce".to_owned(), 1),
                ("udp://second.example:1337/announce".to_owned(), 3),
            ]
        );
    }

    fn wait_for_listen_port(session: &mut LibtorrentSession) -> std::result::Result<u16, String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut alerts = Vec::new();
        loop {
            let port = session.listen_port();
            if port != 0 {
                return Ok(port);
            }
            session.wait_for_alert(50);
            for alert in session.pop_alerts() {
                if alert.what == "listen_failed" {
                    return Err(alert.message);
                }
                if alerts.len() < 16 {
                    alerts.push(format!("{}: {}", alert.what, alert.message));
                }
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "timed out waiting for loopback listen port; alerts={alerts:?}"
                ));
            }
        }
    }

    /// Find a loopback port that can be bound on both TCP and UDP.
    ///
    /// libtorrent always binds TCP first and then UDP (uTP) to the same port.
    /// When it is left to choose the port itself (port 0), the OS-chosen TCP
    /// port can fall in an excluded UDP port range on Windows (Hyper-V/WinNAT),
    /// making the UDP bind fail with WSAEACCES. Probe both protocols so the
    /// port handed to libtorrent is known to work for the full listen setup.
    fn free_loopback_port() -> u16 {
        use std::net::{TcpListener, UdpSocket};

        for _ in 0..64 {
            let Ok(udp) = UdpSocket::bind("127.0.0.1:0") else {
                continue;
            };
            let Ok(addr) = udp.local_addr() else {
                continue;
            };
            let port = addr.port();
            let Ok(tcp) = TcpListener::bind(("127.0.0.1", port)) else {
                continue;
            };
            drop(tcp);
            drop(udp);
            return port;
        }
        panic!("could not find a loopback port free for both TCP and UDP");
    }

    /// Create a loopback session on a probed dual-protocol port. Retries with
    /// a fresh port if libtorrent reports a listen failure (including a race
    /// where another process takes the probed port before libtorrent binds it).
    fn start_loopback_session(
        create: impl Fn(SessionSettings) -> Result<LibtorrentSession>,
        label: &str,
    ) -> (LibtorrentSession, u16) {
        let mut failures = Vec::new();
        for _ in 0..16 {
            let port = free_loopback_port();
            let mut session =
                create(loopback_settings(port)).unwrap_or_else(|e| panic!("{label}: {e}"));
            match wait_for_listen_port(&mut session) {
                Ok(bound_port) => return (session, bound_port),
                Err(message) => failures.push(format!("port {port}: {message}")),
            }
        }
        panic!("{label}: failed to listen on loopback after 16 attempts: {failures:?}");
    }

    fn drain_alerts(session: &mut LibtorrentSession, log: &mut Vec<String>) {
        const MAX_ALERTS: usize = 32;
        for alert in session.pop_alerts() {
            if log.len() >= MAX_ALERTS {
                log.remove(0);
            }
            log.push(format!("{}: {}", alert.what, alert.message));
        }
    }

    fn loopback_settings(listen_port: u16) -> SessionSettings {
        SessionSettings {
            listen_interfaces: format!("127.0.0.1:{listen_port}"),
            enable_dht: false,
            enable_pex: false,
            enable_lsd: false,
            enable_upnp: false,
            enable_natpmp: false,
            allow_multiple_connections_per_ip: true,
            ..Default::default()
        }
    }

    /// Single-file torrent bytes + info-hash for `content`.
    fn torrent_for(name: &str, content: &[u8]) -> (Vec<u8>, String) {
        use sha1::{Digest, Sha1};

        let piece_hash = Sha1::digest(content);
        let mut info = format!(
            "d6:lengthi{}e4:name{}:{}12:piece lengthi16384e6:pieces20:",
            content.len(),
            name.len(),
            name
        )
        .into_bytes();
        info.extend_from_slice(&piece_hash);
        info.push(b'e');
        let hash = hex::encode(Sha1::digest(&info));
        let mut bytes = b"d4:info".to_vec();
        bytes.extend_from_slice(&info);
        bytes.push(b'e');
        (bytes, hash)
    }

    fn benc_str(out: &mut Vec<u8>, bytes: &[u8]) {
        out.extend_from_slice(bytes.len().to_string().as_bytes());
        out.push(b':');
        out.extend_from_slice(bytes);
    }

    fn benc_int(out: &mut Vec<u8>, value: i64) {
        out.push(b'i');
        out.extend_from_slice(value.to_string().as_bytes());
        out.push(b'e');
    }

    /// Merkle root over 32-byte nodes, zero-hash padded to a power of two.
    fn merkle_root(mut nodes: Vec<[u8; 32]>) -> [u8; 32] {
        use sha2::Sha256;
        while !nodes.len().is_power_of_two() {
            nodes.push([0; 32]);
        }
        while nodes.len() > 1 {
            let mut next: Vec<[u8; 32]> = Vec::new();
            let mut i = 0;
            while i < nodes.len() {
                let mut pair = Vec::with_capacity(64);
                pair.extend_from_slice(&nodes[i]);
                pair.extend_from_slice(&nodes[i + 1]);
                next.push(<Sha256 as sha2::Digest>::digest(&pair).into());
                i += 2;
            }
            nodes = next;
        }
        nodes[0]
    }

    /// Hand-build a hybrid (v1+v2, BEP 52) single-file torrent.
    ///
    /// Layout: 64 KiB pieces (four 16 KiB v2 blocks each). The v2
    /// `pieces root` is the merkle root over per-piece roots, each a
    /// complete merkle tree over that piece's block SHA-256 leaves
    /// (zero-hash padded past the data; a partial final block hashes
    /// only its actual bytes). `piece layers` maps the file root to the
    /// concatenated per-piece roots. The v1 `pieces` field carries the
    /// per-piece SHA-1s as usual. Returns the torrent bytes, the v1
    /// info-hash (SHA-1 of the info dict) and the v2 info-hash
    /// (SHA-256 of the info dict), both hex.
    fn hybrid_torrent_for(name: &str, content: &[u8]) -> (Vec<u8>, String, String) {
        bt52_torrent_for(name, content, true)
    }

    /// Same layout without the v1 `pieces` field: a v2-only (BEP 52)
    /// torrent. The returned v1 hash slot is the SHA-1 of the info dict
    /// and carries no meaning for it.
    fn v2_only_torrent_for(name: &str, content: &[u8]) -> (Vec<u8>, String, String) {
        bt52_torrent_for(name, content, false)
    }

    fn bt52_torrent_for(name: &str, content: &[u8], include_v1: bool) -> (Vec<u8>, String, String) {
        use sha1::{Digest, Sha1};
        use sha2::Sha256;

        const PIECE_LEN: usize = 65_536;
        const BLOCK_LEN: usize = 16_384;
        let blocks_per_piece = PIECE_LEN / BLOCK_LEN;
        let num_pieces = content.len().div_ceil(PIECE_LEN);

        let sha256 = |data: &[u8]| -> [u8; 32] { <Sha256 as sha2::Digest>::digest(data).into() };
        let mut piece_roots: Vec<[u8; 32]> = Vec::new();
        let mut v1_pieces: Vec<u8> = Vec::new();
        for piece in 0..num_pieces {
            let piece_start = piece * PIECE_LEN;
            let piece_end = (piece_start + PIECE_LEN).min(content.len());
            v1_pieces.extend_from_slice(&Sha1::digest(&content[piece_start..piece_end]));

            let mut leaves: Vec<[u8; 32]> = Vec::new();
            for block in 0..blocks_per_piece {
                let block_start = piece_start + block * BLOCK_LEN;
                if block_start >= piece_end {
                    leaves.push([0; 32]);
                } else {
                    let block_end = (block_start + BLOCK_LEN).min(piece_end);
                    leaves.push(sha256(&content[block_start..block_end]));
                }
            }
            piece_roots.push(merkle_root(leaves));
        }

        let pieces_root = merkle_root(piece_roots.clone());

        let mut leaf = Vec::new();
        leaf.push(b'd');
        benc_str(&mut leaf, b"length");
        benc_int(
            &mut leaf,
            i64::try_from(content.len()).expect("content len fits i64"),
        );
        benc_str(&mut leaf, b"pieces root");
        benc_str(&mut leaf, &pieces_root);
        leaf.push(b'e');

        let mut file_tree = Vec::new();
        file_tree.push(b'd');
        benc_str(&mut file_tree, name.as_bytes());
        file_tree.push(b'd');
        benc_str(&mut file_tree, b"");
        file_tree.extend_from_slice(&leaf);
        file_tree.push(b'e');
        file_tree.push(b'e');

        let mut info = Vec::new();
        info.push(b'd');
        benc_str(&mut info, b"file tree");
        info.extend_from_slice(&file_tree);
        if include_v1 {
            benc_str(&mut info, b"length");
            benc_int(
                &mut info,
                i64::try_from(content.len()).expect("content len fits i64"),
            );
        }
        benc_str(&mut info, b"meta version");
        benc_int(&mut info, 2);
        benc_str(&mut info, b"name");
        benc_str(&mut info, name.as_bytes());
        benc_str(&mut info, b"piece length");
        benc_int(
            &mut info,
            i64::try_from(PIECE_LEN).expect("piece len fits i64"),
        );
        if include_v1 {
            benc_str(&mut info, b"pieces");
            benc_str(&mut info, &v1_pieces);
        }
        info.push(b'e');

        let v1_hash = hex::encode(Sha1::digest(&info));
        let v2_hash = hex::encode(<Sha256 as sha2::Digest>::digest(&info));

        let mut layers_value: Vec<u8> = Vec::new();
        for root in &piece_roots {
            layers_value.extend_from_slice(root);
        }
        let mut layers = Vec::new();
        layers.push(b'd');
        benc_str(&mut layers, &pieces_root);
        benc_str(&mut layers, &layers_value);
        layers.push(b'e');

        let mut torrent = Vec::new();
        torrent.push(b'd');
        benc_str(&mut torrent, b"info");
        torrent.extend_from_slice(&info);
        benc_str(&mut torrent, b"piece layers");
        torrent.extend_from_slice(&layers);
        torrent.push(b'e');
        (torrent, v1_hash, v2_hash)
    }

    fn add_params(
        torrent_data: Vec<u8>,
        save_path: &std::path::Path,
        name: &str,
    ) -> AddTorrentParams {
        AddTorrentParams {
            torrent_data,
            save_path: save_path.to_string_lossy().into_owned(),
            name: name.to_owned(),
            paused: false,
            auto_managed: false,
            ..Default::default()
        }
    }

    /// Two memory-only sessions alive at once must not hijack each other's
    /// piece storage. Regression shape: session B constructed after A used
    /// to become the single global disk-I/O pointer, so direct reads for
    /// A's torrent searched B's (empty) storage and returned nothing, and
    /// label-by-guess could attribute pieces to the wrong info-hash.
    #[expect(
        clippy::too_many_lines,
        reason = "One scenario drives two clients, a duplicate third session, and cross-session removal checks"
    )]
    #[test]
    fn memory_sessions_do_not_hijack_each_others_pieces() {
        let dir = tempfile::tempdir().expect("temp dir");
        let content_one: &[u8] = b"hello-one";
        let content_two: &[u8] = b"hello-two!!";
        std::fs::write(dir.path().join("data1.bin"), content_one).expect("write file 1");
        std::fs::write(dir.path().join("data2.bin"), content_two).expect("write file 2");
        let (torrent_one, hash_one) = torrent_for("data1.bin", content_one);
        let (torrent_two, hash_two) = torrent_for("data2.bin", content_two);

        let (mut seeder, seeder_port) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "seeder");
        seeder
            .add_torrent(&add_params(torrent_one.clone(), dir.path(), "data1.bin"))
            .expect("seeder add torrent 1");
        seeder
            .add_torrent(&add_params(torrent_two.clone(), dir.path(), "data2.bin"))
            .expect("seeder add torrent 2");

        // Client B is constructed AFTER client A on purpose: under the old
        // single-global design, B's construction hijacked every direct
        // read/label for A's storage.
        let (mut client_a, _) =
            start_loopback_session(LibtorrentSession::new_memory_only, "client a");
        let (mut client_b, _) =
            start_loopback_session(LibtorrentSession::new_memory_only, "client b");
        let mut handle_a = client_a
            .add_torrent(&add_params(torrent_one.clone(), dir.path(), "data1.bin"))
            .expect("client a add torrent 1");
        let mut handle_b = client_b
            .add_torrent(&add_params(torrent_two, dir.path(), "data2.bin"))
            .expect("client b add torrent 2");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (mut read_one, mut read_two): (Vec<u8>, Vec<u8>);
        let (mut alerts_a, mut alerts_b, mut alerts_s) = (Vec::new(), Vec::new(), Vec::new());
        loop {
            let _ = handle_a.connect_peer("127.0.0.1", seeder_port);
            let _ = handle_b.connect_peer("127.0.0.1", seeder_port);
            client_a.wait_for_alert(50);
            client_b.wait_for_alert(50);
            drain_alerts(&mut client_a, &mut alerts_a);
            drain_alerts(&mut client_b, &mut alerts_b);
            drain_alerts(&mut seeder, &mut alerts_s);
            read_one =
                crate::memory_read_piece_direct(client_a.memory_session_token(), &hash_one, 0);
            read_two =
                crate::memory_read_piece_direct(client_b.memory_session_token(), &hash_two, 0);
            if read_one == content_one && read_two == content_two {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for pieces: read_one={read_one:?} read_two={read_two:?} \
                 alerts_a={alerts_a:?} alerts_b={alerts_b:?} alerts_seeder={alerts_s:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        assert_eq!(read_one, content_one, "client A must read its own piece");
        assert_eq!(read_two, content_two, "client B must read its own piece");
        assert!(
            crate::memory_read_piece_direct(client_a.memory_session_token(), &"0".repeat(64), 0)
                .is_empty(),
            "unknown hash returns nothing rather than another torrent's bytes"
        );
        assert!(
            crate::memory_read_piece_direct(0, &hash_one, 0).is_empty(),
            "token 0 (no memory session) returns nothing"
        );

        // Duplicate complete copy: a third memory session downloads the
        // same torrent as client A. Token-scoped direct reads must return
        // each session's own piece, and removing the torrent from C must
        // not disturb A's or B's storage. A partial copy in a third
        // session cannot be simulated through the public API — writes
        // only land via libtorrent's verified-piece flow — so the
        // cross-session partial-read shape is pinned by the scoping
        // itself (a read for A's token never consults C's instance).
        let (mut client_c, _) =
            start_loopback_session(LibtorrentSession::new_memory_only, "client c");
        let mut handle_c = client_c
            .add_torrent(&add_params(torrent_one, dir.path(), "data1.bin"))
            .expect("client c add torrent 1");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let _ = handle_c.connect_peer("127.0.0.1", seeder_port);
            client_c.wait_for_alert(50);
            let _ = client_c.pop_alerts();
            let _ = seeder.pop_alerts();
            if handle_c.have_piece(0) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for duplicate session piece"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            crate::memory_read_piece_direct(client_a.memory_session_token(), &hash_one, 0),
            content_one,
            "session A reads its own copy with a duplicate live in C"
        );
        assert_eq!(
            crate::memory_read_piece_direct(client_c.memory_session_token(), &hash_one, 0),
            content_one,
            "session C reads its own copy"
        );
        // Removing the torrent from C must clear only C's storage: A and B
        // keep theirs and stay readable (regression: the old global clear
        // erased every live session's storage for the hash).
        client_c
            .remove_torrent(&handle_c, false)
            .expect("client c remove torrent");
        assert!(
            crate::memory_read_piece_direct(client_c.memory_session_token(), &hash_one, 0)
                .is_empty(),
            "removed session's storage is cleared"
        );
        assert_eq!(
            crate::memory_read_piece_direct(client_a.memory_session_token(), &hash_one, 0),
            content_one,
            "session A's storage survives C's removal"
        );
        assert_eq!(
            crate::memory_read_piece_direct(client_b.memory_session_token(), &hash_two, 0),
            content_two,
            "session B's storage survives C's removal"
        );
    }

    /// A hybrid v1+v2 torrent downloaded into a memory-only session must
    /// verify against the memory disk I/O: libtorrent checks the piece
    /// via `async_hash` (SHA-1 plus the v2 span of 16 KiB block hashes).
    /// (Instrumented during development: this download flow does not
    /// call `async_hash2` at all, and neither does `force_recheck` against
    /// the memory `check_files` no-op; `async_hash2` is still fixed to the
    /// 16 KiB block contract for the paths that do call it.)
    /// Piece length (64 KiB) is deliberately larger than one v2 block and
    /// the file ends mid-block in the second piece, so an `async_hash`
    /// that leaves the v2 span zeroed (the previous behavior) makes
    /// libtorrent reject the pieces and `have_piece` stays false —
    /// mutation-verified by disabling the v2 fill.
    #[test]
    fn hybrid_torrent_pieces_verify_in_memory_session() {
        let dir = tempfile::tempdir().expect("temp dir");
        // Deterministic pattern, not produced by any production code.
        let content: Vec<u8> = (0..85_536_u32)
            .map(|i| u8::try_from((i * 31 + 7) % 251).unwrap_or_default())
            .collect();
        std::fs::write(dir.path().join("hybrid.bin"), &content).expect("write hybrid file");
        let (torrent, _v1_hash, v2_hash) = hybrid_torrent_for("hybrid.bin", &content);

        let (mut seeder, seeder_port) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "seeder");
        seeder
            .add_torrent(&add_params(torrent.clone(), dir.path(), "hybrid.bin"))
            .expect("seeder add hybrid");

        let (mut client, _) =
            start_loopback_session(LibtorrentSession::new_memory_only, "memory client");
        let mut handle = client
            .add_torrent(&add_params(torrent, dir.path(), "hybrid.bin"))
            .expect("client add hybrid");

        // NOTE: handle.info_hash() reports get_best() (the v2 hash,
        // truncated), not the v1 hash, for hybrid torrents. The v2
        // getter is the unambiguous check that libtorrent parsed this
        // as a hybrid torrent.
        assert_eq!(
            ffi::handle_get_info_hash_v2(&handle.inner),
            v2_hash,
            "hybrid v2 info-hash"
        );
        assert_eq!(handle.num_pieces(), 2);
        assert_eq!(handle.piece_length(), 65_536);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (mut alerts_c, mut alerts_s) = (Vec::new(), Vec::new());
        loop {
            let _ = handle.connect_peer("127.0.0.1", seeder_port);
            client.wait_for_alert(50);
            drain_alerts(&mut client, &mut alerts_c);
            drain_alerts(&mut seeder, &mut alerts_s);
            if handle.have_piece(0) && handle.have_piece(1) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for verified pieces: have0={} have1={} presence={:?} \
                 alerts_client={alerts_c:?} alerts_seeder={alerts_s:?}",
                handle.have_piece(0),
                handle.have_piece(1),
                handle.piece_presence(0, 1)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        assert!(handle.have_piece(0), "piece 0 verified (v1+v2 hashes)");
        assert!(
            handle.have_piece(1),
            "piece 1 verified (partial last block)"
        );
        // The wrapper identifies torrents by info_hashes().get_best()
        // truncated to a SHA-1-sized hex string (the same string alerts
        // carry); for a hybrid torrent that is the first 20 bytes of
        // the v2 hash, which is also how the storage gets labeled.
        let best_truncated = &v2_hash[..40];
        assert_eq!(
            crate::memory_read_piece_direct(client.memory_session_token(), best_truncated, 0),
            content[..65_536],
            "memory piece 0 bytes"
        );
        assert_eq!(
            crate::memory_read_piece_direct(client.memory_session_token(), best_truncated, 1),
            content[65_536..],
            "memory piece 1 bytes"
        );
    }

    /// Two v2-only torrents in ONE memory session must be labeled
    /// exactly (at storage creation, from the torrent object), not by
    /// guessing which unlabeled storage a later label call means: both
    /// are added before either downloads, then read back by their own
    /// (truncated) v2 hashes.
    #[test]
    fn v2_only_torrents_label_exactly_in_memory_session() {
        let dir = tempfile::tempdir().expect("temp dir");
        let content_a: Vec<u8> = (0..85_536_u32)
            .map(|i| u8::try_from((i * 17 + 3) % 251).unwrap_or_default())
            .collect();
        let content_b: Vec<u8> = (0..70_000_u32)
            .map(|i| u8::try_from((i * 29 + 11) % 251).unwrap_or_default())
            .collect();
        std::fs::write(dir.path().join("a.bin"), &content_a).expect("write a");
        std::fs::write(dir.path().join("b.bin"), &content_b).expect("write b");
        let (torrent_a, _v1_a, v2_a) = v2_only_torrent_for("a.bin", &content_a);
        let (torrent_b, _v1_b, v2_b) = v2_only_torrent_for("b.bin", &content_b);

        let (mut seeder, seeder_port) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "seeder");
        seeder
            .add_torrent(&add_params(torrent_a.clone(), dir.path(), "a.bin"))
            .expect("seeder add a");
        seeder
            .add_torrent(&add_params(torrent_b.clone(), dir.path(), "b.bin"))
            .expect("seeder add b");

        let (mut client, _) =
            start_loopback_session(LibtorrentSession::new_memory_only, "memory client");
        let mut handle_a = client
            .add_torrent(&add_params(torrent_a, dir.path(), "a.bin"))
            .expect("client add a");
        let mut handle_b = client
            .add_torrent(&add_params(torrent_b, dir.path(), "b.bin"))
            .expect("client add b");
        assert!(!handle_a.has_v1_info_hash(), "a is v2-only");
        assert!(!handle_b.has_v1_info_hash(), "b is v2-only");
        assert_eq!(
            ffi::handle_get_info_hash_v2(&handle_a.inner),
            v2_a,
            "a parsed as v2-only"
        );

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (mut alerts_c, mut alerts_s) = (Vec::new(), Vec::new());
        loop {
            let _ = handle_a.connect_peer("127.0.0.1", seeder_port);
            let _ = handle_b.connect_peer("127.0.0.1", seeder_port);
            client.wait_for_alert(50);
            drain_alerts(&mut client, &mut alerts_c);
            drain_alerts(&mut seeder, &mut alerts_s);
            if handle_a.have_piece(0) && handle_b.have_piece(0) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for v2-only pieces: have_a={} have_b={} \
                 alerts_client={alerts_c:?} alerts_seeder={alerts_s:?}",
                handle_a.have_piece(0),
                handle_b.have_piece(0)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        let token = client.memory_session_token();
        assert_eq!(
            crate::memory_read_piece_direct(token, &v2_a[..40], 0),
            content_a[..65_536],
            "torrent A's bytes read under A's hash"
        );
        assert_eq!(
            crate::memory_read_piece_direct(token, &v2_b[..40], 0),
            content_b[..65_536],
            "torrent B's bytes read under B's hash"
        );
    }

    #[test]
    fn fastresume_round_trips_and_rejects_corrupt_or_mismatched_resume_data() {
        let dir = tempfile::tempdir().expect("temp dir");
        let content_a = b"fastresume-alpha-payload";
        let content_b = b"fastresume-beta-different-payload";
        std::fs::write(dir.path().join("alpha.bin"), content_a).expect("write alpha");
        std::fs::write(dir.path().join("beta.bin"), content_b).expect("write beta");
        let (torrent_a, hash_a) = torrent_for("alpha.bin", content_a);
        let (torrent_b, hash_b) = torrent_for("beta.bin", content_b);
        assert_ne!(hash_a, hash_b);

        // 1. Seed alpha in a disk-backed session and wait until piece 0 is checked/present.
        let (mut seeder, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "fastresume seeder");
        let handle_a = seeder
            .add_torrent(&add_params(torrent_a.clone(), dir.path(), "alpha.bin"))
            .expect("add alpha to seeder");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !handle_a.have_piece(0) {
            seeder.wait_for_alert(50);
            let _ = seeder.pop_alerts();
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for seeder to verify alpha piece 0"
            );
        }
        let resume_a = handle_a.get_resume_data();
        assert!(
            !resume_a.is_empty(),
            "valid seeded torrent exports resume data"
        );

        // 2. Round-trip: fresh session loads alpha with resume_a and finishes checking resume data
        //    with piece 0 present — even when paused (without fastresume, a paused torrent added
        //    against existing files will not verify pieces via download).
        let (mut restored, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "fastresume restored");
        let mut params_restored = add_params(torrent_a.clone(), dir.path(), "alpha.bin");
        params_restored.paused = true;
        params_restored.resume_data = resume_a.clone();
        let handle_restored = restored
            .add_torrent(&params_restored)
            .expect("add alpha with fastresume");
        assert_eq!(handle_restored.info_hash().to_lowercase(), hash_a);
        let mut restored_alerts = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !handle_restored.have_piece(0) {
            restored.wait_for_alert(50);
            drain_alerts(&mut restored, &mut restored_alerts);
            assert!(
                std::time::Instant::now() < deadline,
                "fastresume did not restore piece 0; alerts={restored_alerts:?}"
            );
        }
        assert!(
            !restored_alerts
                .iter()
                .any(|a| a.contains("fastresume_rejected")),
            "unexpected fastresume rejection: {restored_alerts:?}"
        );

        // 3. Corrupt fastresume bytes must be ignored rather than failing add_torrent.
        let (mut corrupt_session, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "fastresume corrupt");
        let mut params_corrupt = add_params(torrent_a, dir.path(), "alpha.bin");
        params_corrupt.resume_data = b"d1:garbage".to_vec();
        let handle_corrupt = corrupt_session
            .add_torrent(&params_corrupt)
            .expect("corrupt resume data falls back to torrent_data");
        assert_eq!(handle_corrupt.info_hash().to_lowercase(), hash_a);

        // 4. Valid fastresume from torrent A must NOT hijack torrent B (mismatched v1 hash).
        let (mut mismatch_session, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "fastresume mismatch");
        let empty_dir = tempfile::tempdir().expect("empty dir");
        let mut params_mismatch = add_params(torrent_b, empty_dir.path(), "beta.bin");
        params_mismatch.paused = true;
        params_mismatch.resume_data = resume_a;
        let handle_mismatch = mismatch_session
            .add_torrent(&params_mismatch)
            .expect("mismatched resume data falls back to torrent B");
        let mut mismatch_alerts = Vec::new();
        let settle = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < settle {
            mismatch_session.wait_for_alert(50);
            drain_alerts(&mut mismatch_session, &mut mismatch_alerts);
        }
        assert_eq!(
            handle_mismatch.info_hash().to_lowercase(),
            hash_b,
            "mismatched fastresume must not swap in torrent A's info-hash"
        );
        assert!(
            !handle_mismatch.have_piece(0),
            "mismatched fastresume must not carry over torrent A's piece bitfield; alerts={mismatch_alerts:?}"
        );
    }

    #[test]
    fn fastresume_rejects_mismatched_v2_only_resume_data() {
        let dir = tempfile::tempdir().expect("temp dir");
        let content_a: Vec<u8> = (0..70_000_u32)
            .map(|i| u8::try_from((i * 13 + 5) % 251).unwrap_or_default())
            .collect();
        let content_b: Vec<u8> = (0..70_000_u32)
            .map(|i| u8::try_from((i * 31 + 7) % 251).unwrap_or_default())
            .collect();
        std::fs::write(dir.path().join("a.bin"), &content_a).expect("write a");
        std::fs::write(dir.path().join("b.bin"), &content_b).expect("write b");
        let (torrent_a, _v1_a, v2_a) = v2_only_torrent_for("a.bin", &content_a);
        let (torrent_b, _v1_b, v2_b) = v2_only_torrent_for("b.bin", &content_b);
        assert_ne!(v2_a, v2_b);

        let (mut seeder, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "v2 seeder");
        let handle_a = seeder
            .add_torrent(&add_params(torrent_a, dir.path(), "a.bin"))
            .expect("add v2 torrent A to seeder");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !handle_a.have_piece(0) {
            seeder.wait_for_alert(50);
            let _ = seeder.pop_alerts();
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for seeder to verify v2 piece 0"
            );
        }
        let resume_a = handle_a.get_resume_data();
        assert!(!resume_a.is_empty(), "v2-only torrent exports resume data");

        let (mut mismatch_session, _) =
            start_loopback_session(LibtorrentSession::new_disk_backed, "v2 fastresume mismatch");
        let empty_dir = tempfile::tempdir().expect("empty dir");
        let mut params = add_params(torrent_b, empty_dir.path(), "b.bin");
        params.paused = true;
        params.resume_data = resume_a;
        let handle_b = mismatch_session
            .add_torrent(&params)
            .expect("mismatched v2 resume falls back to torrent B");
        assert!(!handle_b.has_v1_info_hash(), "torrent B is v2-only");
        assert_eq!(
            ffi::handle_get_info_hash_v2(&handle_b.inner),
            v2_b,
            "mismatched v2-only resume must not swap in torrent A's info-hash"
        );
        let mut mismatch_alerts = Vec::new();
        let settle = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < settle {
            mismatch_session.wait_for_alert(50);
            drain_alerts(&mut mismatch_session, &mut mismatch_alerts);
        }
        assert!(
            !handle_b.have_piece(0),
            "mismatched v2-only resume must not carry over torrent A's piece bitfield; alerts={mismatch_alerts:?}"
        );
    }
}
