#!/usr/bin/env bash
# Build a Genesis Plus GX libretro core with its CPU hook (HOOK_CPU) for
# instruction-level traces (tools/trace_analyser/insn_trace.py).
#
# Two local changes to the upstream source, nothing distributed:
#  * libretro/link.T also exports set_cpu_hook and m68k_get_reg;
#  * core/debug/cpuhook.h declares cpu_hook `extern` (upstream defines it
#    in the header, which fails to link with GCC's default -fno-common).
#
# Output: build/cores/gpgx_trace_libretro.so (no root needed).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
B=$ROOT/build
REV=${GPGX_REV:-51348f65738b0c75f4b8b4488fbc67645e3769af}
S=$B/gpgx-src
if [ ! -d "$S" ]; then
    git clone -q https://github.com/libretro/Genesis-Plus-GX "$S"
fi
git -C "$S" fetch -q --depth 1 origin "$REV" 2>/dev/null || true
git -C "$S" checkout -q --force "$REV"
sed -i 's/global: retro_\*;/global: retro_*; set_cpu_hook; m68k_get_reg;/' "$S/libretro/link.T"
sed -i 's/^void (\*cpu_hook)(/extern void (*cpu_hook)(/' "$S/core/debug/cpuhook.h"
make -s -C "$S" -f Makefile.libretro clean >/dev/null 2>&1 || true
make -s -C "$S" -j"$(nproc)" -f Makefile.libretro HOOK_CPU=1 >/dev/null
mkdir -p "$B/cores"
cp "$S/genesis_plus_gx_libretro.so" "$B/cores/gpgx_trace_libretro.so"
echo "trace core: $B/cores/gpgx_trace_libretro.so"
