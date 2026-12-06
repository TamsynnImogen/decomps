#!/usr/bin/env python3
"""Byte coverage of the ROM: what every byte is known to be, and the
largest stretches that are still unclassified.

    coverage.py [--top 40] [--json build/assets/coverage.json]

Classes, from the analysis (analysis/symbols.toml + tracer) and the asset
inventory (tools/assets/inventory.py), each with its evidence:
  header       $000100-$0001FF (vectors are a declared data table)
  code         traced instructions
  jump_table   jump tables
  data_table   declared [[data_table]] records
  fill         [[fill_align]] filler, and runs of $FF/$00 >= 16 bytes
               (fill runs are "probable", listed separately)
  nemesis/enigma/palette   inventory blocks (packed size)
  sound        sound banks $070000-$0784AF (Z80 window data)
  z80_driver   Z80 driver images copied by the loader (symbol sizes)
  sprite_anim  animation tables and frame mappings (anim_extent.py)
  placement    object spawn lists and start lists (tools/assets/spawns.py)
  player_art   uncompressed player frames (PlayerArtTable $016B80)
Anything else is "unclassified". For each unclassified gap the report gives
the references into it (data_refs from code/tables) so the next step is
clear. Metadata only: no ROM bytes are written.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]

SOUND = (0x070000, 0x0784B0)


def classify(rom: bytes):
    import analyse
    from assets import inventory
    from emit_gas import Labeller
    a = analyse.Analyser(rom, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    cls = [None] * len(rom)

    def mark(lo, hi, c):
        for i in range(max(0, lo), min(hi, len(rom))):
            if cls[i] is None:
                cls[i] = c

    for i in a.owner:
        cls[i] = "code"
    for t in a.tables.values():
        if t.fmt not in ("bra", "bra_s"):
            mark(t.addr, t.end, "jump_table")
    for t in a.data_tables.values():
        mark(t.addr, t.end, "data_table")
    for addr, (end, _, _) in a.fill_aligns.items():
        mark(addr, end, "fill")
    mark(0x100, 0x200, "header")
    inv = inventory.build(rom)
    for addr, b in inv.blocks.items():
        mark(addr, addr + b["packed"], b["format"])
    mark(*SOUND, "sound")
    # Object placement (tools/assets/spawns.py): spawn lists (Nemesis or
    # raw; raw lists counted to the last byte the parser uses) and start
    # object lists (count byte + 7-byte records).
    from assets import spawns
    for lv, n in enumerate(spawns.ROUNDS_PER_LEVEL):
        for rn in range(n):
            p, kind, data = spawns.spawn_list_bytes(rom, lv, rn)
            if kind == "nemesis":
                _, used = spawns.nemesis_decompress(rom, p + 2)
                mark(p, p + 2 + used, "placement")
            else:
                sp = spawns.parse_spawn_list(data)
                T = spawns._u16(data, 0)
                end = max([4 + sp["columns"] * sp["rows"], T + 2 * max(sp["groups"] or [0])]
                          + [r["offset"] + 9 for g in sp["groups"].values() for r in g["records"]])
                mark(p, p + end, "placement")
            q, recs = spawns.start_objects(rom, lv, rn)
            mark(q, q + 1 + 7 * len(recs), "placement")
    # Sprite animation tables reached from pointer immediates (object +$06
    # writes): index, animations and frame mappings (anim_extent.py; only
    # tables that parse cleanly).
    from assets import anim_extent
    for t in sorted(set(a.pointer_imms.values())):
        try:
            for lo, hi, _ in anim_extent.anim_table_ranges(rom, t):
                mark(lo, hi, "sprite_anim")
        except ValueError:
            pass
    # Player art: LoadPlayerArt ($00D486) copies 1 KiB from PlayerArtTable
    # entry +$30; frames are stored back to back (most shorter than 1 KiB,
    # the copy reads on into the next), so a block runs to the next one.
    starts = sorted({int.from_bytes(rom[0x016B80 + 4 * i:0x016B84 + 4 * i], "big")
                     for i in range(72)})
    for lo, hi in zip(starts, starts[1:] + [starts[-1] + 0x400]):
        mark(lo, min(hi, lo + 0x400), "player_art")
    # Z80 driver images: the loader copies fixed lengths from these labels.
    z80 = [s for s in a.symbols.values() if s.name.startswith("Z80")]
    for s in z80:
        if s.size:
            mark(s.addr, s.addr + s.size, "z80_driver")
    # Probable fill: long runs of one byte value.
    i = 0
    while i < len(rom):
        if cls[i] is None and rom[i] in (0x00, 0xFF):
            j = i
            while j < len(rom) and cls[j] is None and rom[j] == rom[i]:
                j += 1
            if j - i >= 16:
                mark(i, j, "fill?")
            i = j
        else:
            i += 1
    return a, cls, Labeller(a).names


def gaps(cls):
    out, i = [], 0
    while i < len(cls):
        if cls[i] is None:
            j = i
            while j < len(cls) and cls[j] is None:
                j += 1
            out.append((i, j))
            i = j
        else:
            i += 1
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--top", type=int, default=40)
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    from common.rom import load_rom
    rom = load_rom().data
    a, cls, names = classify(rom)
    totals = {}
    for c in cls:
        totals[c or "unclassified"] = totals.get(c or "unclassified", 0) + 1
    for k, v in sorted(totals.items(), key=lambda kv: -kv[1]):
        print(f"{k:14s} {v:8,d}  {100 * v / len(rom):5.1f}%")
    g = sorted(gaps(cls), key=lambda r: r[0] - r[1])
    refs = sorted(a.data_refs)
    print(f"\n{len(g)} unclassified gaps; largest {args.top}:")
    rows = []
    import bisect
    for lo, hi in g[:args.top]:
        k = bisect.bisect_left(refs, lo)
        inside = []
        while k < len(refs) and refs[k] < hi:
            inside.append(refs[k])
            k += 1
        srcs = sorted({s for t in inside for s in a.data_refs[t]})
        rows.append({"start": lo, "end": hi, "size": hi - lo,
                     "labels": [names.get(t, f"${t:06X}") for t in inside],
                     "referenced_from": srcs})
        lab = ", ".join(names.get(t, hex(t)) for t in inside[:4]) + (" ..." if len(inside) > 4 else "")
        src = " ".join(f"${s:06X}" for s in srcs[:4]) + (" ..." if len(srcs) > 4 else "")
        print(f"  ${lo:06X}-${hi:06X} {hi - lo:7,d}  {lab:44s} from {src}")
    if args.json:
        Path(args.json).parent.mkdir(parents=True, exist_ok=True)
        Path(args.json).write_text(json.dumps({"totals": totals, "gaps": rows}, indent=1))


if __name__ == "__main__":
    main()
