#!/usr/bin/env python3
"""Instruction-level 68000 traces from a hooked Genesis Plus GX core.

The core comes from tools/build/setup_gpgx_trace.sh (HOOK_CPU build,
build/cores/gpgx_trace_libretro.so). LibretroHost drives it as usual;
an InsnTracer installed on the host receives every executed instruction
(and, if asked, every 68000 bus read/write) while it is enabled.

    from insn_trace import TRACE_CORE, InsnTracer
    h = LibretroHost(rom, core=TRACE_CORE)
    t = InsnTracer(h, regs=False, memory=False)
    with t:                      # enabled inside the block
        h.run(60)
    t.pcs                        # executed PCs in order

With sound=True every YM2612 port write and PSG write is recorded with
its frame and master-clock time (tools/build/setup_gpgx_trace.sh patches
the core to report them); cpu=False skips the per-instruction callback
work for sound-only captures (the hook is still called per instruction).

A Python callback per instruction costs about a microsecond or more, so
trace windows of frames, not whole playthroughs. With the hook removed
(outside the block) the core runs at full speed.

    insn_trace.py coverage [--frames N] [--stage S]
        Runs the attract/new-game scenario (or a forced stage) under the
        tracer and compares the executed PCs with the static analysis:
        executed instructions the analyser did not trace (which would be
        code the disassembly shows as data) and coverage of the traced
        code.
"""

from __future__ import annotations

import argparse
import ctypes as C
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TRACE_CORE = ROOT / "build" / "cores" / "gpgx_trace_libretro.so"

HOOK_M68K_E, HOOK_M68K_R, HOOK_M68K_W, HOOK_Z80_W = 1, 2, 4, 1 << 11
HOOK_CB = C.CFUNCTYPE(None, C.c_int, C.c_int, C.c_uint, C.c_uint)
REG_NAMES = [f"d{i}" for i in range(8)] + [f"a{i}" for i in range(8)] + ["pc", "sr"]


class InsnTracer:
    def __init__(self, host, regs=False, memory=False, limit=None, sound=False, cpu=True):
        lib = host.lib
        if not hasattr(lib, "set_cpu_hook"):
            raise RuntimeError(f"{host.core_path} has no CPU hook; build it with "
                               "tools/build/setup_gpgx_trace.sh")
        self.lib = lib
        self.lib.m68k_get_reg.restype = C.c_uint
        self.lib.m68k_get_reg.argtypes = [C.c_int]
        self.regs, self.memory, self.limit = regs, memory, limit
        self.cpu, self.sound_on = cpu, sound
        self.host = host
        # (frame, master clock in frame, chip 'fm'/'psg', port, value):
        # every sound-chip write from either CPU (local core patch).
        self.sound: list[tuple] = []
        self.pcs: list[int] = []
        self.states: list[tuple] = []        # regs at each instruction
        self.accesses: list[tuple] = []      # (insn index, 'r'/'w', width, addr, value)
        self._cb = HOOK_CB(self._hook)
        self._null = C.cast(None, HOOK_CB)

    def _hook(self, kind, width, addr, value):
        if kind == HOOK_Z80_W:
            if self.sound_on:
                chip = "fm" if width & 0x100 else "psg"
                self.sound.append((self.host.frame_number, addr, chip, width & 3, value & 0xFF))
            return
        if not self.cpu:
            return
        if kind == HOOK_M68K_E:
            if self.limit is not None and len(self.pcs) >= self.limit:
                return
            self.pcs.append(addr & 0xFFFFFF)
            if self.regs:
                g = self.lib.m68k_get_reg
                self.states.append(tuple(g(i) for i in range(18)))
        elif self.memory and kind in (HOOK_M68K_R, HOOK_M68K_W):
            self.accesses.append((len(self.pcs) - 1, "r" if kind == HOOK_M68K_R else "w",
                                  width, addr & 0xFFFFFF, value))

    def enable(self):
        self.lib.set_cpu_hook(self._cb)

    def disable(self):
        self.lib.set_cpu_hook(self._null)

    def __enter__(self):
        self.enable()
        return self

    def __exit__(self, *exc):
        self.disable()


def coverage(argv=None):
    ap = argparse.ArgumentParser(prog="insn_trace.py coverage")
    ap.add_argument("--frames", type=int, default=3000)
    ap.add_argument("--stage", type=int, action="append",
                    help="forced stage (repeatable); 'all' runs = --all-stages")
    ap.add_argument("--all-stages", action="store_true",
                    help="the scenario run plus every stage 0-27 in turn")
    ap.add_argument("--out", help="write the executed PCs (JSON) here")
    args = ap.parse_args(argv)
    sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"),
                    str(ROOT / "tools" / "disassembler"), str(ROOT / "tools" / "build")]
    from common.rom import load_rom
    from libretro_host import LibretroHost
    import analyse
    import shift_test
    rom = load_rom()
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    runs = [None] + list(range(28)) if args.all_stages else (args.stage or [None])
    h = LibretroHost(str(rom.path), core=str(TRACE_CORE), workdir=str(ROOT / "build" / "emu"))
    boot = h.save_state()
    seen: set[int] = set()
    t = InsnTracer(h)
    for stage in runs:
        shift_test.STAGE = stage
        for attr in ("_cleared", "_fight", "_k", "_hands", "_since"):
            if hasattr(h, attr):
                delattr(h, attr)
        h.load_state(boot)
        before = len(seen)
        for f in range(args.frames):
            keys = shift_test.drive(h, f)
            with t:
                h.run(1, keys)
            seen.update(t.pcs)
            t.pcs.clear()
        print(f"run {'scenario' if stage is None else f'stage {stage}'}: "
              f"+{len(seen) - before} new PCs", file=sys.stderr, flush=True)
    if args.out:
        import json
        Path(args.out).write_text(json.dumps({"rom_sha256": rom.sha256, "runs": [
            "scenario" if s is None else s for s in runs], "frames_per_run": args.frames,
            "pcs": sorted(seen)}))
    rom_pcs = {p for p in seen if p < len(rom.data)}
    ram_pcs = {p for p in seen if p >= 0xFF0000}
    missed = sorted(p for p in rom_pcs if p not in a.instructions)
    print(f"{len(seen)} distinct PCs executed ({len(rom_pcs)} in ROM, {len(ram_pcs)} in RAM)")
    print(f"static instructions executed: {len(rom_pcs & set(a.instructions))} of "
          f"{len(a.instructions)} ({100 * len(rom_pcs & set(a.instructions)) / len(a.instructions):.1f}%)")
    print(f"executed ROM PCs the analyser does not have as instructions: {len(missed)}")
    for p in missed[:40]:
        print(f"  ${p:06X}")
    return missed


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "coverage":
        coverage(sys.argv[2:])
    else:
        print(__doc__)
