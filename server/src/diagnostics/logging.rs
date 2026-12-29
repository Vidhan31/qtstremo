use std::{
    backtrace::Backtrace,
    future::Future,
    path::{Path, PathBuf},
    sync::OnceLock,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use chrono::Local;
use tokio::task::JoinHandle;
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};

static LOG_GUARDS: std::sync::Mutex<Option<Vec<WorkerGuard>>> = std::sync::Mutex::new(None);
static SHUTTING_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static ACTIVE_DIRECT_STREAMS: AtomicU64 = AtomicU64::new(0);

pub(crate) struct LogWriters {
    pub human_writer: NonBlocking,
    pub archive_writer: NonBlocking,
    pub json_writer: NonBlocking,
    pub human_path: PathBuf,
    pub archive_path: PathBuf,
    pub json_path: PathBuf,
    pub guards: Vec<WorkerGuard>,
}

pub(crate) fn init_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

pub(crate) fn uptime_secs() -> u64 {
    PROCESS_START.get_or_init(Instant::now).elapsed().as_secs()
}

/// Render every request header as `name=value` pairs for diagnostic logging.
/// Credential headers are redacted to their byte length so logs can be shared
/// without leaking secrets; non-UTF8 values are shown as `<binary:N bytes>` so
/// the line always stays printable.
fn format_headers(headers: &axum::http::HeaderMap) -> String {
    fn is_sensitive(name: &axum::http::HeaderName) -> bool {
        matches!(
            name.as_str(),
            "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
        )
    }

    use std::fmt::Write as _;
    let mut out = String::new();
    for (name, value) in headers {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(name.as_str());
        out.push('=');
        if is_sensitive(name) {
            let _ = write!(out, "<redacted:{} bytes>", value.len());
        } else {
            match value.to_str() {
                // Referrer headers carry target URLs incl. query tokens and IPC keys.
                Ok(v) if name.as_str() == "referer" => {
                    let stripped = strip_query(v);
                    if let Ok(parsed) = url::Url::parse(stripped) {
                        out.push_str(&parsed.origin().ascii_serialization());
                        out.push_str(&crate::span_path(parsed.path()));
                    } else {
                        out.push_str(&crate::span_path(stripped));
                    }
                }
                Ok(v) => out.push_str(v),
                Err(_) => {
                    let _ = write!(out, "<binary:{} bytes>", value.len());
                }
            }
        }
    }
    out
}

/// File-name-only rendering of a path for log lines (see `strip_query`).
fn path_name_for_log(path: &Path) -> String {
    path.file_name().map_or_else(
        || "<root>".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn arg_flags_for_log(args: &[String]) -> Vec<String> {
    args.iter()
        .filter(|arg| arg.starts_with('-'))
        .map(|arg| arg.split('=').next().unwrap_or(arg).to_owned())
        .collect()
}

/// URL without its query string. Queries routinely carry credentials here
/// (`authKey`, proxy target URLs, signed stream URLs) and any remote client
/// can inject arbitrary text into them, so they never reach the log.
fn strip_query(value: &str) -> &str {
    value.split('?').next().unwrap_or(value)
}

/// Routine 404s (scanners, favicon probes) are WARN; everything else that
/// fell through (405, catch-all serve failures) stays ERROR.
fn unhandled_level(status: u16) -> tracing::Level {
    if status == 404 {
        tracing::Level::WARN
    } else {
        tracing::Level::ERROR
    }
}

/// Emit a log describing an unhandled route or request (a 404 fallback,
/// a 405 method mismatch, or a catch-all route that matched but could not be
/// served) with as much request context as is available: peer address, method,
/// path (never the query string), HTTP version, the common diagnostic
/// headers broken out as their own fields, and a dump of every header.
/// Centralised so that every "we did not serve this" code path logs
/// identically and greppably.
pub(crate) fn log_unhandled(
    reason: &str,
    status: u16,
    peer: Option<std::net::SocketAddr>,
    method: &axum::http::Method,
    uri: &axum::http::Uri,
    version: Option<axum::http::Version>,
    headers: &axum::http::HeaderMap,
) {
    use axum::http::header;
    let header_value = |name: &header::HeaderName| -> String {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let peer = peer.map_or_else(|| "unknown".to_string(), |p| p.to_string());
    let host = header_value(&header::HOST);
    let user_agent = header_value(&header::USER_AGENT);
    let referer_raw = strip_query(&header_value(&header::REFERER)).to_owned();
    let referer = if let Ok(parsed) = url::Url::parse(&referer_raw) {
        let redacted_path = crate::span_path(parsed.path());
        format!("{}{redacted_path}", parsed.origin().ascii_serialization())
    } else {
        crate::span_path(&referer_raw)
    };
    let origin = strip_query(&header_value(&header::ORIGIN)).to_owned();
    let range = header_value(&header::RANGE);
    let content_type = header_value(&header::CONTENT_TYPE);
    let content_length = header_value(&header::CONTENT_LENGTH);
    let headers_dump = format_headers(headers);
    let query_len = uri.query().map_or(0, str::len);
    let safe_path = crate::span_path(uri.path());

    // `tracing::event!` needs a constant level, so branch on the helper.
    if unhandled_level(status) == tracing::Level::WARN {
        tracing::warn!(
            reason, status, peer = %peer, method = %method, path = %safe_path,
            query_len, version = ?version, host = %host, user_agent = %user_agent,
            referer = %referer, origin = %origin, range = %range,
            content_type = %content_type, content_length = %content_length,
            header_count = headers.len(), headers = %headers_dump,
            "unhandled request"
        );
    } else {
        tracing::error!(
            reason, status, peer = %peer, method = %method, path = %safe_path,
            query_len, version = ?version, host = %host, user_agent = %user_agent,
            referer = %referer, origin = %origin, range = %range,
            content_type = %content_type, content_length = %content_length,
            header_count = headers.len(), headers = %headers_dump,
            "unhandled request"
        );
    }
}

pub(crate) fn active_direct_streams() -> u64 {
    ACTIVE_DIRECT_STREAMS.load(Ordering::Relaxed)
}

pub(crate) fn direct_stream_started() {
    ACTIVE_DIRECT_STREAMS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn direct_stream_ended() {
    ACTIVE_DIRECT_STREAMS
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
            Some(count.saturating_sub(1))
        })
        .ok();
}

/// Archived server logs older than this are deleted at startup; the
/// append-only current log and hourly JSONL otherwise grow without bound.
const LOG_RETENTION: std::time::Duration = std::time::Duration::from_hours(7 * 24);

fn is_prunable_log_file(
    file_name: &str,
    modified: Option<std::time::SystemTime>,
    cutoff: std::time::SystemTime,
) -> bool {
    // `server_current.log` is the live append target and is never pruned.
    if file_name == "server_current.log" {
        return false;
    }
    let extension = std::path::Path::new(file_name).extension();
    let is_archive = file_name.starts_with("server_")
        && extension.is_some_and(|ext| {
            ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("jsonl")
        });
    is_archive && modified.is_some_and(|time| time < cutoff)
}

fn prune_old_log_files(log_dir: &Path) {
    let Some(cutoff) = std::time::SystemTime::now().checked_sub(LOG_RETENTION) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(log_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
        if is_prunable_log_file(&file_name, modified, cutoff) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn open_log_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    // Logs can contain viewing history and local topology details;
    // keep them owner-only where the platform supports modes. The mode
    // only applies on creation, so existing files are tightened below.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

pub(crate) fn open_log_writers(log_dir: &Path) -> std::io::Result<LogWriters> {
    std::fs::create_dir_all(log_dir)?;
    prune_old_log_files(log_dir);

    let human_path = log_dir.join("server_current.log");
    let archive_path = log_dir.join(format!(
        "server_{}.log",
        Local::now().format("%Y-%m-%d_%H-%M-%S")
    ));
    let json_path = log_dir.join(format!(
        "server_{}.jsonl",
        Local::now().format("%Y-%m-%d_%H")
    ));

    let human_file = open_log_file(&human_path)?;
    let archive_file = open_log_file(&archive_path)?;
    let json_file = open_log_file(&json_path)?;

    let (human_writer, human_guard) = tracing_appender::non_blocking(human_file);
    let (archive_writer, archive_guard) = tracing_appender::non_blocking(archive_file);
    let (json_writer, json_guard) = tracing_appender::non_blocking(json_file);

    Ok(LogWriters {
        human_writer,
        archive_writer,
        json_writer,
        human_path,
        archive_path,
        json_path,
        guards: vec![human_guard, archive_guard, json_guard],
    })
}

pub(crate) fn store_log_guards(guards: Vec<WorkerGuard>) {
    let cell = &LOG_GUARDS;
    // Replacing drops (flushes) any previous guards.
    *cell
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(guards);
}

/// Mark shutdown in progress so `spawn_logged` cancellations from the
/// abort sweep do not read as failures.
pub(crate) fn begin_shutdown() {
    SHUTTING_DOWN.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Retain the stored guards for the process lifetime. The global
/// subscriber installed from these writers stays installed after a
/// server run ends (embedded/JNI hosts restart the server in-process),
/// so dropping the guards here would silently kill file logging for
/// every later run. The guards live in a static and are only dropped
/// when the owning process finishes; the writers keep draining their
/// queues into the files meanwhile.
pub(crate) fn flush_log_guards() {
    let _guard = LOG_GUARDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Deliberately retain the guards: see the doc comment above.
}

pub(crate) fn install_panic_hook(log_dir: &Path) {
    static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();
    if PANIC_HOOK_INSTALLED.set(()).is_err() {
        return;
    }
    // Mirror the client logger: with `panic=abort` the lossy async writer
    // may never drain, so the panic record is also appended synchronously.
    let panic_log_path = log_dir.join("server_current.log");

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let current_thread = std::thread::current();
        let thread_name = current_thread.name().unwrap_or("unnamed");
        let location = panic_info.location().map_or_else(
            || "unknown".to_string(),
            |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
        );
        let message = panic_message(panic_info);
        // The blocking variant is used here on purpose: a panic hook
        // cannot await (and may run while the runtime is aborting).
        let memory = crate::diagnostics::process_memory_snapshot_blocking();
        let backtrace = Backtrace::force_capture();

        tracing::error!(
            panic.message = %message,
            panic.location = %location,
            thread.name = %thread_name,
            thread.id = ?current_thread.id(),
            process.id = std::process::id(),
            uptime_secs = uptime_secs(),
            active_direct_streams = active_direct_streams(),
            rss_bytes = memory.rss_bytes,
            virtual_memory_bytes = memory.virtual_memory_bytes,
            backtrace = %backtrace,
            "process panic captured"
        );

        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_log_path)
        {
            use std::io::Write as _;
            let _ = writeln!(file, "PANIC: {message} at {location} thread={thread_name}");
            let _ = writeln!(file, "BACKTRACE:\n{backtrace}");
            let _ = file.flush();
        }

        previous(panic_info);
    }));
}

fn panic_message(panic_info: &std::panic::PanicHookInfo<'_>) -> String {
    if let Some(message) = panic_info.payload().downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = panic_info.payload().downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

pub(crate) fn spawn_logged<F>(name: &'static str, fut: F) -> JoinHandle<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        let joined = tokio::spawn(fut).await;
        match joined {
            Ok(()) => tracing::warn!(task = name, "long-running task returned"),
            Err(err) if err.is_panic() => {
                tracing::error!(task = name, error = %err, "long-running task panicked");
            }
            Err(err) if SHUTTING_DOWN.load(std::sync::atomic::Ordering::Relaxed) => {
                tracing::debug!(task = name, error = %err, "long-running task cancelled during shutdown");
            }
            Err(err) => tracing::warn!(task = name, error = %err, "long-running task cancelled"),
        }
    })
}

pub(crate) fn log_startup_context(
    config_dir: &Path,
    cache_dir: &Path,
    log_dir: &Path,
    human_log: &Path,
    archive_log: &Path,
    json_log: &Path,
) {
    let exe_path = std::env::current_exe()
        .map_or_else(|_| "unknown".to_owned(), |path| path_name_for_log(&path));
    let args = std::env::args().collect::<Vec<_>>();

    tracing::info!(
        server.version = env!("CARGO_PKG_VERSION"),
        git_sha = option_env!("GIT_SHA").unwrap_or("unknown"),
        process.id = std::process::id(),
        executable = %exe_path,
        config_dir = %path_name_for_log(config_dir),
        cache_dir = %path_name_for_log(cache_dir),
        log_dir = %path_name_for_log(log_dir),
        human_log = %path_name_for_log(human_log),
        archive_log = %path_name_for_log(archive_log),
        json_log = %path_name_for_log(json_log),
        // Flag names only: argument values can be paths or filter specs,
        // and a future token-bearing flag must not leak by default.
        arg_flags = ?arg_flags_for_log(&args),
        "server startup context"
    );
}

pub(crate) fn install_native_crash_handler(log_dir: &Path) {
    let crash_dir = log_dir.join("crashes");
    if let Err(err) = std::fs::create_dir_all(&crash_dir) {
        tracing::warn!(error = %err, path = %path_name_for_log(&crash_dir), "failed to create crash dump directory");
        return;
    }

    log_existing_crash_dumps(&crash_dir);

    #[cfg(windows)]
    // SAFETY: crash_dir is owned here and moved into the static set by
    // the installer before the filter is registered.
    unsafe {
        install_windows_exception_filter(crash_dir);
    }
}

fn log_existing_crash_dumps(crash_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(crash_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("dmp") {
            tracing::warn!(dump_path = %path_name_for_log(&path), "previous crash dump found");
        }
    }
}

#[cfg(windows)]
static WINDOWS_CRASH_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Installs the minidump exception filter.
///
/// # Safety
///
/// Must be called once, before any other thread can fault, so the
/// crash directory static is populated before the filter can run.
#[cfg(windows)]
unsafe fn install_windows_exception_filter(crash_dir: PathBuf) {
    use windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter;

    let _ = WINDOWS_CRASH_DIR.set(crash_dir);
    // SAFETY: `windows_exception_filter` has the required
    // `EXCEPTION_POINTERS` callback signature, and the crash-dir static
    // above is populated before registration.
    unsafe {
        SetUnhandledExceptionFilter(Some(windows_exception_filter));
    }
}

/// Writes a minidump for the current process, then executes the handler.
///
/// # Safety
///
/// Invoked by the OS with a valid `EXCEPTION_POINTERS` for the crashing
/// thread; the crash-dir static must have been populated first.
#[cfg(windows)]
unsafe extern "system" fn windows_exception_filter(
    exception_info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        System::{
            Diagnostics::Debug::{
                EXCEPTION_EXECUTE_HANDLER, MINIDUMP_EXCEPTION_INFORMATION,
                MiniDumpWithFullMemoryInfo, MiniDumpWithHandleData, MiniDumpWithThreadInfo,
                MiniDumpWithUnloadedModules, MiniDumpWriteDump,
            },
            Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId},
        },
    };

    if let Some(crash_dir) = WINDOWS_CRASH_DIR.get() {
        let path = crash_dir.join(format!(
            "server_{}_pid{}.dmp",
            Local::now().format("%Y-%m-%d_%H-%M-%S"),
            std::process::id()
        ));

        if let Ok(file) = std::fs::File::create(&path) {
            let exception = MINIDUMP_EXCEPTION_INFORMATION {
                // SAFETY: GetCurrentThreadId has no preconditions.
                ThreadId: unsafe { GetCurrentThreadId() },
                ExceptionPointers: exception_info.cast_mut(),
                ClientPointers: false.into(),
            };
            let dump_type = MiniDumpWithThreadInfo
                | MiniDumpWithUnloadedModules
                | MiniDumpWithFullMemoryInfo
                | MiniDumpWithHandleData;

            // SAFETY: GetCurrentProcess has no preconditions.
            let process = unsafe { GetCurrentProcess() };
            // SAFETY: GetCurrentProcessId has no preconditions.
            let pid = unsafe { GetCurrentProcessId() };
            // SAFETY: `exception` borrows the OS-supplied
            // EXCEPTION_POINTERS for this call only, and `file` is a
            // valid dump target owned by this frame.
            let result = unsafe {
                MiniDumpWriteDump(
                    process,
                    pid,
                    HANDLE(file.as_raw_handle()),
                    dump_type,
                    Some(&raw const exception),
                    None,
                    None,
                )
            };

            match result {
                Ok(()) => {
                    tracing::error!(dump_path = %path_name_for_log(&path), "native crash dump written");
                }
                Err(err) => {
                    tracing::error!(dump_path = %path_name_for_log(&path), error = %err, "failed to write native crash dump");
                }
            }
        }
    }

    EXCEPTION_EXECUTE_HANDLER
}

pub(crate) const MEMORY_SNAPSHOT_INTERVAL: Duration = Duration::from_secs(60);
pub(crate) const MEMORY_GROWTH_ALERT_BYTES: u64 = 128 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::{
        arg_flags_for_log, format_headers, is_prunable_log_file, strip_query, unhandled_level,
    };
    use std::time::{Duration, SystemTime};

    #[test]
    fn unhandled_queries_never_reach_the_log() {
        assert_eq!(
            strip_query("https://x.test/movie.m3u8?token=sekrit"),
            "https://x.test/movie.m3u8"
        );
        assert_eq!(
            unhandled_level(404),
            tracing::Level::WARN,
            "routine 404s must not flood ERROR"
        );
        assert_eq!(unhandled_level(405), tracing::Level::ERROR);

        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::REFERER,
            axum::http::HeaderValue::from_static("https://x.test/watch?authKey=sekrit"),
        );
        headers.insert(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer sekrit"),
        );
        let rendered = format_headers(&headers);
        assert!(
            !rendered.contains("sekrit"),
            "credential leaked: {rendered}"
        );
        assert!(rendered.contains("https://x.test/watch"), "{rendered}");
    }

    #[test]
    fn argv_values_are_dropped_only_flag_names_logged() {
        let args = vec![
            "server".to_owned(),
            "--log-level=debug".to_owned(),
            "/home/alice/movie.mkv".to_owned(),
        ];
        assert_eq!(arg_flags_for_log(&args), ["--log-level"]);
    }

    #[test]
    fn retention_prunes_only_stale_archives_never_the_current_log() {
        let now = SystemTime::now();
        let cutoff = now - super::LOG_RETENTION;
        let stale = cutoff - Duration::from_hours(24);
        let fresh = cutoff + Duration::from_hours(24);

        assert!(is_prunable_log_file(
            "server_2026-01-01_00-00-00.log",
            Some(stale),
            cutoff
        ));
        assert!(is_prunable_log_file(
            "server_2026-01-01_00.jsonl",
            Some(stale),
            cutoff
        ));
        assert!(!is_prunable_log_file(
            "server_2026-01-01_00-00-00.log",
            Some(fresh),
            cutoff
        ));
        assert!(!is_prunable_log_file(
            "server_current.log",
            Some(stale),
            cutoff
        ));
        assert!(!is_prunable_log_file("unrelated.txt", Some(stale), cutoff));
        assert!(!is_prunable_log_file(
            "server_2026-01-01_00-00-00.log",
            None,
            cutoff
        ));
    }
}
