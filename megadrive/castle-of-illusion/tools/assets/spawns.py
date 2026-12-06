#!/usr/bin/env python3
"""Object placement per round (docs/objects.md, "Placement").

    spawns.py LEVEL ROUND [--json] [--overlay]   one round
    spawns.py --all [--overlay]                  every round -> build/spawns/

Two tables, both indexed [CurrentLevel][CurrentRound]:

* SpawnLists ($06D78E): per level a word offset to a list of long
  pointers, one per round. The data starts with a word; bit 15 set means
  the rest is Nemesis-compressed (decoded to RAM at $FFCA00 by
  NemesisDecToRAM through the RAM vector $FFFFFFCC), otherwise 1,280
  bytes are copied. Layout once in RAM (read by $06D612):
      +0 word  T: offset of the group pointer table
      +2 byte  columns, +3 byte rows (of 128x128-pixel cells)
      +4       grid: one group number per cell, row-major (0 = none)
      T + 2(g-1): word offset (from T) of group g:
          byte n-1, then n records of 9 bytes:
          flags, type, param (-> slot +$29), spawned (bit 0, set at run
          time; the slot's +$24 points here), cond, y.w, x.w
  Groups are spawned as their cells come within range of the camera.
* StartObjects ($06D80E): same two-level indexing; a count byte (n-1,
  negative = none), then n records of 7 bytes: flags, type, param, y.w,
  x.w. Spawned once by $06D6B4 at round start.

Flags: bit d (d = Difficulty: 0 Normal, 1 Hard, 2 Practice) set = not on
that difficulty; bit 5 = only if `cond` is non-zero; bit 7 = slot group
$FFD000, bit 6 = $FFDD80, neither = $FFD400.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "trace_analyser")]

from common.rom import load_rom  # noqa: E402
from assets.compression import nemesis_decompress  # noqa: E402

SPAWN_LISTS = 0x06D78E
START_OBJECTS = 0x06D80E
RAW_LIST_SIZE = 0x500
ROUNDS_PER_LEVEL = (6, 4, 4, 10, 4, 1)
DIFFICULTIES = ("normal", "hard", "practice")


def _u16(b, a):
    return b[a] << 8 | b[a + 1]


def _u32(b, a):
    return _u16(b, a) << 16 | _u16(b, a + 2)


def _round_ptr(d, table, level, rnd):
    return _u32(d, table + _u16(d, table + 2 * level) + 4 * rnd)


def spawn_list_bytes(d, level, rnd):
    """(rom address, 'nemesis'|'raw', bytes as they appear at $FFCA00)."""
    p = _round_ptr(d, SPAWN_LISTS, level, rnd)
    if d[p] & 0x80:
        out, _ = nemesis_decompress(d, p + 2)
        return p, "nemesis", out
    return p, "raw", bytes(d[p:p + RAW_LIST_SIZE])


def _flags(f):
    return {
        "difficulties": [n for i, n in enumerate(DIFFICULTIES) if not f >> i & 1],
        "conditional": bool(f & 0x20),
        "slot_group": 0xD000 if f & 0x80 else 0xDD80 if f & 0x40 else 0xD400,
    }


def parse_spawn_list(data):
    T = _u16(data, 0)
    cols, rows = data[2], data[3]
    grid = list(data[4:4 + cols * rows])
    groups = {}
    for g in sorted(set(grid) - {0}):
        off = T + _u16(data, T + 2 * (g - 1))
        n = data[off] + 1
        recs = []
        for k in range(n):
            o = off + 1 + 9 * k
            r = data[o:o + 9]
            recs.append({"offset": o, "flags": r[0], "type": r[1], "param": r[2],
                         "spawned_offset": o + 3, "cond": r[4],
                         "y": _u16(r, 5), "x": _u16(r, 7), **_flags(r[0])})
        groups[g] = {"cells": [[i % cols, i // cols] for i, v in enumerate(grid) if v == g],
                     "records": recs}
    return {"columns": cols, "rows": rows, "groups": groups}


def start_objects(d, level, rnd):
    p = _round_ptr(d, START_OBJECTS, level, rnd)
    if d[p] & 0x80:
        return p, []
    n = d[p] + 1
    out = []
    for k in range(n):
        r = d[p + 1 + 7 * k:p + 8 + 7 * k]
        out.append({"flags": r[0], "type": r[1], "param": r[2],
                    "y": _u16(r, 3), "x": _u16(r, 5), **_flags(r[0])})
    return p, out


def round_objects(d, level, rnd):
    addr, kind, data = spawn_list_bytes(d, level, rnd)
    sp = parse_spawn_list(data)
    st_addr, st = start_objects(d, level, rnd)
    return {"level": level, "round": rnd,
            "spawn_list": {"rom": addr, "storage": kind, **sp},
            "start_objects": {"rom": st_addr, "records": st}}


def _overlay(d, level, rnd, objs, out):
    """Round plane A with a marker per object (colour from the type)."""
    import analyse
    from assets.render_round import build_state, render_plane
    from montage import write_png
    a = analyse.Analyser(d, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    ram, vram, cram, _ = build_state(d, a, level, rnd)
    w, h, rows = render_plane(d, ram, vram, cram, level, rnd, "a")
    rows = [bytearray(r) for r in rows]
    recs = [r for g in objs["spawn_list"]["groups"].values() for r in g["records"]]
    recs += objs["start_objects"]["records"]
    for r in recs:
        t = r["type"]
        col = bytes(((t * 97) % 200 + 55, (t * 57) % 200 + 55, (t * 31) % 200 + 55))
        for dy in range(-6, 7):
            for dx in range(-6, 7):
                if max(abs(dx), abs(dy)) in (5, 6):
                    x, y = r["x"] + dx, r["y"] + dy
                    if 0 <= x < w and 0 <= y < h:
                        rows[y][3 * x:3 * x + 3] = col
    write_png(out, w, h, [bytes(r) for r in rows])


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("level", type=int, nargs="?")
    ap.add_argument("round", type=int, nargs="?")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--json", action="store_true", help="print JSON")
    ap.add_argument("--overlay", action="store_true",
                    help="also write build/spawns/L-R.png (plane A + markers)")
    ap.add_argument("--rom")
    args = ap.parse_args(argv)
    d = load_rom(args.rom).data
    if args.all:
        jobs = [(lv, r) for lv, n in enumerate(ROUNDS_PER_LEVEL) for r in range(n)]
    elif args.level is None or args.round is None:
        ap.error("give LEVEL ROUND or --all")
    else:
        jobs = [(args.level, args.round)]
    outdir = ROOT / "build" / "spawns"
    outdir.mkdir(parents=True, exist_ok=True)
    for lv, r in jobs:
        objs = round_objects(d, lv, r)
        n = sum(len(g["records"]) for g in objs["spawn_list"]["groups"].values())
        print(f"{lv}-{r}: spawn list ${objs['spawn_list']['rom']:06X} "
              f"({objs['spawn_list']['storage']}), {n} records; "
              f"{len(objs['start_objects']['records'])} start objects")
        if args.json:
            print(json.dumps(objs, indent=1))
        (outdir / f"{lv}-{r}.json").write_text(json.dumps(objs, indent=1))
        if args.overlay:
            _overlay(d, lv, r, objs, outdir / f"{lv}-{r}.png")


if __name__ == "__main__":
    main()
