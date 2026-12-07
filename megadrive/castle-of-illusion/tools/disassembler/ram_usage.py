#!/usr/bin/env python3
"""Work-RAM usage by the traced 68000 code.

    ram_usage.py [--unnamed] [--top N] [ADDR ...]

For every RAM address the code reads or writes with absolute addressing:
the symbol name (if any), the number of instructions, and the routines
(nearest preceding label with a name, or sub_) with the access forms
(r = source operand, w = destination, rw = read-modify-write such as
addq/bset/subi, t = tst/btst/cmp). Accesses through address registers
(object slots, tables) are not counted.

Also prints the share of references that go to named addresses, the
figure tracked in PROGRESS.md.
"""

from __future__ import annotations

import argparse
import bisect
import collections
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]

from common.rom import load_rom  # noqa: E402
import analyse  # noqa: E402

RMW = {"addq", "subq", "addi", "subi", "ori", "andi", "eori", "bset", "bclr", "bchg", "neg", "not", "add", "sub", "or", "and", "eor"}
TEST = {"tst", "btst", "cmp", "cmpi"}


def usage(a):
    out = collections.defaultdict(list)          # addr -> [(insn addr, form)]
    for addr, ins in a.instructions.items():
        base = ins.mnemonic.split(".")[0]
        for i, o in enumerate(ins.operands):
            if o.kind not in ("absw", "absl"):
                continue
            v = o.value & 0xFFFFFF
            if o.kind == "absw" and v >= 0x8000:
                v |= 0xFF0000
            if v < 0xFF0000:
                continue
            last = i == len(ins.operands) - 1 and len(ins.operands) > 1
            if base in TEST:
                form = "t"
            elif base in RMW and last:
                form = "rw"
            elif base in ("clr", "st", "sf", "sne", "seq", "scs", "scc"):
                form = "w"
            elif last or (len(ins.operands) == 1 and base not in ("jsr", "jmp", "pea")):
                form = "w" if base.startswith("move") or len(ins.operands) == 1 else "rw"
            else:
                form = "r"
            out[v].append((addr, form, ins.mnemonic))
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("addrs", nargs="*")
    ap.add_argument("--unnamed", action="store_true")
    ap.add_argument("--top", type=int, default=0)
    args = ap.parse_args(argv)
    rom = load_rom()
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    syms = tomllib.load(open(ROOT / "analysis" / "symbols.toml", "rb"))["symbol"]
    named = {s["addr"] & 0xFFFFFF: s["name"] for s in syms if s.get("kind") == "ram"}
    # addresses inside a sized structure count as named (Name+offset)
    for s in syms:
        if s.get("kind") == "ram" and s.get("size"):
            base = s["addr"] & 0xFFFFFF
            for x in range(base + 1, base + s["size"]):
                named.setdefault(x, f"{s['name']}+${x - base:X}")
    code_names = {s["addr"]: s["name"] for s in syms if s.get("kind") == "code"}
    labels = sorted(set(code_names) | {t for i in a.instructions.values() if i.flow == "call" and i.target is not None for t in [i.target]})
    def owner(x):
        k = bisect.bisect_right(labels, x) - 1
        if k < 0:
            return "?"
        l = labels[k]
        return code_names.get(l, f"sub_{l:06X}")
    u = usage(a)
    total = sum(len(v) for v in u.values())
    to_named = sum(len(v) for k, v in u.items() if k in named)
    print(f"{len(u)} RAM addresses, {sum(1 for k in u if k in named)} named; "
          f"{total} references, {to_named} ({100 * to_named / total:.0f}%) to named addresses")
    want = [int(x, 16) & 0xFFFFFF for x in args.addrs]
    rows = sorted(u.items(), key=lambda kv: -len(kv[1]))
    if want:
        rows = [(k, u.get(k, [])) for k in want]
    elif args.unnamed:
        rows = [r for r in rows if r[0] not in named]
    if args.top:
        rows = rows[:args.top]
    for k, refs in rows:
        by = collections.defaultdict(collections.Counter)
        for x, form, _ in refs:
            by[owner(x)][form] += 1
        detail = "; ".join(f"{o} {''.join(f'{f}{n}' for f, n in sorted(c.items()))}" for o, c in sorted(by.items()))
        print(f"${k:06X} {named.get(k, '-'):24} {len(refs):3d}  {detail}")


if __name__ == "__main__":
    main()
