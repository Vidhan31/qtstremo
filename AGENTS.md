# Architectural boundaries

- Prioritize Windows and Linux Wayland for now.
- The server subsystem is a Rust rewrite of `server.js`, split into three crates:
  - `server/`: HTTP server, Axum routes, local addon indexing, and casting.
  - `enginefs/`: Torrent streaming engine, libtorrent alerts, piece caching, and transcoding.
  - `bindings/`: Native C++ FFI bridges for `libtorrent-sys`, `async-rar`, and `async-sevenz`.
- The desktop client splits logic and UI across three directories:
  - `client-core/`: Application state, session lifecycle, models, playback orchestration, storage, and UI event definitions. Put all non-UI state and business logic here, free of UI toolkit and FFI glue.
  - `qt-bridge/`: Rust `cxx` FFI bridge connecting `client-core/` and `qt/` as a `staticlib` and `lib`.
  - `qt/`: Qt 6.12 QML and C++ frontend. CMake is the build authority, and Corrosion drives Cargo for `qt-bridge`.
- Follow the `stremio-build` skill for all builds, checks, and tests.
- Prefer `QtQuick.Templates` over `QtQuick.Controls`.
- Runtime logs are written to `~/.local/share/stremio-native/logs/stremio.log` on Linux. Verbosity: `--log-level` > `STREMIO_LOG` > `RUST_LOG` > `info`. One previous run is kept as `stremio.prev.log`. Never log URL query strings, credentials, full local paths, or `{:?}` dumps of credential-bearing structs — use the `core-env` redaction helpers (`sanitized_url_for_log`, `path_for_log`, `opaque_id_tag`).
- Video player integration is not a priority right now. It's for the last.
- We don't have any users so don't worry about backward compatibility with respect to our app. Compatibility with upstream is still required.
- Use /websites/doc_qt_io_qt-6 for Context7 query-docs
- Keep Windows/MSVC CI green from Linux: never mark QML-registered C++ classes (`QML_ELEMENT`, `QML_SINGLETON`, `QML_ATTACHED`, `QML_NAMED_ELEMENT`) as `final` (breaks `QQmlElement<T>` on MSVC, enforced by `qt/scripts/check-style.sh`), and pair `#[expect(...)]` attributes with the same `#[cfg(...)]` condition when the guarded code is platform-specific (unfulfilled expectations fail `-D warnings` on Windows).
