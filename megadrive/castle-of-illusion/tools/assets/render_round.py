#!/usr/bin/env python3
"""Render a round's background planes from the ROM alone.

    render_round.py LEVEL ROUND [--plane a|b] [--out build/render/L-R-a.png]

Static reconstruction of what the round setup does (docs/levels.md):

0. Level start ($0095D2): common art, base palette, the stage's art and
   palette, ArtLists[level][round].
1. RoundSetup[level][round] (tables at $00DC92..$00DCCA) is scanned for
   `move.l #packed,d1; jsr LoadMapsByIndex`, `move.l/moveq #packed,d0;
   jsr LoadIndexedArt` and `lea pal,a1; jsr LoadPalette`, following calls
   into the shared setup code. Packed index bytes are used low byte first,
   as the game does.
2. Map table entries are decompressed into a virtual 64 KiB work RAM
   (Enigma with the entry's base value, Nemesis raw), indexed art into a
   virtual VRAM, palette lists into a virtual CRAM.
3. The plane fields come from the round header (+14 plane A, +30 plane B:
   map pointer at +8, rows at +12, width at +14). Block definitions are
   at $FF0000 (plane A) / $FF0800 (plane B): observed in the emulator, the
   setting code is not yet located.

Not replayed: data patches some setup routines make after loading (e.g.
`ori.w #$8000` over block definitions at $00DEF6, map pokes at $00DEB2,
the $FF5000 writes at $00DD20) and tiles animated at run time. Compared
with the emulator (docs/levels.md) these are the only differences seen.

    render_round.py --all     every round, both planes

Writes a PNG of the whole plane (game content: build/ only).
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "trace_analyser")]

from common.rom import load_rom  # noqa: E402
from assets.compression import nemesis_decompress, enigma_decompress  # noqa: E402
from assets.palette import decode_sparse, md_to_rgb  # noqa: E402

LOAD_MAPS = 0x00E51E
LOAD_INDEXED_ART = 0x00A78E
LOAD_PALETTE = 0x00CF3E
ROUND_TABLES_OUTER = 0x00DC86
ROUND_HEADERS = 0x00E8F2
MAP_TABLE_END = 0x00E55A
INDEXED_ART_END = 0x00A950
ART_LISTS = 0x003D1C
SETUP_REGION = (0x00DC00, 0x00E4AE)       # round setup code, up to $00E4AE
# Level start ($0095D2), before the round setup, in call order: common
# indexed art ($0095EA; $00960A is skipped only on one Practice-mode
# path), the base palette ($00960E), the stage's art ($0099E6, table
# $0099EE), LoadArtList ($009628) and the stage's palette ($00CF7C, table
# $069004). The stage (`$FFFF42`) selects level and round through the
# byte tables $00A008/$00A024 ($009FF0).
STAGE_LEVEL, STAGE_ROUND, STAGES = 0x00A008, 0x00A024, 28
STAGE_ART = 0x0099EE
STAGE_PALETTES = 0x069004
BLOCK_DEFS = {"a": 0xFF0000, "b": 0xFF0800}
ROUNDS_PER_LEVEL = (6, 4, 4, 10, 4, 1)


def u16(d, a):
    return d[a] << 8 | d[a + 1]


def u32(d, a):
    return u16(d, a) << 16 | u16(d, a + 2)


def packed(v):
    out = []
    for _ in range(4):
        if v & 0xFF:
            out.append(v & 0xFF)
        v >>= 8
    return out


def round_setup_calls(analysis, start):
    """Straight-line scan of a round setup routine; returns
    [(kind, value)] in call order."""
    insns = analysis.instructions
    calls, seen = [], set()

    def walk(pc, depth):
        regs = {}
        while pc in insns and pc not in seen:
            seen.add(pc)
            ins = insns[pc]
            ops = ins.operands
            if ins.mnemonic in ("move.l", "moveq") and ops[0].kind in ("imm", "quick") \
                    and ops[1].kind == "dn":
                regs[f"d{ops[1].reg}"] = ops[0].value & 0xFFFFFFFF
            if ins.mnemonic == "lea" and ops[1].kind == "an" and ops[0].kind in ("absl", "pcd"):
                regs[f"a{ops[1].reg}"] = ops[0].value & 0xFFFFFF
            if ins.flow in ("call", "jump") and ins.target is not None:
                t = ins.target
                if t == LOAD_MAPS and "d1" in regs:
                    calls.append(("maps", regs["d1"]))
                elif t == LOAD_INDEXED_ART and "d0" in regs:
                    calls.append(("art", regs["d0"]))
                elif t == LOAD_PALETTE and "a1" in regs:
                    calls.append(("palette", regs["a1"]))
                elif SETUP_REGION[0] <= t < SETUP_REGION[1] and depth < 3:
                    walk(t, depth + 1)
                if ins.flow == "jump":
                    return
            if ins.flow in ("return", "ijump"):
                return
            pc += ins.length

    walk(start, 0)
    return calls


def setup_routine(d, level, rnd):
    sub = u16(d, ROUND_TABLES_OUTER + 2 * level)          # word addresses
    return u16(d, sub + 2 * rnd)


def round_header(d, level, rnd):
    lst = u32(d, ROUND_HEADERS + 4 * level)
    return u16(d, lst + 2 * rnd)


def stage_of(d, level, rnd):
    """First stage that plays (level, rnd); None for round slots no stage
    uses (0/4)."""
    for st in range(STAGES):
        if d[STAGE_LEVEL + st] == level and d[STAGE_ROUND + st] == rnd:
            return st
    return None


def level_start_calls(d, level, rnd):
    st = stage_of(d, level, rnd)
    calls = [("art", 0x211F22), ("art", 0x132B), ("palette", 0x068D04)]
    if st is not None:
        calls.append(("art", u16(d, STAGE_ART + 2 * st)))
    calls.append(("art_list", None))
    if st is not None:
        calls.append(("palette", STAGE_PALETTES + u16(d, STAGE_PALETTES + 2 * st)))
    return calls


def build_state(d, analysis, level, rnd):
    ram = bytearray(0x10000)
    vram = bytearray(0x10000)
    cram = [0] * 64
    calls = level_start_calls(d, level, rnd) + round_setup_calls(analysis, setup_routine(d, level, rnd))
    for kind, v in calls:
        if kind == "art_list":
            g = ART_LISTS + u16(d, ART_LISTS + 2 * level)
            cnt, off = u16(d, g + 4 * rnd), u16(d, g + 4 * rnd + 2)
            for j in range(cnt + 1):
                e = g + off + 8 * j
                cmd, ptr = u32(d, e), u32(d, e + 4)
                addr = (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14
                tiles, _ = nemesis_decompress(d, ptr)
                vram[addr:addr + len(tiles)] = tiles[:0x10000 - addr]
        if kind == "maps":
            for i in packed(v):
                e = MAP_TABLE_END + 10 * i - 10
                ptr, dest, base = u32(d, e), u32(d, e + 4), u16(d, e + 8)
                if ptr & 1:
                    data, _ = nemesis_decompress(d, ptr & ~1)
                else:
                    data, _ = enigma_decompress(d, ptr, base)
                o = dest & 0xFFFF
                ram[o:o + len(data)] = data[:0x10000 - o]
        elif kind == "art":
            for i in packed(v):
                e = INDEXED_ART_END + 8 * i - 8
                cmd, ptr = u32(d, e), u32(d, e + 4)
                addr = (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14
                tiles, _ = nemesis_decompress(d, ptr)
                vram[addr:addr + len(tiles)] = tiles[:0x10000 - addr]
        elif kind == "palette":
            cols, _ = decode_sparse(d, v)
            for k, c in cols.items():
                cram[k] = c
    return ram, vram, cram, calls


def render_plane(d, ram, vram, cram, level, rnd, plane):
    hdr = round_header(d, level, rnd)
    p = hdr + (14 if plane == "a" else 30)
    map_ptr, rows, width = u32(d, p + 8), u16(d, p + 12), u16(d, p + 14)
    defs = BLOCK_DEFS[plane] & 0xFFFF
    pal = [md_to_rgb(c) for c in cram]
    W, H = width * 16, rows * 16
    img = [bytearray(W * 3) for _ in range(H)]
    m = map_ptr & 0xFFFF
    for by in range(rows):
        for bx in range(width):
            blk = ram[m + by * width + bx]
            for k in range(4):
                w = u16(ram, defs + 8 * blk + 2 * k)
                tile, line = w & 0x7FF, w >> 13 & 3
                hf, vf = w & 0x800, w & 0x1000
                ox, oy = bx * 16 + (k & 1) * 8, by * 16 + (k >> 1) * 8
                for y in range(8):
                    ty = 7 - y if vf else y
                    row = vram[tile * 32 + ty * 4: tile * 32 + ty * 4 + 4]
                    line_out = img[oy + y]
                    for x in range(8):
                        tx = 7 - x if hf else x
                        px = row[tx // 2] >> (4 if tx % 2 == 0 else 0) & 15
                        if px:
                            o = (ox + x) * 3
                            line_out[o:o + 3] = bytes(pal[line * 16 + px])
    return W, H, [bytes(r) for r in img]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("level", type=int, nargs="?")
    ap.add_argument("round", type=int, nargs="?")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--plane", choices="ab", default="a")
    ap.add_argument("--rom")
    ap.add_argument("--out")
    args = ap.parse_args(argv)
    import analyse
    from montage import write_png
    rom = load_rom(args.rom)
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    if args.all:
        jobs = [(lv, r, pl) for lv, n in enumerate(ROUNDS_PER_LEVEL)
                for r in range(n) for pl in "ab"]
    elif args.level is None or args.round is None:
        ap.error("give LEVEL ROUND or --all")
    else:
        jobs = [(args.level, args.round, args.plane)]
    for lv, r, pl in jobs:
        ram, vram, cram, calls = build_state(rom.data, a, lv, r)
        if not args.all:
            print("setup calls:", ", ".join(k if v is None else f"{k} {v:#x}" for k, v in calls))
        w, h, rows = render_plane(rom.data, ram, vram, cram, lv, r, pl)
        out = Path(args.out) if args.out and not args.all else \
            ROOT / "build" / "render" / f"{lv}-{r}-{pl}.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        write_png(out, w, h, rows)
        print(f"wrote {out} ({w}x{h})")

if __name__ == "__main__":
    main()
