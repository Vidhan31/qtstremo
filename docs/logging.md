# Logging

There are three log-like stores. Knowing which one you need is half the
battle:

| Store | Contents | Location |
|---|---|---|
| `stremio.log` (+ `stremio.prev.log`) | Desktop app: client-core, embedded server/enginefs, and (via the Qt message handler) all Qt/QML/C++ warnings | `<data-local>/stremio-native/logs/` — Linux: `~/.local/share/stremio-native/logs/` |
| Server logs | Standalone `stream-server` binary only: `server_current.log`, one archive per start (`server_<timestamp>.log`), hourly JSONL (`server_<hour>.jsonl`) | `<config-dir>/stremio-server/logs/` — Linux: `~/.config/stremio-server/logs/` |
| DB audit log | Settings changes made in the UI (last 10,000 rows in the Turso DB, shown at the top of the Settings log viewer) | inside the app database |

Crash artifacts (minidumps, `crash.log`) live next to `stremio.log` under
`logs/crashes/`. Dumps are full-memory images and can contain credentials;
never attach them to a public bug report. The diagnostics export
(`/diagnostics/export`) deliberately excludes them and redacts settings.

Retention: the desktop log keeps the current run plus one previous run
(`stremio.prev.log`, rotated at startup). Server archives and hourly JSONL
older than 7 days are pruned at startup.

## Choosing verbosity (profiles)

One spec works everywhere, with three spellings of the same knob:

```
--log-level=<spec>  >  STREMIO_LOG  >  RUST_LOG  >  info (default)
```

The spec is a tracing `EnvFilter`: a bare level, or per-target directives.

```bash
# Desktop app
stremio-qt --log-level=debug
STREMIO_LOG=enginefs=trace,client_core=debug stremio-qt

# Standalone server
stream-server --log-level=server=debug,enginefs=trace
STREMIO_LOG=debug stream-server
```

A target-only spec (`enginefs=trace`) keeps everything else at `info` —
the `info` default is prepended automatically unless your spec already
contains a bare level.

In the desktop app you can also change the level at runtime from
**Settings → Log level** (applies immediately, no restart). The standalone
server reads its spec at startup only.

Qt categories (`stremio.main`, `stremio.bridge`, …) are controlled with
`QT_LOGGING_RULES="stremio.*.debug=true
stremio.*.info=true
stremio.*.warning=true
stremio.*.critical=true"`, and are forwarded into the same
`stremio.log` file. Because forwarded messages pass through the Rust
tracing filter, a debug-level capture also needs a Rust filter that
permits debug messages, e.g. `STREMIO_LOG=debug`. When
`QT_LOGGING_RULES` is unset, it is seeded from
`STREMIO_LOG`/`RUST_LOG` for `stremio.*` categories.

> Note: release builds compile `debug!`/`trace!` callsites out entirely
> (`release_max_level_info`). To capture debug/trace logs, use a
> `dev`/`debugging` Cargo profile build.

`--profile[=ui|io|playback|full]` is **not** a log level: it enables the
Perfetto performance trace (`profile-trace.json`).

## What is safe to share

Logs are written to be shared in bug reports. URL query strings,
Authorization/Cookie headers, addon transport URLs (which embed API keys),
email local parts, user ids, and full local paths are redacted or reduced
(origin/file-basename/opaque tags) before they reach the file. Torrent
infohashes are logged as-is (needed for correlation) and reveal what was
watched/downloaded — keep that in mind before posting server logs publicly.
