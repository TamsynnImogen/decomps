#!/usr/bin/env python3
"""Export each round's static load recipe for the native engine.

    round_recipes.py [--out native/assets/data/round_recipes.txt] [--golden FILE]

For every (level, round) the loads render_round.py replays statically
(level start + the calls found in the round setup code, `execute=False`)
are written as one line per operation. Only numbers that locate data in
the ROM (addresses, indices, destinations) are written, never the data,
so the file can be committed. coi-assets (native/assets/src/rounds.rs)
replays it against the user's ROM.

    R level round                      start of a round
    art PACKED                         LoadIndexedArt d0 (indices low byte first)
    art_list                           ArtLists[level][round]
    palette ADDR                       LoadPalette a1
    maps PACKED                        LoadMapsByIndex d1
    ram_art INDEX                      LoadIndexedRamArt d0
    poke_l DEST VALUE                  move.l #VALUE,DEST (work RAM)
    anim A1 D7 VRAMBASE                SetupAnimSlots, first tick

--golden also writes the SHA-256 of each static plane render (RGB rows)
for the Rust test.
"""

from __future__ import annotations

import argparse
import hashlib
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "trace_analyser"), str(ROOT / "tools" / "assets")]

from common.rom import load_rom  # noqa: E402
import render_round as rr  # noqa: E402


def recipe(d, a, lv, r):
    calls = rr.level_start_calls(d, lv, r) + rr.round_setup_calls(a, rr.setup_routine(d, lv, r))
    out = [f"R {lv} {r}"]
    for k, v in calls:
        if k == "art_list":
            out.append("art_list")
        elif k in ("art", "maps", "palette", "ram_art"):
            out.append(f"{k} {v:X}")
        elif k == "poke_l":
            out.append(f"poke_l {v[0]:X} {v[1]:X}")
        elif k == "anim":
            out.append(f"anim {v[0]:X} {v[1]:X} {(v[2] if v[2] is not None else 0):X}")
        else:
            raise ValueError(k)
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "native/assets/data/round_recipes.txt"))
    ap.add_argument("--golden")
    args = ap.parse_args(argv)
    import analyse
    rom = load_rom()
    d = rom.data
    a = analyse.Analyser(d, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    lines = ["# Static round load recipes (tools/assets/round_recipes.py). Addresses",
             "# and indices only; no game data. Values in hex except level/round."]
    golden = ["# SHA-256 of static plane renders (render_round.build_state(execute=False)",
              "# + render_plane), RGB rows top to bottom. level round plane width height sha256"]
    for lv, n in enumerate(rr.ROUNDS_PER_LEVEL):
        for r in range(n):
            lines += recipe(d, a, lv, r)
            if args.golden:
                ram, vram, cram, _ = rr.build_state(d, a, lv, r, execute=False)
                for pl in "ab":
                    w, h, rows = rr.render_plane(d, ram, vram, cram, lv, r, pl)
                    golden.append(f"{lv} {r} {pl} {w} {h} {hashlib.sha256(b''.join(rows)).hexdigest()}")
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text("\n".join(lines) + "\n")
    if args.golden:
        Path(args.golden).write_text("\n".join(golden) + "\n")
    print(f"wrote {args.out}")


if __name__ == "__main__":
    main()
