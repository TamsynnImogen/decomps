#!/usr/bin/env python3
"""List every word-aligned long (and, with --word, word) in the ROM whose
value falls in [LO, HI), marking whether it lies in traced code, a jump
table or a declared data table. Used with shift_bisect.py to find the
holder of a stray pointer.

    find_refs.py LO HI [--word]
"""
import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("lo", type=lambda v: int(v, 0))
    ap.add_argument("hi", type=lambda v: int(v, 0))
    ap.add_argument("--word", action="store_true")
    args = ap.parse_args(argv)
    from common.rom import load_rom
    import analyse
    d = load_rom().data
    a = analyse.Analyser(d, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    tab = {b for t in a.tables.values() for b in range(t.addr, t.end)}
    dt = {b for t in a.data_tables.values() for b in range(t.addr, t.end)}
    n = 2 if args.word else 4
    for p in range(0, len(d) - n + 1, 2):
        v = int.from_bytes(d[p:p + n], "big")
        if args.lo <= v < args.hi:
            where = ("code" if p in a.owner else "jump table" if p in tab
                     else "data table" if p in dt else "data")
            extra = ""
            if p in a.owner:
                ins = a.instructions[a.owner[p]]
                extra = f" insn ${ins.addr:06X} {ins.mnemonic}"
            print(f"${p:06X} -> ${v:06X}  {where}{extra}")


if __name__ == "__main__":
    main()
