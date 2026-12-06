#!/usr/bin/env python3
"""Per-function understanding levels for the 68000 code.

    function_levels.py [--list LEVEL]

A function is a subroutine start the analyser found (call target, entry
point, jump-table target) or a code symbol in analysis/symbols.toml. Its
code is every traced instruction from its start up to the next function
start. Its level is the confidence of the symbol at its start
(docs/methodology.md: confirmed, strong, tentative, unknown), or
"unexamined" when it has no symbol (an auto label such as sub_001234).

The level records how well the function's *purpose* is established, not
that every instruction has been read; per-instruction understanding is not
tracked.
"""

from __future__ import annotations

import argparse
import bisect
import collections
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]

LEVELS = ("confirmed", "strong", "tentative", "unknown", "unexamined")


def owners(a):
    """Function start for every traced instruction."""
    code_syms = {s.addr for s in a.symbols.values() if s.kind == "code"}
    starts = set(a.entry_points) | set(a.calls) | {x for x in code_syms if x in a.instructions}
    starts = sorted(x for x in starts if x in a.instructions)
    return {addr: starts[bisect.bisect_right(starts, addr) - 1]
            for addr in a.instructions if bisect.bisect_right(starts, addr)}


def levels(a):
    """{start: (name or None, level, code bytes)} for every function."""
    code_syms = {s.addr: s for s in a.symbols.values() if s.kind == "code"}
    starts = set(a.entry_points) | set(a.calls) | {x for x in code_syms if x in a.instructions}
    starts = sorted(x for x in starts if x in a.instructions)
    size = collections.Counter()
    for addr, ins in a.instructions.items():
        k = bisect.bisect_right(starts, addr) - 1
        if k >= 0:
            size[starts[k]] += ins.length
    out = {}
    for x in starts:
        s = code_syms.get(x)
        lvl = (s.confidence or "unknown") if s else "unexamined"
        if lvl not in LEVELS:
            lvl = "unknown"
        out[x] = (s.name if s else None, lvl, size[x])
    return out


def summary(fl):
    c = collections.Counter(l for _, l, _ in fl.values())
    b = collections.Counter()
    for _, l, n in fl.values():
        b[l] += n
    return {l: {"functions": c[l], "bytes": b[l]} for l in LEVELS}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--list", choices=LEVELS)
    ap.add_argument("--executed", default=str(ROOT / "build" / "insn_coverage.json"),
                    help="executed PCs from insn_trace.py coverage --out (used if present)")
    args = ap.parse_args(argv)
    from common.rom import load_rom
    import analyse
    a = analyse.Analyser(load_rom().data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    fl = levels(a)
    tot_f, tot_b = len(fl), sum(n for _, _, n in fl.values())
    print(f"{tot_f} functions, {tot_b} code bytes")
    for l, v in summary(fl).items():
        print(f"  {l:11} {v['functions']:5d} functions ({100 * v['functions'] / tot_f:5.1f}%)  "
              f"{v['bytes']:6d} bytes ({100 * v['bytes'] / tot_b:5.1f}%)")
    ran = set()
    if Path(args.executed).is_file():
        import json
        pcs = set(json.loads(Path(args.executed).read_text())["pcs"])
        own = owners(a)
        ran = {own[p] for p in pcs if p in own}
        ex_b = sum(a.instructions[p].length for p in pcs if p in a.instructions)
        print(f"executed in the recorded traces ({args.executed}): {len(ran)} of {tot_f} functions, "
              f"{ex_b} of {tot_b} code bytes ({100 * ex_b / tot_b:.1f}%)")
        for l in LEVELS:
            n = sum(1 for x, (_, lv, _) in fl.items() if lv == l and x in ran)
            print(f"  {l:11} {n:5d} executed")
    if args.list:
        for x, (n, l, b) in sorted(fl.items(), key=lambda kv: -kv[1][2]):
            if l == args.list:
                mark = " (executed)" if x in ran else ("" if not ran else " (not executed)")
                print(f"  ${x:06X} {n or f'sub_{x:06X}':32} {b:5d} bytes{mark}")


if __name__ == "__main__":
    main()
