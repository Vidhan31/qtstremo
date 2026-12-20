#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

QT_VERSION="6.12.1"
QT_PREFIX="/opt/qt"
QT_SDK_DIR="${QT_PREFIX}/${QT_VERSION}/gcc_64"
QT_COMPLETE_MARKER="${QT_SDK_DIR}/.stremio-complete"
AQTINSTALL_VERSION="3.3.0"

VCPKG_ROOT="/opt/vcpkg"
VCPKG_COMMIT="84bab45d415d22042bd0b9081aea57f362da3f35"
VCPKG_INSTALLED_DIR="${VCPKG_ROOT}/installed"
VCPKGRS_TRIPLET="x64-linux-release"

MPV_PREFIX="/opt/stremio-mpv"
LIBPLACEBO_REPOSITORY="https://github.com/haasn/libplacebo.git"
LIBPLACEBO_COMMIT="4cae5a1bdc32084b4757eca9906433d56f3aa3d4"
MPV_REPOSITORY="https://github.com/mpv-player/mpv.git"
MPV_COMMIT="ec87451370bfe19ad36976bc27658cce1648828d"
MPV_PIN_FILE="${MPV_PREFIX}/.pin"
EXPECTED_MPV_PIN="$(printf 'libplacebo=%s\nmpv=%s\nfeatures=ubuntu24-static-pl-hidden-rpath=1\n' "$LIBPLACEBO_COMMIT" "$MPV_COMMIT")"

JUST_VERSION="1.40.0"

SUDO=""
if [[ "$(id -u)" -ne 0 ]] && command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
fi

# Strip non-interactive early-return guard from ~/.bashrc so BASH_ENV exports apply.
if [[ -f "${HOME}/.bashrc" ]]; then
    sed -i '/case \$- in/,/esac/d' "${HOME}/.bashrc" 2>/dev/null || true
fi

ensure_bashrc_line() {
    local line="$1"
    touch "${HOME}/.bashrc"
    grep -qxF "$line" "${HOME}/.bashrc" || printf '%s\n' "$line" >> "${HOME}/.bashrc"
}

export PATH="${HOME}/.local/bin:${VCPKG_ROOT}:${PATH}"
export STREMIO_IN_ENV_NATIVE=1
export VCPKG_ROOT
export VCPKG_INSTALLED_DIR
export VCPKGRS_TRIPLET
export STREMIO_MPV_DIR="$MPV_PREFIX"
export PKG_CONFIG_PATH="${MPV_PREFIX}/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export QT_DIR="$QT_SDK_DIR"

ensure_bashrc_line 'export PATH="$HOME/.local/bin:/opt/vcpkg:$PATH"'
ensure_bashrc_line 'export STREMIO_IN_ENV_NATIVE=1'
ensure_bashrc_line 'export VCPKG_ROOT=/opt/vcpkg'
ensure_bashrc_line 'export VCPKG_INSTALLED_DIR=/opt/vcpkg/installed'
ensure_bashrc_line 'export VCPKGRS_TRIPLET=x64-linux-release'
ensure_bashrc_line 'export STREMIO_MPV_DIR=/opt/stremio-mpv'
ensure_bashrc_line 'export PKG_CONFIG_PATH="/opt/stremio-mpv/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"'
ensure_bashrc_line "export QT_DIR=${QT_SDK_DIR}"

# 1. Install Ubuntu build dependencies if missing.
APT_PACKAGES=(
    autoconf automake build-essential ca-certificates ccache clang clang-format clang-tools
    cmake curl git glslang-dev libarchive-dev libasound2-dev libass-dev libavcodec-dev
    libavdevice-dev libavfilter-dev libavformat-dev libavutil-dev libclang-dev
    libcurl4-openssl-dev libdrm-dev libegl-dev libffmpeg-nvenc-dev libfontconfig-dev
    libfreetype-dev libgbm-dev libgl-dev libglib2.0-dev liblcms2-dev libluajit-5.1-dev
    libmujs-dev libpipewire-0.3-dev libpulse-dev libshaderc-dev libssl-dev libswresample-dev
    libswscale-dev libuchardet-dev libva-dev libvulkan-dev libwayland-dev libx11-dev
    libxcb-cursor-dev libxcb-icccm4-dev libxcb-image0-dev libxcb-keysyms1-dev
    libxcb-randr0-dev libxcb-render-util0-dev libxcb-shape0-dev libxcb-util-dev
    libxcb-xfixes0-dev libxcb-xinerama0-dev libxcb-xkb-dev libxcb1-dev libxext-dev
    libxfixes-dev libxkbcommon-dev libxkbcommon-x11-dev libxpresent-dev libxrandr-dev
    libxss-dev libxv-dev libxxhash-dev libzimg-dev meson mold ninja-build perl pkg-config
    python3 python3-jinja2 python3-pip tar unzip wayland-protocols xz-utils zip zstd
)

missing_apt=()
for pkg in "${APT_PACKAGES[@]}"; do
    if ! dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null | grep -q "install ok installed"; then
        missing_apt+=("$pkg")
    fi
done

if ((${#missing_apt[@]} > 0)); then
    $SUDO apt-get update -qq
    DEBIAN_FRONTEND=noninteractive $SUDO apt-get install -y --no-install-recommends "${missing_apt[@]}"
fi

# 2. Initialize git submodules.
git submodule update --init --recursive --depth 1

# 3. Install just and cargo-nextest into ~/.local/bin.
mkdir -p "${HOME}/.local/bin"
if ! command -v just >/dev/null 2>&1; then
    curl -fsSL "https://github.com/casey/just/releases/download/${JUST_VERSION}/just-${JUST_VERSION}-x86_64-unknown-linux-musl.tar.gz" \
        | tar -xz -C "${HOME}/.local/bin" just
fi
if ! command -v cargo-nextest >/dev/null 2>&1; then
    curl -fsSL "https://get.nexte.st/latest/linux" | tar -xz -C "${HOME}/.local/bin"
fi

# 4. Install Qt 6.12.1 SDK into /opt/qt via aqtinstall.
if [[ ! -f "$QT_COMPLETE_MARKER" ]] || [[ ! -f "${QT_SDK_DIR}/lib/cmake/Qt6/Qt6Config.cmake" ]]; then
    $SUDO mkdir -p "$QT_PREFIX"
    $SUDO chown "$(id -u):$(id -g)" "$QT_PREFIX"
    uvx --from "aqtinstall==${AQTINSTALL_VERSION}" aqt install-qt \
        linux desktop "$QT_VERSION" linux_gcc_64 \
        -O "$QT_PREFIX" -m qtshadertools qtimageformats qttasktree
    touch "$QT_COMPLETE_MARKER"
fi

# 5. Bootstrap pinned vcpkg and install manifest dependencies.
if [[ ! -x "${VCPKG_ROOT}/vcpkg" ]]; then
    $SUDO mkdir -p "$VCPKG_ROOT"
    $SUDO chown "$(id -u):$(id -g)" "$VCPKG_ROOT"
    git clone https://github.com/microsoft/vcpkg.git "$VCPKG_ROOT"
    git -C "$VCPKG_ROOT" checkout "$VCPKG_COMMIT"
    "${VCPKG_ROOT}/bootstrap-vcpkg.sh" -disableMetrics
fi

if [[ ! -f "${VCPKG_INSTALLED_DIR}/${VCPKGRS_TRIPLET}/lib/pkgconfig/libtorrent-rasterbar.pc" ]]; then
    mkdir -p "${VCPKG_INSTALLED_DIR}/vcpkg"
    "${VCPKG_ROOT}/vcpkg" install \
        --x-install-root="$VCPKG_INSTALLED_DIR" \
        --x-buildtrees-root="${VCPKG_ROOT}/downloads/buildtrees" \
        --triplet="$VCPKGRS_TRIPLET" \
        --overlay-triplets="${REPO_ROOT}/triplets" \
        --overlay-ports="${REPO_ROOT}/vcpkg-overlays"
fi

# 6. Build pinned libplacebo + libmpv into /opt/stremio-mpv.
# Ubuntu 24.04 ships libcurl without HTTP3 (unused since -Dlibcurl=disabled),
# wayland-client 1.22 (<1.23), and vulkan 1.3 (<1.4.309), so those features are
# disabled/auto-detected here while keeping libmpv 2.7.0 + libplacebo static.
if [[ ! -e "${MPV_PREFIX}/lib/libmpv.so" ]] \
    || [[ ! -e "${MPV_PREFIX}/lib/libplacebo.a" ]] \
    || [[ ! -f "${MPV_PREFIX}/lib/pkgconfig/mpv.pc" ]]; then
    $SUDO mkdir -p "$MPV_PREFIX"
    $SUDO chown "$(id -u):$(id -g)" "$MPV_PREFIX"

    BUILD_DIR="$(mktemp -d "${TMPDIR:-/tmp}/stremio-mpv-build.XXXXXX")"
    trap 'rm -rf "$BUILD_DIR"' EXIT

    clone_pinned() {
        local repo="$1" commit="$2" dest="$3"
        git init --quiet "$dest"
        git -C "$dest" remote add origin "$repo"
        git -C "$dest" fetch --quiet --depth=1 origin "$commit"
        git -C "$dest" checkout --quiet --detach FETCH_HEAD
    }

    if [[ ! -e "${MPV_PREFIX}/lib/libplacebo.a" ]]; then
        clone_pinned "$LIBPLACEBO_REPOSITORY" "$LIBPLACEBO_COMMIT" "${BUILD_DIR}/libplacebo"
        git -C "${BUILD_DIR}/libplacebo" submodule update --quiet --init --depth 1 \
            3rdparty/glad 3rdparty/fast_float 3rdparty/Vulkan-Headers
        meson setup "${BUILD_DIR}/libplacebo/build" "${BUILD_DIR}/libplacebo" \
            --prefix="$MPV_PREFIX" --libdir=lib --buildtype=release \
            -Ddefault_library=static -Ddemos=false -Dtests=false \
            -Ddovi=enabled -Dvulkan=enabled -Dshaderc=enabled -Dglslang=enabled \
            -Dlcms=enabled -Dxxhash=enabled -Dopengl=enabled
        meson compile -C "${BUILD_DIR}/libplacebo/build"
        rm -f "${MPV_PREFIX}/lib/libplacebo.so" "${MPV_PREFIX}/lib/libplacebo.so."*
        meson install -C "${BUILD_DIR}/libplacebo/build"
    fi

    clone_pinned "$MPV_REPOSITORY" "$MPV_COMMIT" "${BUILD_DIR}/mpv"
    mpv_link_flags="-Wl,--exclude-libs,ALL -Wl,-rpath,${MPV_PREFIX}/lib"
    PKG_CONFIG_PATH="${MPV_PREFIX}/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
    meson setup "${BUILD_DIR}/mpv/build" "${BUILD_DIR}/mpv" \
        --prefix="$MPV_PREFIX" --libdir=lib --buildtype=release \
        -Dgpl=true -Dlibmpv=true -Dcplayer=false -Dtests=false -Dlibcurl=disabled \
        -Degl=enabled -Degl-wayland=disabled -Degl-x11=enabled \
        -Dvulkan=disabled -Dwayland=disabled -Dgl=enabled \
        -Dvaapi=auto -Dvaapi-drm=auto -Dvaapi-wayland=disabled -Dvaapi-x11=auto \
        -Dcuda-hwaccel=enabled -Dcuda-interop=enabled \
        "-Dc_link_args=${mpv_link_flags}" "-Dcpp_link_args=${mpv_link_flags}"
    meson compile -C "${BUILD_DIR}/mpv/build"
    meson install -C "${BUILD_DIR}/mpv/build"

    printf '%s\n' "$EXPECTED_MPV_PIN" > "$MPV_PIN_FILE"
    if [[ -d /etc/ld.so.conf.d ]]; then
        printf '%s\n' "${MPV_PREFIX}/lib" | $SUDO tee /etc/ld.so.conf.d/stremio-mpv.conf >/dev/null
        $SUDO ldconfig
    fi
fi
