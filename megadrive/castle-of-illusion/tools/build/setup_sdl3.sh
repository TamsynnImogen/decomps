#!/usr/bin/env bash
# Build SDL3 from source into build/sdl3 without root.
#
# Audio backends need the ALSA and PulseAudio headers. When they are not
# installed system-wide, the Fedora -devel packages are downloaded with
# `dnf download` (no root) and unpacked into build/devpkgs; SDL loads the
# system's runtime libraries (libasound.so.2, libpulse.so.0) at run time.
#
#   tools/build/setup_sdl3.sh            # SDL release-3.2.8
#   SDL_TAG=release-3.2.10 tools/build/setup_sdl3.sh
#
# Afterwards the native crates find SDL through build/sdl3 (see
# native/README.md).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
B=$ROOT/build
TAG=${SDL_TAG:-release-3.2.8}

dev=$B/devpkgs
if ! pkg-config --exists libpulse alsa 2>/dev/null; then
    mkdir -p "$dev"
    (cd "$dev" && dnf download --arch x86_64 pulseaudio-libs-devel alsa-lib-devel >/dev/null &&
        for r in *.rpm; do rpm2cpio "$r" | cpio -idm --quiet; done)
    sed -i "s|^prefix=.*|prefix=$dev/usr|; s|^libdir=.*|libdir=\${prefix}/lib64|; s|^includedir=.*|includedir=\${prefix}/include|" \
        "$dev"/usr/lib64/pkgconfig/*.pc
    for l in "$dev"/usr/lib64/*.so; do
        ln -sf "/usr/lib64/$(basename "$(readlink "$l")")" "$l"
    done
    export PKG_CONFIG_PATH=$dev/usr/lib64/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}
fi

[ -d "$B/sdl3-src" ] || git clone -q --depth 1 --branch "$TAG" https://github.com/libsdl-org/SDL "$B/sdl3-src"
cmake -S "$B/sdl3-src" -B "$B/sdl3-build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$B/sdl3" -DCMAKE_PREFIX_PATH="$dev/usr" \
    -DSDL_TESTS=OFF -DSDL_EXAMPLES=OFF -DSDL_STATIC=OFF >/dev/null
cmake --build "$B/sdl3-build" >/dev/null
cmake --install "$B/sdl3-build" >/dev/null
echo "SDL3 installed in $B/sdl3"
