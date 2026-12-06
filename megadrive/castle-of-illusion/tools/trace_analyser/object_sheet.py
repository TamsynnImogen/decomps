#!/usr/bin/env python3
"""Contact sheets of object types from census output (object_census.py).

    object_sheet.py CENSUS_DIR [CENSUS_DIR...] [--types 3C,50] [--per-sheet 30]

For each type, up to three of its largest captured sprites go in one cell,
labelled with the hex type id (built-in 3x5 pixel font). Sheets are written
to build/census_sheets/sheet_NN.png; the type order is printed.
"""

from __future__ import annotations

import argparse
import glob
import json
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools" / "trace_analyser")]
from montage import write_png  # noqa: E402

FONT = {  # 3x5, rows top to bottom, bit 2 = left column
    "0": [7, 5, 5, 5, 7], "1": [2, 6, 2, 2, 7], "2": [7, 1, 7, 4, 7], "3": [7, 1, 7, 1, 7],
    "4": [5, 5, 7, 1, 1], "5": [7, 4, 7, 1, 7], "6": [7, 4, 7, 5, 7], "7": [7, 1, 1, 1, 1],
    "8": [7, 5, 7, 5, 7], "9": [7, 5, 7, 1, 7], "A": [7, 5, 7, 5, 5], "B": [6, 5, 6, 5, 6],
    "C": [7, 4, 4, 4, 7], "D": [6, 5, 5, 5, 6], "E": [7, 4, 7, 4, 7], "F": [7, 4, 7, 4, 4],
}
CELL_W, CELL_H, SCALE = 200, 120, 3


def read_png(path):
    data = Path(path).read_bytes()
    pos, w, h, idat = 8, 0, 0, b""
    while pos < len(data):
        n, = struct.unpack(">I", data[pos:pos + 4])
        typ, body = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + n]
        if typ == b"IHDR":
            w, h = struct.unpack(">II", body[:8])
        elif typ == b"IDAT":
            idat += body
        pos += 12 + n
    raw = zlib.decompress(idat)
    rows, stride, prev = [], w * 3, bytearray(w * 3)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - 3] if i >= 3 else 0
            b, c = prev[i], prev[i - 3] if i >= 3 else 0
            if f == 1:
                line[i] = (line[i] + a) & 255
            elif f == 2:
                line[i] = (line[i] + b) & 255
            elif f == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    return w, h, rows


def label(img, x0, y0, text, col=b"\xff\xff\x40"):
    for k, ch in enumerate(text):
        for r, bits in enumerate(FONT[ch]):
            for cx in range(3):
                if bits >> (2 - cx) & 1:
                    for dy in range(2):
                        for dx in range(2):
                            x, y = x0 + k * 8 + cx * 2 + dx, y0 + r * 2 + dy
                            img[y][3 * x:3 * x + 3] = col


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("dirs", nargs="+")
    ap.add_argument("--types")
    ap.add_argument("--per-sheet", type=int, default=30)
    ap.add_argument("--out", default=str(ROOT / "build" / "census_sheets"))
    args = ap.parse_args(argv)
    sprites = {}
    for d in args.dirs:
        for p in glob.glob(str(Path(d) / "sprites" / "*.png")):
            t = Path(p).name.split("_")[0]
            sprites.setdefault(t, []).append(p)
    types = sorted(sprites) if not args.types else [t.upper() for t in args.types.split(",")]
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    cols = 6
    for n in range(0, len(types), args.per_sheet):
        chunk = types[n:n + args.per_sheet]
        rows_n = (len(chunk) + cols - 1) // cols
        W, H = cols * CELL_W, rows_n * CELL_H
        img = [bytearray(b"\x28\x28\x38" * W) for _ in range(H)]
        for i, t in enumerate(chunk):
            cx, cy = (i % cols) * CELL_W, (i // cols) * CELL_H
            for y in range(CELL_H):
                for x in (0, CELL_W - 1):
                    img[cy + y][3 * (cx + x):3 * (cx + x) + 3] = b"\x50\x50\x60"
            label(img, cx + 3, cy + 3, t)
            cands = []
            for p in sprites.get(t, []):
                w, h, rows = read_png(p)
                cands.append((w * h, w, h, rows))
            cands.sort(key=lambda c: -c[0])
            x = cx + 4
            for _, w, h, rows in cands[:3]:
                s = SCALE if w * SCALE <= 90 and h * SCALE <= CELL_H - 18 else 2 if w * 2 <= 120 and h * 2 <= CELL_H - 18 else 1
                if x + w * s > cx + CELL_W - 2:
                    break
                for yy in range(min(h * s, CELL_H - 16)):
                    src = rows[yy // s]
                    for xx in range(w * s):
                        px = src[3 * (xx // s):3 * (xx // s) + 3]
                        if px != b"\0\0\0":
                            X = x + xx
                            img[cy + 15 + yy][3 * X:3 * X + 3] = px
                x += w * s + 4
        path = out / f"sheet_{n // args.per_sheet:02d}.png"
        write_png(path, W, H, [bytes(r) for r in img])
        print(path, " ".join(chunk))


if __name__ == "__main__":
    main()
