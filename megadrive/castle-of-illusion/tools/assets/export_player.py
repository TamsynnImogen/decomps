#!/usr/bin/env python3
"""Export Mickey's animations: every frame drawn with the art the game
streams for it (docs/sprites.md, "Player art").

    export_player.py [--out extracted/player] [--rom PATH]

The player's animation table is $021A56 (set by the player code, tile
base $0040). Unlike other objects, the player's tiles are not resident:
when a frame is shown, the animation stepper ($00C5DC) copies header byte
5 of the frame's mapping to the slot (+$30) and requests LoadPlayerArt
($00D486), which uploads 32 tiles (1,024 bytes, uncompressed) from
PlayerArt[id - 1] (table $016B80, 72 entries) to VRAM $0800 (tile $40).
This exporter does the same for each frame, with the forest's palette
(round 0-0; the player uses palette line 0).

Output (git-ignored): AA_FF.png per animation id and frame (unset pixels
black), art_NN.png per art block (32 tiles), player.json (per animation:
delay, frames with art id (0: not drawn, art supplied by other code),
mirroring, origin, pieces).
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "trace_analyser")]

from common.rom import load_rom  # noqa: E402

PLAYER_ANIMS = 0x021A56
PLAYER_ART = 0x016B80
PLAYER_ART_COUNT = 72
TILE_BASE = 0x0040
ART_VRAM = 0x0800


def art_block(d, art_id):
    p = int.from_bytes(d[PLAYER_ART + 4 * (art_id - 1):PLAYER_ART + 4 * art_id], "big")
    return p, bytes(d[p:p + 0x400])


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "extracted" / "player"))
    ap.add_argument("--rom")
    args = ap.parse_args(argv)
    import analyse
    import render_round as rr
    import sprites
    from assets.palette import md_to_rgb
    from montage import write_png
    rom = load_rom(args.rom)
    d = rom.data
    a = analyse.Analyser(d, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    _, vram0, cram, _ = rr.build_state(d, a, 0, 0)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    # the table ends where the first animation starts: the smallest offset
    # among its own entries (here $50: 40 animations)
    n_anims, k = 1 << 16, 0
    while k < n_anims:
        n_anims = min(n_anims, int.from_bytes(d[PLAYER_ANIMS + 2 * k:PLAYER_ANIMS + 2 * k + 2], "big") // 2)
        k += 1
    anims = []
    for k in range(n_anims):
        aid = 2 * k
        count, delay, words = sprites.animation(d, PLAYER_ANIMS, aid)
        frames = []
        maps = [sprites.frame_mapping(d, PLAYER_ANIMS, aid, f) for f in range(count)]
        # art id 0: LoadPlayerArt uploads nothing ($00D49A), the art of the
        # previous frame stays; for a leading 0 that is the cycle's last id
        ids = [m[1][4] for m in maps]
        for f in range(count):
            mir, hdr, pcs = maps[f]
            art = hdr[4]
            # Art id 0 (LoadPlayerArt then uploads nothing, $00D49A) occurs
            # only in animations $4A and $4E, which other code sets
            # ($002950-$0029E0, bank $07 screens) with its own art at these
            # tiles: such frames are listed but not drawn.
            shown = art
            vram = bytearray(vram0)
            if shown:
                vram[ART_VRAM:ART_VRAM + 0x400] = art_block(d, shown)[1]
            w, h, rows, origin = sprites.render_frame(pcs, mir, TILE_BASE, vram, cram) if shown else (0, 0, [], (0, 0))
            name = f"{aid:02X}_{f:02X}.png"
            if w:
                write_png(out / name, w, h, rows)
            frames.append(dict(png=name if w else None, art=art, mirrored=mir, origin=list(origin),
                               pieces=[dict(dx=p.dx, dy=p.dy, width=p.width, height=p.height, tile=f"${p.tile:04X}")
                                       for p in pcs]))
        anims.append(dict(id=aid, delay=delay, frames=frames))
    pal = [md_to_rgb(c) for c in cram[:16]]
    blocks = []
    for i in range(1, PLAYER_ART_COUNT + 1):
        p, data = art_block(d, i)
        rows = []
        for ty in range(4):                      # 8 x 4 tiles, column-major like sprites
            for y in range(8):
                line = bytearray()
                for tx in range(8):
                    t = tx * 4 + ty
                    for x in range(8):
                        b = data[t * 32 + y * 4 + x // 2]
                        line += bytes(pal[b >> 4 if x % 2 == 0 else b & 15])
                rows.append(bytes(line))
        write_png(out / f"art_{i:02X}.png", 64, 32, rows)
        blocks.append(dict(id=i, rom=f"${p:06X}"))
    (out / "player.json").write_text(json.dumps(dict(rom_sha256=rom.sha256, animation_table=f"${PLAYER_ANIMS:06X}",
                                                     art_table=f"${PLAYER_ART:06X}", art=blocks,
                                                     animations=anims), indent=1) + "\n")
    print(f"{n_anims} animations, {sum(len(x['frames']) for x in anims)} frames, {PLAYER_ART_COUNT} art blocks -> {out}")


if __name__ == "__main__":
    main()
