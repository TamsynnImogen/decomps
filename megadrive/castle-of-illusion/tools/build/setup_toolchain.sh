#!/usr/bin/env bash
# Set up the local, root-free development environment under build/.
#
#   build/toolchain/usr/bin/m68k-linux-gnu-{as,ld,objcopy}  (GNU binutils)
#   build/venv/  Python venv with capstone (decoder cross-check) and pytest
#
# Fedora/Nobara: the binutils RPM is downloaded and unpacked locally, so no
# sudo is needed. Debian/Ubuntu: install binutils-m68k-linux-gnu with apt
# instead; the build scripts fall back to m68k-linux-gnu-* on PATH.
# COI_BINUTILS_PREFIX overrides both (e.g. /opt/cross/bin/m68k-elf-).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TC="$ROOT/build/toolchain"
AS="$TC/usr/bin/m68k-linux-gnu-as"

if [[ -x "$AS" ]]; then
    echo "binutils: already present in $TC"
elif command -v m68k-linux-gnu-as >/dev/null; then
    AS="$(command -v m68k-linux-gnu-as)"
    echo "binutils: using system $AS"
elif command -v dnf >/dev/null; then
    mkdir -p "$TC/rpms"
    (cd "$TC/rpms" && dnf download binutils-m68k-linux-gnu)
    (cd "$TC" && for r in rpms/*.rpm; do rpm2cpio "$r" | cpio -idm --quiet; done)
    echo "binutils: unpacked into $TC"
else
    echo "Install binutils-m68k-linux-gnu with your package manager." >&2
    exit 1
fi
"$AS" --version | head -1

if [[ ! -x "$ROOT/build/venv/bin/python" ]]; then
    python3 -m venv "$ROOT/build/venv"
fi
"$ROOT/build/venv/bin/pip" install -q --disable-pip-version-check capstone pytest unicorn
"$ROOT/build/venv/bin/python" -c "import capstone, pytest, unicorn; print('python: capstone', capstone.__version__, '/ pytest', pytest.__version__, '/ unicorn', unicorn.__version__)"

CORE="${COI_LIBRETRO_CORE:-$HOME/RetroArch/cores/genesis_plus_gx_libretro.so}"
if [[ -f "$CORE" ]]; then
    echo "libretro core: $CORE (emulator integration tests enabled)"
else
    echo "libretro core: not found; install Genesis Plus GX via RetroArch's core downloader (or set COI_LIBRETRO_CORE) to enable emulator tests"
fi
