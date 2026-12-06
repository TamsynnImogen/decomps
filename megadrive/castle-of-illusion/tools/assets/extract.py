#!/usr/bin/env python3
"""Extract tiles, tilemaps and palettes from the user's ROM.

    extract.py [--rom ROM] [--out extracted] [--palette ADDR[:LINE]]

Writes (deterministically; same ROM -> byte-identical files):
  <out>/manifest.json            every block: ROM offset, format, sizes,
                                 evidence, output files and their SHA-256
  <out>/tiles/<ADDR>.png         Nemesis tile sheets, 16 tiles per row
  <out>/tiles/<ADDR>.bin         raw 4bpp tiles (Mega Drive layout)
  <out>/tilemaps/<ADDR>.json     Enigma maps as decoded entries
  <out>/palettes/<ADDR>.json/.png

Tiles are drawn in grey (index 0-15) unless --palette gives a palette block
and line; which palette each tile set belongs to is not yet recorded.

The output is the game's copyrighted content: it stays local (extracted/
is git-ignored) and must never be committed or shared.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]

from common.rom import load_rom  # noqa: E402
from assets.compression import nemesis_decompress, enigma_decompress  # noqa: E402
from assets.palette import decode_sparse, md_to_rgb, grey_line  # noqa: E402
from assets.inventory import build as build_inventory  # noqa: E402
from montage import write_png  # noqa: E402

TILES_PER_ROW = 16


def tiles_to_rows(tiles: bytes, colours) -> tuple[int, int, list[bytes]]:
    n = len(tiles) // 32
    cols = min(TILES_PER_ROW, n)
    nrows = (n + cols - 1) // cols
    w, h = cols * 8, nrows * 8
    img = [bytearray(w * 3) for _ in range(h)]
    for t in range(n):
        tx, ty = (t % cols) * 8, (t // cols) * 8
        for y in range(8):
            row = tiles[t * 32 + y * 4: t * 32 + y * 4 + 4]
            for x in range(8):
                px = row[x // 2] >> (4 if x % 2 == 0 else 0) & 15
                o = (tx + x) * 3
                img[ty + y][o:o + 3] = bytes(colours[px])
    return w, h, [bytes(r) for r in img]


def map_entry(w: int) -> dict:
    return {"tile": w & 0x7FF, "hflip": bool(w & 0x800), "vflip": bool(w & 0x1000),
            "palette": w >> 13 & 3, "priority": bool(w & 0x8000)}


def sha(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom")
    ap.add_argument("--out", default=str(ROOT / "extracted"))
    ap.add_argument("--palette", help="palette block address (hex), optional :line")
    args = ap.parse_args(argv)

    rom = load_rom(args.rom)
    d = rom.data
    out = Path(args.out)
    for sub in ("tiles", "tilemaps", "palettes"):
        (out / sub).mkdir(parents=True, exist_ok=True)

    colours = grey_line()
    if args.palette:
        addr, _, line = args.palette.partition(":")
        cols, _ = decode_sparse(d, int(addr, 16))
        base = int(line or 0) * 16
        colours = [md_to_rgb(cols.get(base + i, 0)) for i in range(16)]

    inv = build_inventory(d)
    manifest = {"rom_sha256": rom.sha256, "tool": "tools/assets/extract.py",
                "palette_for_tiles": args.palette or "grey", "blocks": []}
    for b in sorted(inv.blocks.values(), key=lambda b: b["addr"]):
        name = f"{b['addr']:06X}"
        files = []
        if b["format"] == "nemesis":
            tiles, _ = nemesis_decompress(d, b["addr"])
            raw = out / "tiles" / f"{name}.bin"
            raw.write_bytes(tiles)
            png = out / "tiles" / f"{name}.png"
            write_png(png, *tiles_to_rows(tiles, colours))
            files = [raw, png]
        elif b["format"] == "enigma":
            words, _ = enigma_decompress(d, b["addr"])
            entries = [map_entry(words[i] << 8 | words[i + 1]) for i in range(0, len(words), 2)]
            js = out / "tilemaps" / f"{name}.json"
            js.write_text(json.dumps({"rom_offset": b["addr"], "entries": entries}, indent=0))
            files = [js]
        else:
            cols, _ = decode_sparse(d, b["addr"])
            js = out / "palettes" / f"{name}.json"
            js.write_text(json.dumps({"rom_offset": b["addr"],
                                      "colours": {str(k): v for k, v in sorted(cols.items())}}))
            sw = [bytearray(16 * 8 * 3) for _ in range(4 * 8)]
            for idx, c in cols.items():
                rgb = bytes(md_to_rgb(c))
                for y in range(8):
                    for x in range(8):
                        o = ((idx % 16) * 8 + x) * 3
                        sw[(idx // 16) * 8 + y][o:o + 3] = rgb
            png = out / "palettes" / f"{name}.png"
            write_png(png, 128, 32, [bytes(r) for r in sw])
            files = [js, png]
        manifest["blocks"].append({**b, "files": {
            str(f.relative_to(out)): sha(f) for f in files}})
    (out / "manifest.json").write_text(json.dumps(manifest, indent=1))
    print(f"wrote {len(manifest['blocks'])} blocks to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
