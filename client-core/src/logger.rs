use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt;
use tracing_subscriber::prelude::*;

use crate::paths::AppPaths;
use crate::performance::ProfileConfig;

const BARE_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

/// Precedence: `--log-level` > `STREMIO_LOG` > `RUST_LOG` > `info`.
/// Blank values at every level fall through to the next.
fn resolve_log_spec(
    cli: Option<&str>,
    stremio_log: Option<&str>,
    rust_log: Option<&str>,
) -> String {
    [cli, stremio_log, rust_log]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map_or_else(|| "info".to_owned(), ToOwned::to_owned)
}

/// `EnvFilter::new("enginefs=trace")` demotes every unmatched target to
/// ERROR. Prepending a bare `info` unless the spec already has a global
/// level keeps the historical default identical in both processes.
fn normalize_log_spec(spec: &str) -> String {
    let has_global_level = spec
        .split(',')
        .any(|directive| BARE_LEVELS.contains(&directive.trim().to_ascii_lowercase().as_str()));
    if spec.trim().is_empty() || has_global_level {
        if spec.trim().is_empty() {
            "info".to_owned()
        } else {
            spec.to_owned()
        }
    } else {
        format!("info,{spec}")
    }
}

fn build_env_filter(spec: &str) -> EnvFilter {
    EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .parse_lossy(normalize_log_spec(spec))
}

/// The current run gets `stremio.log`; the previous run survives one restart
/// as `stremio.prev.log` (the log a crash in that run pointed at is usually
/// requested afterwards). Anything older is dropped.
fn rotate_previous_log(log_path: &Path) {
    let Some(dir) = log_path.parent() else {
        return;
    };
    let previous = dir.join("stremio.prev.log");
    let _ = std::fs::remove_file(&previous);
    if log_path.exists() {
        let _ = std::fs::rename(log_path, &previous);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&previous, std::fs::Permissions::from_mode(0o600));
        }
    }
}

type LogFilterSetter = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

pub struct LoggerGuards {
    _crash_reporter: Option<crate::crash_handler::CrashReporter>,
    _file_guard: tracing_appender::non_blocking::WorkerGuard,
    log_path: std::path::PathBuf,
    #[cfg(any(debug_assertions, feature = "profiling"))]
    _chrome_guard: Option<tracing_chrome::FlushGuard>,
    set_log_filter: LogFilterSetter,
    log_spec: Arc<std::sync::Mutex<String>>,
}

impl LoggerGuards {
    /// Replace the runtime filter (e.g. from a Settings log-level control).
    /// Invalid directives are ignored by `parse_lossy`, matching startup.
    pub fn set_log_level(&self, spec: &str) -> Result<(), String> {
        (self.set_log_filter)(spec)
    }

    /// Synchronously append one line to the log file. Used for fatal Qt
    /// messages: the process aborts right after the message handler
    /// returns, so the non-blocking writer's queue may never drain and
    /// guard-drop flushing never happens.
    pub fn append_emergency_log_line(&self, line: &str) {
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
        {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }

    /// The spec currently in effect (startup resolution or last set).
    pub fn log_spec(&self) -> String {
        self.log_spec
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl_opaque_debug!(LoggerGuards);

/// Append panics synchronously to the log file. This preserves the failure
/// even when a release build aborts before the non-blocking writer can
/// drain its queue.
fn install_sync_panic_hook(log_path: &Path) {
    let panic_log_path = log_path.to_path_buf();
    let default_panic_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(panic = %panic_info, %backtrace, "uncaught panic");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_log_path)
        {
            let _ = writeln!(file, "PANIC: {panic_info}");
            let _ = writeln!(file, "BACKTRACE:\n{backtrace}");
            let _ = file.flush();
        }
        default_panic_hook(panic_info);
    }));
}

pub fn init_logger(profile: &ProfileConfig, paths: &AppPaths) -> anyhow::Result<LoggerGuards> {
    let log_path = paths.logs().join("stremio.log");
    rotate_previous_log(&log_path);
    let mut log_options = std::fs::OpenOptions::new();
    log_options.write(true).create(true).truncate(true);
    // Logs can contain viewing history; keep the file owner-only on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        log_options.mode(0o600);
    }
    let log_file = log_options.open(&log_path)?;
    let (file_writer, file_guard) = tracing_appender::non_blocking(log_file);

    let spec = resolve_log_spec(
        profile.log_level.as_deref(),
        std::env::var("STREMIO_LOG").ok().as_deref(),
        std::env::var("RUST_LOG").ok().as_deref(),
    );
    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(std::io::stderr.and(file_writer))
        .with_filter(build_env_filter(&spec));
    let (reload_layer, reload_handle) = tracing_subscriber::reload::Layer::new(fmt_layer);
    let log_spec = Arc::new(std::sync::Mutex::new(spec.clone()));
    let set_log_filter: LogFilterSetter = {
        let log_spec = Arc::clone(&log_spec);
        Arc::new(move |next: &str| {
            reload_handle
                .modify(|layer| *layer.filter_mut() = build_env_filter(next))
                .map_err(|error| error.to_string())?;
            next.clone_into(
                &mut log_spec
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            Ok(())
        })
    };

    #[cfg(any(debug_assertions, feature = "profiling"))]
    let (chrome_layer, chrome_guard) = if profile.mode.enabled() {
        let output = profile
            .output
            .clone()
            .unwrap_or_else(|| paths.logs().join("profile-trace.json"));
        if let Some(parent) = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let builder = tracing_chrome::ChromeLayerBuilder::new()
            .include_args(true)
            .include_locations(false)
            .writer(std::fs::File::create(output)?);
        let (layer, guard) = builder.build();
        let mode = profile.mode;
        let layer = layer.with_filter(tracing_subscriber::filter::filter_fn(move |metadata| {
            mode.includes_target(metadata.target())
        }));
        (Some(layer), Some(guard))
    } else {
        (None, None)
    };

    #[cfg(any(debug_assertions, feature = "profiling"))]
    tracing_subscriber::registry()
        .with(reload_layer)
        .with(chrome_layer)
        .init();

    #[cfg(not(any(debug_assertions, feature = "profiling")))]
    tracing_subscriber::registry().with(reload_layer).init();

    install_sync_panic_hook(&log_path);

    let crash_reporter = match crate::crash_handler::init_crash_handler(paths.logs()) {
        Ok(reporter) => Some(reporter),
        Err(error) => {
            tracing::error!(%error, "failed to initialize out-of-process crash reporting");
            None
        }
    };
    tracing::info!(path = %core_env::path_for_log(&log_path), filter = %spec, "file logging initialized");
    if profile.mode.enabled() {
        let output = profile
            .output
            .clone()
            .unwrap_or_else(|| paths.logs().join("profile-trace.json"));
        tracing::info!(mode = ?profile.mode, output = %core_env::path_for_log(&output), "performance profiling enabled");
        tracing::info!(
            "Drag and drop the trace file into https://ui.perfetto.dev to view the visual timeline."
        );
    }

    Ok(LoggerGuards {
        _crash_reporter: crash_reporter,
        _file_guard: file_guard,
        log_path,
        #[cfg(any(debug_assertions, feature = "profiling"))]
        _chrome_guard: chrome_guard,
        set_log_filter,
        log_spec,
    })
}

#[cfg(test)]
mod tests {
    use super::{build_env_filter, normalize_log_spec, resolve_log_spec, rotate_previous_log};

    #[test]
    fn log_spec_precedence_is_cli_then_stremio_then_rust_log() {
        assert_eq!(
            resolve_log_spec(Some("debug"), Some("warn"), Some("trace")),
            "debug"
        );
        assert_eq!(resolve_log_spec(None, Some("warn"), Some("trace")), "warn");
        assert_eq!(resolve_log_spec(None, None, Some("trace")), "trace");
        assert_eq!(resolve_log_spec(Some("  "), Some(""), None), "info");
    }

    #[test]
    fn target_only_specs_keep_the_info_default_for_everything_else() {
        assert_eq!(normalize_log_spec("enginefs=trace"), "info,enginefs=trace");
        assert_eq!(normalize_log_spec("debug"), "debug");
        assert_eq!(normalize_log_spec(""), "info");
        let rendered = format!("{}", build_env_filter("enginefs=trace"));
        assert!(rendered.contains("info"), "{rendered}");
        assert!(rendered.contains("enginefs=trace"), "{rendered}");
    }

    #[test]
    fn rotation_keeps_exactly_one_previous_run() {
        let dir = std::env::temp_dir().join(format!("stremio-log-rotate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let current = dir.join("stremio.log");
        std::fs::write(&current, "run one").expect("write current");
        rotate_previous_log(&current);
        assert_eq!(
            std::fs::read_to_string(dir.join("stremio.prev.log")).expect("prev log"),
            "run one"
        );
        std::fs::write(&current, "run two").expect("write current again");
        rotate_previous_log(&current);
        assert_eq!(
            std::fs::read_to_string(dir.join("stremio.prev.log")).expect("prev log replaced"),
            "run two"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
