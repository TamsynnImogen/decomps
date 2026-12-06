#!/usr/bin/env python3
"""Propose long-pointer tables from code: `lea (X),aN` (or pc-relative)
followed within 6 instructions by `movea.l`/`move.l (k,aN,dX)`. The table
starts at X+k (k ≥ 0) and is measured as the run of even ROM pointers up to
the next label, code or declared table. Prints proposals not yet declared.

    find_ptr_tables.py [--toml]
"""
import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--toml", action="store_true")
    args = ap.parse_args(argv)
    from common.rom import load_rom
    import analyse
    from emit_gas import Labeller
    d = load_rom().data
    a = analyse.Analyser(d, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    labels = set(Labeller(a).names)
    busy = set(a.owner)
    for t in list(a.tables.values()) + list(a.data_tables.values()):
        busy |= set(range(t.addr, t.end))
    insns = sorted(a.instructions.values(), key=lambda i: i.addr)
    found = {}
    for n, ins in enumerate(insns):
        if ins.mnemonic != "lea" or len(ins.operands) != 2:
            continue
        src, dst = ins.operands
        if src.kind not in ("absl", "absw", "pcd") or dst.kind != "an":
            continue
        base = src.value & 0xFFFFFF
        if not 0x200 <= base < len(d):
            continue
        for nxt in insns[n + 1:n + 7]:
            if nxt.mnemonic in ("movea.l", "move.l") and nxt.operands and \
                    nxt.operands[0].kind == "idx" and nxt.operands[0].reg == dst.reg:
                k = nxt.operands[0].value
                if k >= 0:
                    found.setdefault(base + k, set()).add(ins.addr)
                break
            if any(o.kind == "an" and o.reg == dst.reg for o in nxt.operands[1:]):
                break
    for start, sites in sorted(found.items()):
        if start in a.data_tables or start in busy:
            continue
        cnt, p = 0, start
        while p + 4 <= len(d) and p not in busy and not (p != start and p in labels):
            v = int.from_bytes(d[p:p + 4], "big")
            if not (0x200 <= v < len(d)) or v & 1:
                break
            cnt += 1
            p += 4
        sites_s = " ".join(f"${s:06X}" for s in sorted(sites))
        if args.toml and cnt:
            print(f'\n[[data_table]]\naddr = 0x{start:06X}\ncount = {cnt}\nfields = ["ptr32"]\n'
                  f'confidence = "strong"\nnote = "Long pointer table indexed at {sites_s} '
                  f'(lea + indexed long load); length = run of even ROM pointers up to the next label/code."')
        else:
            print(f"${start:06X} {cnt:3d} pointers  sites {sites_s}")


if __name__ == "__main__":
    main()
