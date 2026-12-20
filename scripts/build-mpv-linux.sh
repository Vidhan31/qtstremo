#!/usr/bin/env bash
set -euo pipefail

# Pinned upstream revisions built into the Linux prefix.
LIBPLACEBO_REPOSITORY="https://github.com/haasn/libplacebo.git"
LIBPLACEBO_COMMIT="4cae5a1bdc32084b4757eca9906433d56f3aa3d4"

MPV_REPOSITORY="https://github.com/mpv-player/mpv.git"
MPV_COMMIT="ec87451370bfe19ad36976bc27658cce1648828d"

PREFIX="${STREMIO_MPV_DIR:-/opt/stremio-mpv}"
FORCE=0
USE_RPATH=1
UPDATE_LDCONFIG=1

while (($# > 0)); do
    case "$1" in
        --force)
            FORCE=1
            shift
            ;;
        --no-rpath)
            USE_RPATH=0
            shift
            ;;
        --no-ldconfig)
            UPDATE_LDCONFIG=0
            shift
            ;;
        --prefix)
            PREFIX="$2"
            shift 2
            ;;
        *)
            printf 'Usage: %s [--force] [--no-rpath] [--no-ldconfig] [--prefix DIR]\n' "$0" >&2
            exit 1
            ;;
    esac
done

EXPECTED_PIN="$(printf 'libplacebo=%s\nmpv=%s\nfeatures=v4-static-pl-hidden-rpath=%s\n' "$LIBPLACEBO_COMMIT" "$MPV_COMMIT" "$USE_RPATH")"
PIN_FILE="${PREFIX}/.pin"

if [[ "$FORCE" -eq 0 ]] \
    && [[ -f "$PIN_FILE" ]] \
    && [[ "$(<"$PIN_FILE")" == "$EXPECTED_PIN" ]] \
    && [[ -e "${PREFIX}/lib/libmpv.so" ]] \
    && [[ -e "${PREFIX}/lib/libplacebo.a" ]] \
    && [[ -f "${PREFIX}/lib/pkgconfig/mpv.pc" ]] \
    && [[ -f "${PREFIX}/lib/pkgconfig/libplacebo.pc" ]]; then
    exit 0
fi

SUDO=""
if [[ "$(id -u)" -ne 0 ]] && command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
fi

if [[ ! -d "$PREFIX" ]]; then
    $SUDO mkdir -p "$PREFIX"
fi
if [[ ! -w "$PREFIX" && -n "$SUDO" ]]; then
    $SUDO chown -R "$(id -u):$(id -g)" "$PREFIX"
fi

BUILD_DIR="$(mktemp -d "${TMPDIR:-/tmp}/stremio-mpv-build.XXXXXX")"
trap 'rm -rf "$BUILD_DIR"' EXIT

clone_pinned() {
    local repo="$1"
    local commit="$2"
    local dest="$3"

    git init --quiet "$dest"
    git -C "$dest" remote add origin "$repo"
    git -C "$dest" fetch --quiet --depth=1 origin "$commit"
    git -C "$dest" checkout --quiet --detach FETCH_HEAD
    if [[ "$(git -C "$dest" rev-parse HEAD)" != "$commit" ]]; then
        printf 'Error: fetched commit for %s does not match %s\n' "$repo" "$commit" >&2
        exit 1
    fi
}

if ! command -v curl-config >/dev/null 2>&1; then
    printf 'Error: curl-config not found; install libcurl-devel with HTTP/2 and HTTP/3 support.\n' >&2
    exit 1
fi
curl_features="$(curl-config --features)"
for required_feature in HTTP2 HTTP3; do
    if ! printf '%s\n' "$curl_features" | grep -Fxq "$required_feature"; then
        printf 'Error: libcurl is missing required %s support (features:\n%s\n).\n' \
            "$required_feature" "$curl_features" >&2
        exit 1
    fi
done

printf 'Building libplacebo (%s) into %s...\n' "$LIBPLACEBO_COMMIT" "$PREFIX"
clone_pinned "$LIBPLACEBO_REPOSITORY" "$LIBPLACEBO_COMMIT" "${BUILD_DIR}/libplacebo"
# This libplacebo pin requires the Vulkan 1.4 headers (VK_VERSION_1_4).
# libplacebo prefers its bundled copy when the submodule is present, so
# fetch it alongside the other build-time submodules instead of relying on
# whatever Vulkan-Headers version the distro ships.
git -C "${BUILD_DIR}/libplacebo" submodule update --quiet --init --depth 1 \
    3rdparty/glad 3rdparty/fast_float 3rdparty/Vulkan-Headers

meson setup "${BUILD_DIR}/libplacebo/build" "${BUILD_DIR}/libplacebo" \
    --prefix="$PREFIX" \
    --libdir=lib \
    --buildtype=release \
    -Ddefault_library=static \
    -Ddemos=false \
    -Dtests=false \
    -Ddovi=enabled \
    -Dvulkan=enabled \
    -Dshaderc=enabled \
    -Dglslang=enabled \
    -Dlcms=enabled \
    -Dxxhash=enabled \
    -Dopengl=enabled
meson compile -C "${BUILD_DIR}/libplacebo/build"
# Remove any leftover shared libplacebo from prior prefix builds so libmpv
# links libplacebo.a with hidden symbol visibility (-DPL_STATIC).
rm -f "${PREFIX}/lib/libplacebo.so" "${PREFIX}/lib/libplacebo.so."*
meson install -C "${BUILD_DIR}/libplacebo/build"

printf 'Building libmpv (%s) into %s...\n' "$MPV_COMMIT" "$PREFIX"
clone_pinned "$MPV_REPOSITORY" "$MPV_COMMIT" "${BUILD_DIR}/mpv"

mpv_link_flags="-Wl,--exclude-libs,ALL"
if [[ "$USE_RPATH" -eq 1 ]]; then
    mpv_link_flags="${mpv_link_flags} -Wl,-rpath,${PREFIX}/lib"
fi
mpv_link_args=(
    "-Dc_link_args=${mpv_link_flags}"
    "-Dcpp_link_args=${mpv_link_flags}"
)

PKG_CONFIG_PATH="${PREFIX}/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
meson setup "${BUILD_DIR}/mpv/build" "${BUILD_DIR}/mpv" \
    --prefix="$PREFIX" \
    --libdir=lib \
    --buildtype=release \
    -Dgpl=true \
    -Dlibmpv=true \
    -Dcplayer=false \
    -Dtests=false \
    -Dlibcurl=disabled \
    -Degl=enabled \
    -Degl-wayland=enabled \
    -Degl-x11=enabled \
    -Dvulkan=enabled \
    -Dwayland=enabled \
    -Dgl=enabled \
    -Dvaapi=enabled \
    -Dvaapi-drm=enabled \
    -Dvaapi-wayland=enabled \
    -Dvaapi-x11=enabled \
    -Dcuda-hwaccel=enabled \
    -Dcuda-interop=enabled \
    "${mpv_link_args[@]}"
meson compile -C "${BUILD_DIR}/mpv/build"
meson install -C "${BUILD_DIR}/mpv/build"

printf '%s\n' "$EXPECTED_PIN" > "$PIN_FILE"

if [[ "$UPDATE_LDCONFIG" -eq 1 ]] && [[ -d /etc/ld.so.conf.d ]]; then
    if [[ "$(id -u)" -eq 0 ]]; then
        printf '%s\n' "${PREFIX}/lib" > /etc/ld.so.conf.d/stremio-mpv.conf
        ldconfig
    elif [[ -n "$SUDO" ]]; then
        printf '%s\n' "${PREFIX}/lib" | $SUDO tee /etc/ld.so.conf.d/stremio-mpv.conf >/dev/null
        $SUDO ldconfig
    fi
fi
