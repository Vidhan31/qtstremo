#!/usr/bin/env bash
set -euo pipefail

# Stage a self-contained /app tree for Flatpak bundling from a built
# stremio-qt release binary, Qt 6.12 installation, and pinned libmpv prefix.

usage() {
  printf 'Usage: %s --binary PATH --qt-root DIR --mpv-dir DIR --output DIR\n' "$0" >&2
  exit 1
}

BINARY=""
QT_ROOT=""
MPV_DIR=""
OUTPUT_DIR=""

while (($# > 0)); do
  case "$1" in
    --binary)
      BINARY="$2"
      shift 2
      ;;
    --qt-root)
      QT_ROOT="$2"
      shift 2
      ;;
    --mpv-dir)
      MPV_DIR="$2"
      shift 2
      ;;
    --output)
      OUTPUT_DIR="$2"
      shift 2
      ;;
    *)
      usage
      ;;
  esac
done

if [[ -z "${BINARY}" || -z "${QT_ROOT}" || -z "${MPV_DIR}" || -z "${OUTPUT_DIR}" ]]; then
  usage
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

rm -rf "${OUTPUT_DIR}"
mkdir -p \
  "${OUTPUT_DIR}/bin" \
  "${OUTPUT_DIR}/lib/qt6/plugins" \
  "${OUTPUT_DIR}/lib/qt6/qml" \
  "${OUTPUT_DIR}/share/applications" \
  "${OUTPUT_DIR}/share/metainfo" \
  "${OUTPUT_DIR}/share/icons/hicolor/scalable/apps"

cp -L "${BINARY}" "${OUTPUT_DIR}/bin/stremio-qt"
chmod 0755 "${OUTPUT_DIR}/bin/stremio-qt"

cat >"${OUTPUT_DIR}/bin/qt.conf" <<'EOF'
[Paths]
Prefix = ..
Plugins = lib/qt6/plugins
Imports = lib/qt6/qml
QmlImports = lib/qt6/qml
EOF

# Copy libmpv shared libraries from the pinned prefix.
find "${MPV_DIR}/lib" -maxdepth 1 \( -name 'libmpv.so*' -o -name 'libplacebo.so*' \) -exec cp -a {} "${OUTPUT_DIR}/lib/" \;

# Copy Qt plugins needed for Wayland/X11 rendering, image formats, SVG icons, and TLS.
QT_PLUGIN_GROUPS=(
  platforms
  wayland-decoration-client
  wayland-graphics-integration-client
  wayland-shell-integration
  egldeviceintegrations
  xcbglintegrations
  platforminputcontexts
  imageformats
  iconengines
  tls
  networkinformation
)
for group in "${QT_PLUGIN_GROUPS[@]}"; do
  if [[ -d "${QT_ROOT}/plugins/${group}" ]]; then
    cp -a "${QT_ROOT}/plugins/${group}" "${OUTPUT_DIR}/lib/qt6/plugins/"
  fi
done

# Copy Qt QML modules used by the UI.
QT_QML_MODULES=(
  QtQuick
  QtQml
  QtCore
  Qt
)
for mod in "${QT_QML_MODULES[@]}"; do
  if [[ -d "${QT_ROOT}/qml/${mod}" ]]; then
    cp -a "${QT_ROOT}/qml/${mod}" "${OUTPUT_DIR}/lib/qt6/qml/"
  fi
done

# Copy Qt shared libraries that stremio-qt and the staged plugins/QML depend on.
# We run a fixed-point ldd closure and skip libraries provided by
# org.freedesktop.Platform//26.08 (glibc, GPU drivers, Wayland, X11, audio, etc.).
is_runtime_lib() {
  local base="$1"
  case "${base}" in
    linux-vdso.so* | ld-linux-*.so* | libc.so.* | libm.so.* | libdl.so.* | \
      libpthread.so.* | librt.so.* | libresolv.so.* | libutil.so.* | \
      libanl.so.* | libnsl.so.* | libcrypt.so.* | \
      libgcc_s.so.* | libstdc++.so.* | \
      libGL.so.* | libGLX.so.* | libGLdispatch.so.* | libEGL.so.* | \
      libGLESv2.so.* | libOpenGL.so.* | libvulkan.so.* | libdrm.so.* | \
      libdrm_*.so.* | libgbm.so.* | \
      libwayland-*.so.* | libX11*.so.* | libxcb*.so.* | libXext.so.* | \
      libXfixes.so.* | libXrender.so.* | libXrandr.so.* | libXcursor.so.* | \
      libXi.so.* | libXinerama.so.* | libXss.so.* | libXv.so.* | \
      libXau.so.* | libXdmcp.so.* | libICE.so.* | libSM.so.* | \
      libxkbcommon*.so.* | \
      libdbus-1.so.* | libglib-2.0.so.* | libgobject-2.0.so.* | \
      libgio-2.0.so.* | libgmodule-2.0.so.* | libgthread-2.0.so.* | \
      libfontconfig.so.* | libfreetype.so.* | libharfbuzz*.so.* | \
      libexpat.so.* | libz.so.* | libbz2.so.* | liblzma.so.* | libzstd.so.* | \
      libpng16.so.* | libjpeg.so.* | libwebp*.so.* | libtiff.so.* | \
      libasound.so.* | libpulse*.so.* | libpipewire-*.so.* | libjack.so.* | \
      libpcre2-*.so.* | libffi.so.* | libsystemd.so.* | libudev.so.* | \
      libcap.so.* | libblkid.so.* | libmount.so.* | libselinux.so.* | \
      libuuid.so.* | libgpg-error.so.* | libgcrypt.so.* | \
      libgmp.so.* | libtasn1.so.* | \
      libp11-kit.so.* | libidn2.so.* | libunistring.so.* | libgnutls.so.* | \
      libcurl.so.* | \
      libxml2.so.* | libsqlite3.so.* | libattr.so.* | libacl.so.* | \
      libseccomp.so.* | libaudit.so.* | libpam.so.* | \
      libnspr4.so* | libnss3.so* | libnssutil3.so* | libsmime3.so* | \
      libplds4.so* | libplc4.so* | \
      libopenal.so.* | libsndfile.so.* | libvorbis*.so.* | libogg.so.* | \
      libFLAC.so.* | libopus.so.* | libmpg123.so.* | libmp3lame.so.* | \
      libva*.so.* | libvdpau.so.* | \
      liblcms2.so.* | libfribidi.so.* | libthai.so.* | libdatrie.so.* | \
      libpixman-1.so.* | libcairo*.so.* | libpango*.so.* | \
      libgdk_pixbuf-2.0.so.* | libatk-*.so.* | libepoxy.so.* | \
      libvpx.so.* | libdav1d.so.* | libaom.so.* | \
      libsvt-av1*.so.* | \
      libspeex.so.* | libsamplerate.so.* | \
      libgraphite2.so.* | libb2.so.* | libbrotli*.so.* | \
      libcups.so.* | libavahi-*.so.* | libproxy.so.* | \
      libgstreamer-*.so.* | libgst*.so.* | libelf.so.* | libdw.so.* | \
      libtinfo.so.* | libncurses*.so.* | libreadline.so.* | \
      libjson-c.so.* | libusb-1.0.so.* | libmtdev.so.* | \
      libinput.so.* | libevdev.so.* | libgudev-1.0.so.* | libwacom.so.* | \
      libmd.so.* | libbsd.so.* | libssh2.so.* | libnghttp2.so.* | \
      libnghttp3.so.* | libngtcp2*.so.* | libpsl.so.* | \
      libopenjp2.so.* | librsvg-2.so.* | \
      libdouble-conversion.so.* | \
      libXcomposite.so.* | libXdamage.so.* | libXtst.so.* | \
      libxshmfence.so.*)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

export LD_LIBRARY_PATH="${QT_ROOT}/lib:${MPV_DIR}/lib:${OUTPUT_DIR}/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}"

# Fixed-point resolution: keep scanning until no new libraries are copied.
declare -A SEEN_LIBS=()
for _pass in 1 2 3 4 5; do
  copied=0
  while IFS= read -r -d '' elf; do
    while IFS= read -r line; do
      # Parse lines like: "libQt6Core.so.6 => /opt/qt/6.12.1/gcc_64/lib/libQt6Core.so.6 (0x...)"
      if [[ "${line}" =~ =\>[[:space:]]+(/[^[:space:]]+) ]]; then
        lib_path="${BASH_REMATCH[1]}"
        lib_base="$(basename "${lib_path}")"
        if [[ -n "${SEEN_LIBS[${lib_base}]:-}" ]]; then
          continue
        fi
        SEEN_LIBS["${lib_base}"]=1
        # Always bundle Qt6 libraries (including any Qt6 private libs) and
        # anything not in the Freedesktop 26.08 base runtime allowlist.
        if [[ "${lib_base}" == libQt6* ]] || ! is_runtime_lib "${lib_base}"; then
          if [[ -e "${lib_path}" && ! -e "${OUTPUT_DIR}/lib/${lib_base}" ]]; then
            cp -L "${lib_path}" "${OUTPUT_DIR}/lib/${lib_base}"
            copied=1
          fi
        fi
      fi
    done < <(ldd "${elf}" 2>/dev/null || true)
  done < <(find "${OUTPUT_DIR}/bin" "${OUTPUT_DIR}/lib" -type f \( -name 'stremio-qt' -o -name '*.so*' \) -print0)

  if [[ "${copied}" -eq 0 ]]; then
    break
  fi
done

# Patch RPATH/RUNPATH on the main binary and every staged shared object
# (including Qt plugins and QML modules under lib/qt6/**) so they resolve back
# to lib/ without relying on LD_LIBRARY_PATH or stale ../../lib paths.
if ! command -v patchelf >/dev/null 2>&1; then
  printf 'Error: patchelf is required to stage a relocatable Flatpak payload\n' >&2
  exit 1
fi
patchelf --set-rpath "\$ORIGIN/../lib" "${OUTPUT_DIR}/bin/stremio-qt"
lib_root="${OUTPUT_DIR}/lib"
while IFS= read -r -d '' so; do
  if patchelf --print-rpath "${so}" >/dev/null 2>&1; then
    rel="$(realpath --relative-to="$(dirname "${so}")" "${lib_root}")"
    if [[ "${rel}" == "." ]]; then
      target="\$ORIGIN"
    else
      target="\$ORIGIN/${rel}"
    fi
    cur="$(patchelf --print-rpath "${so}")"
    new_rpath="${target}"
    if [[ -n "${cur}" ]]; then
      IFS=':' read -ra parts <<<"${cur}"
      for p in "${parts[@]}"; do
        case "${p}" in
          "" | "${target}" | "\$ORIGIN/../../lib" | "\$ORIGIN/../lib" | /opt/qt/*) ;;
          *) new_rpath="${new_rpath}:${p}" ;;
        esac
      done
    fi
    patchelf --set-rpath "${new_rpath}" "${so}"
  fi
done < <(find "${lib_root}" -type f -name '*.so*' -print0)

# Desktop integration files.
install -m 0644 "${SCRIPT_DIR}/com.stremio.StremioNative.desktop" \
  "${OUTPUT_DIR}/share/applications/com.stremio.StremioNative.desktop"
install -m 0644 "${SCRIPT_DIR}/com.stremio.StremioNative.metainfo.xml" \
  "${OUTPUT_DIR}/share/metainfo/com.stremio.StremioNative.metainfo.xml"
install -m 0644 "${REPO_ROOT}/qt/assets/images/stremio-logo.svg" \
  "${OUTPUT_DIR}/share/icons/hicolor/scalable/apps/com.stremio.StremioNative.svg"

echo "Staged Flatpak payload at ${OUTPUT_DIR}"
echo "Top-level size:"
du -sh "${OUTPUT_DIR}" "${OUTPUT_DIR}/bin" "${OUTPUT_DIR}/lib"
echo "Bundled libraries count: $(find "${OUTPUT_DIR}/lib" -maxdepth 1 -name '*.so*' | wc -l)"
