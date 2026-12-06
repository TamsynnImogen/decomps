#!/usr/bin/env python3
"""Record RAM variables every frame in a libretro core, from power-on.

    frame_trace.py --frames 600 --watch GameState:w,FrameCounter:w,RandomSeed:l
    frame_trace.py --frames 3000 --input "400:START:6,700:START:6" \
                   --watch GameState:w --changes --shots build/traces/shots

--watch   comma list of NAME:SIZE (SIZE b/w/l; NAME from analysis/symbols.toml
          or a hex address like FFDC10). Signed with a trailing 's' (ws, ls).
--input   comma list of FRAME:BUTTONS:DURATION; BUTTONS joined with '+'
          (A B C START UP DOWN LEFT RIGHT).
--changes print only frames where a watched value changed.
--shots   directory for a PNG --shot-delay frames after each GameState change (game content:
          build/ only, never commit).
Output: one line per frame, or --json FILE for the full table.
"""

from __future__ import annotations

import argparse
import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(Path(__file__).parent)]

from common.rom import load_rom  # noqa: E402
from libretro_host import LibretroHost  # noqa: E402


def ram_symbols():
    doc = tomllib.loads((ROOT / "analysis/symbols.toml").read_text())
    return {s["name"]: s["addr"] & 0xFFFFFF for s in doc.get("symbol", [])
            if s["kind"] == "ram"}


def parse_watch(spec, syms):
    out = []
    for item in spec.split(","):
        name, _, size = item.partition(":")
        size = size or "w"
        addr = syms.get(name)
        if addr is None:
            addr = int(name, 16) & 0xFFFFFF
        n = {"b": 1, "w": 2, "l": 4}[size[0]]
        out.append((name, addr, n, size.endswith("s")))
    return out


def parse_input(spec):
    events = []
    for item in filter(None, (spec or "").split(",")):
        f, b, d = item.split(":")
        events.append((int(f), int(f) + int(d), set(b.split("+"))))
    return events


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom")
    ap.add_argument("--core")
    ap.add_argument("--frames", type=int, default=600)
    ap.add_argument("--watch", default="GameState:w,FrameCounter:w,"
                    "LagFrameCount:w,RandomSeed:l")
    ap.add_argument("--input")
    ap.add_argument("--changes", action="store_true")
    ap.add_argument("--shots")
    ap.add_argument("--shot-delay", type=int, default=20,
                    help="frames after a GameState change before the PNG")
    ap.add_argument("--json")
    args = ap.parse_args(argv)

    rom = load_rom(args.rom)
    watch = parse_watch(args.watch, ram_symbols())
    events = parse_input(args.input)
    h = LibretroHost(rom.path, core=args.core, workdir=ROOT / "build/emu")
    h.calibrate_ram_order()
    if args.shots:
        Path(args.shots).mkdir(parents=True, exist_ok=True)

    rows, prev, prev_gs, shot_at = [], None, None, {}
    for _ in range(args.frames):
        f = h.frame_number
        held = set().union(*[b for s, e, b in events if s <= f < e])
        h.run(1, held)
        r = h.ram()
        vals = []
        for name, addr, n, signed in watch:
            vals.append(int.from_bytes(r[addr & 0xFFFF:(addr & 0xFFFF) + n],
                                       "big", signed=signed))
        row = {"frame": h.frame_number, **{w[0]: v for w, v in zip(watch, vals)}}
        rows.append(row)
        if not args.changes or vals != prev:
            print(h.frame_number, " ".join(
                f"{w[0]}={v if w[3] else hex(v)}" for w, v in zip(watch, vals)),
                "+".join(sorted(held)) if held else "", flush=True)
        prev = vals
        gs = int.from_bytes(r[0xF300:0xF302], "big")
        if args.shots and gs != prev_gs:
            shot_at[h.frame_number + args.shot_delay] = gs
        if h.frame_number in shot_at:
            h.screenshot_png(Path(args.shots) /
                             f"{h.frame_number:06d}_gs{shot_at.pop(h.frame_number):02X}.png")
        prev_gs = gs
    if args.json:
        Path(args.json).write_text(json.dumps(rows))
    return 0


if __name__ == "__main__":
    sys.exit(main())
