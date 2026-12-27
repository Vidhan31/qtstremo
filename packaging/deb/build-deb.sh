#!/usr/bin/env bash
set -euo pipefail

# Build a Debian (.deb) package from the staged payload produced by
# packaging/flatpak/stage-flatpak.sh. Qt 6.12, pinned libmpv, and any
# non-system shared libraries live under /opt/stremio-qt; low-level system
# libraries remain dynamically linked against the host distribution.

usage() {
  printf 'Usage: %s --stage DIR --version VER --output-dir DIR [--arch ARCH]\n' "$0" >&2
  exit 1
}

STAGE_DIR=""
APP_VERSION=""
OUTPUT_DIR=""
DEB_ARCH="amd64"
EXTRA_DEPENDS=""

while (($# > 0)); do
  case "$1" in
    --stage)
      STAGE_DIR="$2"
      shift 2
      ;;
    --version)
      APP_VERSION="$2"
      shift 2
      ;;
    --output-dir)
      OUTPUT_DIR="$2"
      shift 2
      ;;
    --arch)
      DEB_ARCH="$2"
      shift 2
      ;;
    --extra-depends)
      EXTRA_DEPENDS="$2"
      shift 2
      ;;
    *)
      usage
      ;;
  esac
done

if [[ -z "${STAGE_DIR}" || -z "${APP_VERSION}" || -z "${OUTPUT_DIR}" ]]; then
  usage
fi

if [[ ! -x "${STAGE_DIR}/bin/stremio-qt" ]]; then
  printf 'Error: missing executable %s/bin/stremio-qt\n' "${STAGE_DIR}" >&2
  exit 1
fi

# Debian versions use '~' instead of '-' for pre-release suffixes.
DEB_VERSION="${APP_VERSION//-/\~}"
PKG_NAME="stremio-qt"
PKG_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/stremio-deb.XXXXXX")"
trap 'rm -rf "${PKG_ROOT}"' EXIT

mkdir -p \
  "${PKG_ROOT}/DEBIAN" \
  "${PKG_ROOT}/opt/stremio-qt" \
  "${PKG_ROOT}/usr/bin" \
  "${PKG_ROOT}/usr/share/applications" \
  "${PKG_ROOT}/usr/share/metainfo" \
  "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps" \
  "${PKG_ROOT}/usr/share/doc/${PKG_NAME}" \
  "${OUTPUT_DIR}"

cp -a "${STAGE_DIR}/bin" "${PKG_ROOT}/opt/stremio-qt/"
cp -a "${STAGE_DIR}/lib" "${PKG_ROOT}/opt/stremio-qt/"
if command -v patchelf >/dev/null 2>&1; then
  patchelf --set-rpath "\$ORIGIN/../lib" "${PKG_ROOT}/opt/stremio-qt/bin/stremio-qt"
  lib_root="${PKG_ROOT}/opt/stremio-qt/lib"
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
fi

# Move desktop integration files to standard FHS locations.
install -m 0644 "${STAGE_DIR}/share/applications/com.stremio.StremioNative.desktop" \
  "${PKG_ROOT}/usr/share/applications/com.stremio.StremioNative.desktop"
install -m 0644 "${STAGE_DIR}/share/metainfo/com.stremio.StremioNative.metainfo.xml" \
  "${PKG_ROOT}/usr/share/metainfo/com.stremio.StremioNative.metainfo.xml"
install -m 0644 "${STAGE_DIR}/share/icons/hicolor/scalable/apps/com.stremio.StremioNative.svg" \
  "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps/com.stremio.StremioNative.svg"

ln -s /opt/stremio-qt/bin/stremio-qt "${PKG_ROOT}/usr/bin/stremio-qt"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

# Debian copyright file (required by lintian).
cat >"${PKG_ROOT}/usr/share/doc/${PKG_NAME}/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: stremio-qt
Source: https://github.com/Vidhan31/qtstremo

Files: *
Copyright: Stremio contributors
License: GPL-3.0-only
 On Debian systems, the full text of the GNU General Public License version 3
 can be found in `/usr/share/common-licenses/GPL-3'.
EOF
chmod 0644 "${PKG_ROOT}/usr/share/doc/${PKG_NAME}/copyright"

if [[ -f "${REPO_ROOT}/LICENSE" ]]; then
  install -m 0644 "${REPO_ROOT}/LICENSE" "${PKG_ROOT}/usr/share/doc/${PKG_NAME}/LICENSE"
fi

# Compute the exact minimum glibc version required by the packaged binaries
# instead of hardcoding a stale lower bound.
MIN_GLIBC=""
if command -v objdump >/dev/null 2>&1; then
  MIN_GLIBC="$(
    find "${PKG_ROOT}/opt/stremio-qt/bin" "${PKG_ROOT}/opt/stremio-qt/lib" -type f \( -name 'stremio-qt' -o -name '*.so*' \) -print0 \
      | xargs -0 -r objdump -T 2>/dev/null \
      | grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' \
      | sed 's/^GLIBC_//' \
      | sort -uV \
      | tail -n 1 || true
  )"
fi
MIN_GLIBC="${MIN_GLIBC:-2.38}"

INSTALLED_SIZE="$(du -sk "${PKG_ROOT}" --exclude="${PKG_ROOT}/DEBIAN" | awk '{print $1}')"

cat >"${PKG_ROOT}/DEBIAN/control" <<EOF
Package: ${PKG_NAME}
Version: ${DEB_VERSION}-1
Section: video
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_SIZE}
Maintainer: Vidhan31 <rautvidhan31@gmail.com>
Homepage: https://github.com/Vidhan31/qtstremo
Depends: libc6 (>= ${MIN_GLIBC}),
 libgcc-s1,
 libstdc++6,
 libdbus-1-3,
 libegl1,
 libfontconfig1,
 libfreetype6,
 libgl1,
 libglib2.0-0t64 | libglib2.0-0,
 libharfbuzz0b,
 libopengl0,
 libpulse0,
 libvulkan1,
 libwayland-client0,
 libwayland-cursor0,
 libwayland-egl1,
 libx11-6,
 libx11-xcb1,
 libxcb-cursor0,
 libxcb-glx0,
 libxcb-icccm4,
 libxcb-image0,
 libxcb-keysyms1,
 libxcb-randr0,
 libxcb-render-util0,
 libxcb-shape0,
 libxcb-shm0,
 libxcb-sync1,
 libxcb-xfixes0,
 libxcb-xkb1,
 libxcb1,
 libxkbcommon-x11-0,
 libxkbcommon0,
 zlib1g,
 libzstd1,
 libshaderc1,
 libmujs3,
 hicolor-icon-theme${EXTRA_DEPENDS:+,
 ${EXTRA_DEPENDS}}
Recommends: libpipewire-0.3-0t64 | libpipewire-0.3-0,
 libva2,
 libva-drm2,
 libsecret-1-0
Description: Native Qt desktop client for Stremio
 A native desktop client for Stremio built with Qt 6.12, Rust, and embedded
 libmpv playback. Bundles only Qt 6.12 runtime libraries and pinned libmpv
 under /opt/stremio-qt while using host system libraries.
EOF

install -m 0755 "${SCRIPT_DIR}/postinst" "${PKG_ROOT}/DEBIAN/postinst"
install -m 0755 "${SCRIPT_DIR}/postrm" "${PKG_ROOT}/DEBIAN/postrm"

DEB_FILE="${OUTPUT_DIR}/${PKG_NAME}_${DEB_VERSION}-1_${DEB_ARCH}.deb"
dpkg-deb --root-owner-group --build -Zxz "${PKG_ROOT}" "${DEB_FILE}"

echo "Built Debian package: ${DEB_FILE}"
ls -lh "${DEB_FILE}"
