#!/usr/bin/env bash
# Build a Genesis Plus GX libretro core with its CPU hook (HOOK_CPU) for
# instruction-level traces (tools/trace_analyser/insn_trace.py).
#
# Two local changes to the upstream source, nothing distributed:
#  * libretro/link.T also exports set_cpu_hook and m68k_get_reg (and the
#    names below);
#  * core/debug/cpuhook.h declares cpu_hook `extern` (upstream defines it
#    in the header, which fails to link with GCC's default -fno-common);
#  * sound-chip writes are reported through the same hook (upstream has
#    the HOOK_Z80_W type but never calls it): YM2612 port writes as
#    (HOOK_Z80_W, 0x100 | port, master clock, value), PSG writes as
#    (HOOK_Z80_W, 0x200, master clock, value), from either CPU;
#  * a breakpoint hook in C (coi_break_hook: calls coi_break_cb when the
#    68000 is about to execute coi_break_pc, and coi_sound_cb for each
#    sound-chip write; at native speed otherwise)
#    and exported VDP/Z80 memories (vram, cram, vsram, reg, zram,
#    work_ram) for whole-machine snapshots (tools/trace_analyser/
#    frame_snapshots.py).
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
sed -i 's/global: retro_\*;.*/global: retro_*; set_cpu_hook; m68k_get_reg; coi_break_hook; coi_break_pc; coi_break_cb; coi_sound_cb; vram; cram; vsram; reg; zram; work_ram;/' "$S/libretro/link.T"
sed -i 's/^void (\*cpu_hook)(/extern void (*cpu_hook)(/' "$S/core/debug/cpuhook.h"
python3 - "$S" <<'PY'
import sys, re
S = sys.argv[1]
def patch(path, old, new):
    p = f"{S}/{path}"; t = open(p, newline="").read()
    eol = "\r\n" if "\r\n" in t else "\n"
    old, new = old.replace("\n", eol), new.replace("\n", eol)
    if new in t:
        return
    assert t.count(old) == 1, (path, old)
    open(p, "w", newline="").write(t.replace(old, new))
hook = "#ifdef HOOK_CPU\n#include \"cpuhook.h\"\n#endif\n"
patch("core/sound/sound.c", '#include "blip_buf.h"\n', '#include "blip_buf.h"\n' + hook)
patch("core/sound/psg.c", '#include "blip_buf.h"\n', '#include "blip_buf.h"\n' + hook)
for fn in ("YM2612_Write", "YM3438_Write"):
    patch("core/sound/sound.c", f"static void {fn}(unsigned int cycles, unsigned int a, unsigned int v)\n{{\n",
          f"static void {fn}(unsigned int cycles, unsigned int a, unsigned int v)\n{{\n"
          "#ifdef HOOK_CPU\n  if (cpu_hook) cpu_hook(HOOK_Z80_W, 0x100 | a, cycles, v);\n#endif\n")
patch("core/sound/psg.c", "void psg_write(unsigned int clocks, unsigned int data)\n{\n",
      "void psg_write(unsigned int clocks, unsigned int data)\n{\n"
      "#ifdef HOOK_CPU\n  if (cpu_hook) cpu_hook(HOOK_Z80_W, 0x200, clocks, data);\n#endif\n")
patch("core/debug/cpuhook.c", "void set_cpu_hook(",
      "unsigned int coi_break_pc = 0xFFFFFFFF;\n"
      "void (*coi_break_cb)(void) = NULL;\n"
      "void (*coi_sound_cb)(int, unsigned int, unsigned int) = NULL;\n"
      "void coi_break_hook(hook_type_t type, int width, unsigned int address, unsigned int value)\n{\n"
      "  if (type == HOOK_M68K_E) { if (address == coi_break_pc && coi_break_cb) coi_break_cb(); }\n"
      "  else if (type == HOOK_Z80_W && coi_sound_cb) coi_sound_cb(width, address, value);\n}\n\n"
      "void set_cpu_hook(")
PY
make -s -C "$S" -f Makefile.libretro clean >/dev/null 2>&1 || true
make -s -C "$S" -j"$(nproc)" -f Makefile.libretro HOOK_CPU=1 >/dev/null
mkdir -p "$B/cores"
cp "$S/genesis_plus_gx_libretro.so" "$B/cores/gpgx_trace_libretro.so"
echo "trace core: $B/cores/gpgx_trace_libretro.so"
