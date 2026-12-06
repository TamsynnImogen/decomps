#!/usr/bin/env python3
"""Locate a hard-coded pointer with the shift test (tools/build/shift_test.py).

A pointer stored as a plain number breaks the shifted build only when its
target lies after the padding. Bisecting the padding position over
instruction/table boundaries finds the last position that still breaks
the scenario within --frames frames; the stray pointer's target lies
between that position and the next candidate.

    shift_bisect.py [--frames 100] [--lo 0x200] [--hi END]
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"), str(ROOT / "tools" / "build")]

import shift_test  # noqa: E402


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--frames", type=int, default=100)
    ap.add_argument("--lo", type=lambda v: int(v, 0), default=0x200)
    ap.add_argument("--hi", type=lambda v: int(v, 0))
    ap.add_argument("--data", action="store_true", help="also try object starts in data")
    ap.add_argument("--stage", type=int, help="use shift_test's forced-stage scenario")
    args = ap.parse_args(argv)
    shift_test.STAGE = args.stage
    from common.rom import load_rom
    import analyse
    rom = load_rom()
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    cands = sorted(set(a.instructions) | set(a.tables) | set(a.data_tables))
    hi = args.hi or len(rom.data)
    cands = [c for c in cands if args.lo <= c < hi]
    if args.data:
        # Also object starts inside data: labels and the inventory's
        # compressed blocks (padding inside an object corrupts it).
        sys.path.insert(0, str(ROOT / "tools" / "assets"))
        import inventory
        from emit_gas import Labeller
        inv = inventory.build(rom.data)
        starts = set(Labeller(a).names) | set(inv.blocks)
        for b in inv.blocks.values():
            if b.get("packed"):
                starts.add(b["addr"] + b["packed"] + (b["packed"] & 1))
        cands = sorted(set(cands) | {p for p in starts if args.lo <= p < hi and not p & 1})
    # Padding is executed if control can fall into it; then it changes
    # timing (and flags) rather than addresses. Keep only positions after an
    # unconditional transfer or not preceded by an instruction.
    ends = {i.end: i for i in a.instructions.values()}
    stop = ("rts", "rte", "rtr", "bra", "jmp")
    cands = [c for c in cands if c not in ends or ends[c].mnemonic.split(".")[0] in stop]
    ref = shift_test.run_child(rom.path, args.frames)

    cache = {}

    def fails(i):
        if i in cache:
            return cache[i]
        for j in (i, i + 1, i - 1, i + 2, i - 2):     # skip short-branch overflows
            if 0 <= j < len(cands):
                try:
                    p = shift_test.build_shifted(cands[j], 4)
                except SystemExit:
                    continue
                got = shift_test.run_child(p, args.frames)
                r = got != ref
                print(f"  pad at ${cands[j]:06X}: {'breaks' if r else 'ok'}", flush=True)
                cache[i] = r
                return r
        raise SystemExit("no buildable candidate near index %d" % i)

    lo, hi_i = 0, len(cands) - 1
    if not fails(lo):
        print("scenario unaffected by any shift in range")
        return 0
    if fails(hi_i):
        print(f"still breaks with padding at ${cands[hi_i]:06X}: target after it")
        return 1
    while hi_i - lo > 1:
        mid = (lo + hi_i) // 2
        if fails(mid):
            lo = mid
        else:
            hi_i = mid
    print(f"stray pointer target in [${cands[lo]:06X}, ${cands[hi_i]:06X})")
    return 1


if __name__ == "__main__":
    sys.exit(main())
