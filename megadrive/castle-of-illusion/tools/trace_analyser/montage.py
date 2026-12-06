#!/usr/bin/env python3
"""Tile PNGs (RGB, 8-bit, as written by libretro_host) into one image.

    montage.py OUT.png IN1.png IN2.png ... [--cols 3] [--scale N]
Stdlib only. For looking at many emulator frames at once; outputs are game
content and belong under build/.
"""
import struct
import sys
import zlib


def read_png(path):
    d = open(path, "rb").read()
    i, idat, w, h = 8, b"", 0, 0
    while i < len(d):
        n = struct.unpack(">I", d[i:i + 4])[0]
        t, c = d[i + 4:i + 8], d[i + 8:i + 8 + n]
        if t == b"IHDR":
            w, h = struct.unpack(">II", c[:8])
        elif t == b"IDAT":
            idat += c
        i += 12 + n
    raw, rows, prev, stride = zlib.decompress(idat), [], bytearray(w * 3), w * 3 + 1
    for y in range(h):
        f, line = raw[y * stride], bytearray(raw[y * stride + 1:(y + 1) * stride])
        for x in range(len(line)):
            a = line[x - 3] if x >= 3 else 0
            b = prev[x]
            c = prev[x - 3] if x >= 3 else 0
            if f == 1:
                line[x] = (line[x] + a) & 255
            elif f == 2:
                line[x] = (line[x] + b) & 255
            elif f == 3:
                line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    return w, h, rows


def write_png(path, w, h, rows):
    def chunk(t, c):
        return struct.pack(">I", len(c)) + t + c + struct.pack(">I", zlib.crc32(t + c))
    data = zlib.compress(b"".join(b"\0" + r for r in rows))
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(
        ">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", data) + chunk(b"IEND", b""))


def main(argv):
    cols, scale = 3, 1
    if "--scale" in argv:
        k = argv.index("--scale")
        scale = int(argv[k + 1])
        del argv[k:k + 2]
    if "--cols" in argv:
        k = argv.index("--cols")
        cols = int(argv[k + 1])
        del argv[k:k + 2]
    out, ins = argv[0], argv[1:]
    ims = [read_png(p) for p in ins]
    W = max(i[0] for i in ims)
    H = max(i[1] for i in ims)
    nrows = (len(ims) + cols - 1) // cols
    rows = []
    for r in range(nrows):
        for y in range(H):
            line = b""
            for c in range(cols):
                k = r * cols + c
                if k < len(ims) and y < ims[k][1]:
                    line += ims[k][2][y].ljust(W * 3, b"\0")
                else:
                    line += bytes(W * 3)
            rows.append(line)
    if scale > 1:
        rows = [bytes(b for i in range(0, len(r), 3) for _ in range(scale) for b in r[i:i + 3])
                for r in rows for _ in range(scale)]
    write_png(out, W * cols * scale, H * nrows * scale, rows)


if __name__ == "__main__":
    main(sys.argv[1:])
