#!/usr/bin/env python3
"""Sprite mappings and animations (docs/sprites.md).

Format, from the sprite builder `BuildObjectSprites` ($001AB6):

* Animation table (object +$06): word offsets, indexed by the animation id
  (object +$0A, an even byte offset), from the table start.
* Animation: byte (frame count n), byte (frame delay), then one word
  per frame: (offset + 2) from the word list start, bit 15 = draw
  mirrored.
* Frame mapping: byte n-1 (negative = nothing drawn), 5 header bytes
  (bytes 1-2 -> object +$20/+$21 normally, bytes 3-4 when mirrored), then n
  pieces of 5 bytes: dy (signed), size (VDP sprite size: width-1 in bits
  2-3, height-1 in bits 0-1), tile word (added to object +$04), dx (signed).
* Mirrored: tile word ^ $0800 (H flip), x = -(dx + width).
* Screen position: object x/y + $80 - camera (unless object +$02 bit 3).
"""

from __future__ import annotations

from dataclasses import dataclass


def _u16(b, a):
    return b[a] << 8 | b[a + 1]


def _s8(v):
    return v - 256 if v & 0x80 else v


@dataclass
class Piece:
    dy: int
    size: int
    tile: int        # tile word before adding the object's base
    dx: int

    @property
    def width(self):
        return ((self.size >> 2 & 3) + 1) * 8

    @property
    def height(self):
        return ((self.size & 3) + 1) * 8


def animation(rom, table, anim_id):
    """(frame count, delay, [frame words]). The count is the wrap point of
    the frame index ($001ADA: addq / cmp / reset to 0)."""
    a = table + _u16(rom, table + anim_id)
    count, delay = rom[a], rom[a + 1]
    return count, delay, [_u16(rom, a + 2 + 2 * i) for i in range(count)]


def frame_mapping(rom, table, anim_id, frame):
    """(mirrored, header bytes, [Piece])."""
    a = table + _u16(rom, table + anim_id)
    base = a + 2
    w = _u16(rom, base + 2 * frame)
    mirrored = bool(w & 0x8000)
    m = base + ((w - 2) & 0x7FFF)
    n = rom[m]
    if n & 0x80:
        return mirrored, bytes(rom[m + 1:m + 6]), []
    hdr = bytes(rom[m + 1:m + 6])
    pieces = []
    for k in range(n + 1):
        p = m + 6 + 5 * k
        pieces.append(Piece(_s8(rom[p]), rom[p + 1], _u16(rom, p + 2), _s8(rom[p + 4])))
    return mirrored, hdr, pieces


def sprite_entries(pieces, mirrored, base_tile, sx, sy):
    """SAT-like (y, size, tile word, x) in VDP coordinates ($80 = screen
    edge) for an object at VDP position (sx, sy); off-range pieces are
    dropped as the game does."""
    out = []
    for p in pieces:
        y = sy + p.dy
        if not 0x60 <= y < 0x180:
            continue
        if mirrored:
            tile = (p.tile ^ 0x0800) + base_tile
            x = sx - (p.dx + p.width)
        else:
            tile = p.tile + base_tile
            x = sx + p.dx
        if not 0x60 <= x < 0x1E0:
            continue
        out.append((y & 0xFFFF, p.size, tile & 0xFFFF, x & 0xFFFF))
    return out


# ---------------------------------------------------------------- per type
TYPE_TABLE_W = 0x001D40      # word handler addresses, types < $C8
TYPE_TABLE_L = 0x001ED0      # long handler addresses, types $C8..
TYPE_LIMIT_L = 38
SET_ANIM = (0x001CE4, 0x001CE8, 0x00CBE0)   # ObjNextStateSetAnim, ObjSetAnim, player


def type_handler(rom, t):
    if t < 0xC8:
        return _u16(rom, TYPE_TABLE_W + 2 * t)
    i = t - 0xC8
    if i >= TYPE_LIMIT_L:
        return None
    a = TYPE_TABLE_L + 4 * i
    return _u16(rom, a) << 16 | _u16(rom, a + 2)


def _table_targets(rom, tab):
    out = []
    for k in range(tab.count):
        if k in tab.skip:
            continue
        a = tab.addr + k * tab.stride
        if tab.fmt == "word_abs":
            out.append(_u16(rom, a))
        elif tab.fmt in ("word_rel", "word_rel_u"):
            v = _u16(rom, a)
            if tab.fmt == "word_rel" and v & 0x8000:
                v -= 0x10000
            out.append(tab.addr + v)
        elif tab.fmt == "long_abs":
            out.append((_u16(rom, a) << 16 | _u16(rom, a + 2)) & 0xFFFFFF)
        elif tab.fmt == "byte_rel":
            out.append(tab.base + rom[a])
    return out


def type_sprite_setup(analysis, t, limit=600):
    """Static search from the type's handler: immediate stores to the
    object's animation table (+$06) and tile base (+$04), in the order the
    breadth-first walk meets them. Follows branches, calls and jump tables
    loaded with `lea`. Returns ([anim tables], [tile bases], [anim ids]);
    anim ids come from `moveq #n,d0` just before a call to a set-animation
    helper, or `move.b #n,(+$0A)`."""
    rom = analysis.rom
    start = type_handler(rom, t)
    if start is None or start not in analysis.instructions:
        return [], [], []
    tables = {tb.addr: tb for tb in analysis.tables.values()}
    seen, queue, anims, bases, anim_ids = {start}, [start], [], [], []
    d0 = {}
    while queue and len(seen) < limit:
        pc = queue.pop(0)
        ins = analysis.instructions.get(pc)
        if ins is None:
            continue
        ops = ins.operands
        if len(ops) == 2 and ops[0].kind == "imm" and ops[1].kind == "d16" and ops[1].reg == 0:
            if ins.mnemonic == "move.l" and ops[1].value == 6:
                v = ops[0].value & 0xFFFFFF
                if v not in anims:
                    anims.append(v)
            elif ins.mnemonic == "move.w" and ops[1].value == 4:
                v = ops[0].value & 0xFFFF
                if v not in bases:
                    bases.append(v)
        if ins.mnemonic == "moveq" and ops[1].kind == "dn" and ops[1].reg == 0:
            d0[pc] = ops[0].value & 0xFF
        if ins.flow in ("call", "jump") and ins.target in SET_ANIM:
            prev = max((a for a in d0 if pc - 12 <= a < pc), default=None)
            if prev is not None and d0[prev] not in anim_ids:
                anim_ids.append(d0[prev])
        if (ins.mnemonic == "move.b" and len(ops) == 2 and ops[0].kind == "imm"
                and ops[1].kind == "d16" and ops[1].reg == 0 and ops[1].value == 0xA):
            if ops[0].value & 0xFF not in anim_ids:
                anim_ids.append(ops[0].value & 0xFF)
        succ = []
        if ins.mnemonic == "lea" and ops and ops[0].kind in ("pcd", "absl", "absw"):
            tab = tables.get(ops[0].value & 0xFFFFFF)
            if tab is not None:
                succ += _table_targets(rom, tab)
        if ins.target is not None and ins.flow in ("jump", "cond", "call"):
            succ.append(ins.target)
        if ins.flow not in ("jump", "return", "ijump"):
            succ.append(pc + ins.length)
        for s in succ:
            if s not in seen and s in analysis.instructions:
                seen.add(s)
                queue.append(s)
    return anims, bases, anim_ids


# ---------------------------------------------------------------- enemies
ENEMY_TABLE = 0x0589FC


def round_enemies(rom, level, rnd):
    """The per-round table used by $0589A6: {type: (tile base, points)}.
    Points (object +$2E) are doubled on Hard. Boss rounds have no entry of
    their own (their slot runs past the level's table: only regular enemies
    use the table); they return {}."""
    a1 = ENEMY_TABLE + _u16(rom, ENEMY_TABLE + 2 * level)
    n = _u16(rom, a1 + 4 * rnd)
    p = a1 + _u16(rom, a1 + 4 * rnd + 2)
    starts = sorted({ENEMY_TABLE + _u16(rom, ENEMY_TABLE + 2 * i) for i in range(6)})
    end = next((x for x in starts if x > a1), ENEMY_TABLE + 0x200)
    if p + 6 * (n + 1) > end:
        return {}
    return {_u16(rom, p + 6 * k): (_u16(rom, p + 6 * k + 2), _u16(rom, p + 6 * k + 4))
            for k in range(n + 1)}


def render_frame(pieces, mirrored, base_tile, vram, cram):
    """RGB rows of one mapping frame, origin at the object position.
    Returns (width, height, rows, (origin x, origin y))."""
    from assets.palette import md_to_rgb
    ents = []
    for p in pieces:
        if mirrored:
            ents.append((-(p.dx + p.width), p.dy, p, (p.tile ^ 0x0800) + base_tile))
        else:
            ents.append((p.dx, p.dy, p, p.tile + base_tile))
    if not ents:
        return 0, 0, [], (0, 0)
    x0 = min(e[0] for e in ents); y0 = min(e[1] for e in ents)
    x1 = max(e[0] + e[2].width for e in ents); y1 = max(e[1] + e[2].height for e in ents)
    W, H = x1 - x0, y1 - y0
    img = [bytearray(W * 3) for _ in range(H)]
    pal = [md_to_rgb(c) for c in cram]
    for x, y, p, tw in reversed(ents):          # first piece on top
        tw &= 0xFFFF
        tile, line, hf, vf = tw & 0x7FF, tw >> 13 & 3, tw & 0x800, tw & 0x1000
        cols, rows = p.width // 8, p.height // 8
        for cx in range(cols):
            for cy in range(rows):
                t = tile + cx * rows + cy                 # column-major
                ox = x - x0 + 8 * ((cols - 1 - cx) if hf else cx)
                oy = y - y0 + 8 * ((rows - 1 - cy) if vf else cy)
                for py in range(8):
                    ty = 7 - py if vf else py
                    row = vram[(t * 32 + ty * 4) & 0xFFFF:(t * 32 + ty * 4 + 4) & 0xFFFF or None]
                    if len(row) < 4:
                        continue
                    for px in range(8):
                        tx = 7 - px if hf else px
                        v = row[tx // 2] >> (4 if tx % 2 == 0 else 0) & 15
                        if v:
                            o = (ox + px) * 3
                            img[oy + py][o:o + 3] = bytes(pal[line * 16 + v])
    return W, H, [bytes(r) for r in img], (-x0, -y0)


def main(argv=None):
    import argparse
    import sys
    from pathlib import Path
    root = Path(__file__).resolve().parents[2]
    sys.path[:0] = [str(root / "tools"), str(root / "tools" / "disassembler"),
                    str(root / "tools" / "trace_analyser")]
    from common.rom import load_rom
    import analyse
    from assets.render_round import build_state
    from montage import write_png
    ap = argparse.ArgumentParser(description="Draw a round's enemies from the ROM.")
    ap.add_argument("level", type=int)
    ap.add_argument("round", type=int)
    ap.add_argument("--rom")
    args = ap.parse_args(argv)
    d = load_rom(args.rom).data
    a = analyse.Analyser(d, *analyse.load_symbols(root / "analysis" / "symbols.toml")).run()
    ram, vram, cram, _ = build_state(d, a, args.level, args.round)
    cells = []
    for t, (base, pts) in sorted(round_enemies(d, args.level, args.round).items()):
        anims, _, ids = type_sprite_setup(a, t)
        if not anims or not ids:
            print(f"type {t:02X}: no static animation found")
            continue
        mir, _, pcs = frame_mapping(d, anims[0], ids[0], 0)
        w, h, rows, _ = render_frame(pcs, mir, base, vram, cram)
        print(f"type {t:02X}: bank ${anims[0]:06X} anim {ids[0]} base ${base:04X} points {pts} -> {w}x{h}")
        if w:
            cells.append((w, h, rows))
    if not cells:
        return
    W = sum(c[0] for c in cells) + 8 * (len(cells) + 1)
    H = max(c[1] for c in cells) + 16
    img = [bytearray(b"\x30\x30\x40" * W) for _ in range(H)]
    x = 8
    for w, h, rows in cells:
        for y, r in enumerate(rows):
            line = img[8 + y]
            for i in range(w):
                px = r[3 * i:3 * i + 3]
                if px != b"\0\0\0":
                    line[3 * (x + i):3 * (x + i) + 3] = px
        x += w + 8
    out = root / "build" / "sprites" / f"enemies-{args.level}-{args.round}.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    write_png(out, W, H, [bytes(r) for r in img])
    print("wrote", out)


if __name__ == "__main__":
    main()
