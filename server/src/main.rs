//! Standalone Stremio streaming server binary.

use fslock::LockFile;
use stream_server::{ServerConfig, run};

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[expect(
    clippy::print_stderr,
    reason = "Binary exits before tracing is initialized"
)]
fn main() -> anyhow::Result<()> {
    // `--log-level <spec>` / `--log-level=<spec>`: the server resolves
    // STREMIO_LOG > RUST_LOG > default, so hand the flag over as the
    // highest-precedence variable before anything initializes logging.
    let mut args = std::env::args().skip(1).peekable();
    while let Some(arg) = args.next() {
        let value = if arg == "--log-level" {
            args.next()
        } else {
            arg.strip_prefix("--log-level=").map(ToOwned::to_owned)
        };
        if let Some(value) = value
            && !value.trim().is_empty()
        {
            // SAFETY: this runs at process start, before the runtime or
            // any other thread exists, so no concurrent env access is possible.
            unsafe { std::env::set_var("STREMIO_LOG", value) };
        }
    }

    let lock_path = std::env::temp_dir().join("stream-server.lock");
    let mut lockfile = LockFile::open(&lock_path)?;
    if !lockfile.try_lock()? {
        eprintln!("Exiting, another instance is running.");
        return Ok(());
    }

    let runtime = tokio::runtime::Runtime::new()?;
    let (_shutdown_tx, shutdown_rx) = tokio::sync::mpsc::channel(1);
    runtime.block_on(run(ServerConfig::binary_default(), shutdown_rx, None))?;
    Ok(())
}
