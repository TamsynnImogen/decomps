#!/usr/bin/env python3
"""Export every round as data: maps, block definitions, collision, objects,
and the art/palette loads that make it up (docs/assets.md, "Levels").

    export_levels.py [--out extracted/levels] [--rom PATH] [--only L-R ...]

Per round, into OUT/L-R/ (git-ignored: game content):

* round.json: the round header decoded (scroll and parallax routines,
  collision table number, camera window, both planes' start position,
  size and map address), the stage number, plane A/B block maps (one byte
  per 16x16 block, row-major), block definitions (256 blocks x 4 VDP
  name-table entries: tile, palette line, flips, priority), the 256-entry
  collision type table, the collision grid (type of every plane A block),
  the object placements (spawns.py), the 64-colour palette, and the loads
  that built the round: what art went to which VRAM address and which
  palettes were applied (the tileset <-> palette association).
* plane_a.png, plane_b.png: the planes drawn from that data.
* sprites/TT_AA_FF.png: every frame of every animation of the round's
  regular enemies (type, animation id, frame), drawn with the round's
  tiles and palette; "enemies" in round.json lists them with timing and
  mapping pieces (export_enemies).

The state comes from render_round.build_state(execute=True): the
level-start loads replayed statically, then the round setup routine run
on the 68000 emulator (routine_runner.py) and one animation tick, which is
how the planes were verified against the game (docs/levels.md). The
collision table is what LoadRoundHeader ($00E896) loads: Enigma block 68
($00EF28, via the map table) to $FFA000, word index, 256 bytes per table;
table 0 means "all zero" (the clear at $00E8C0 is all that happens).
Setup loads are listed from the static scan of the setup code
(round_setup_calls); the executed routine may differ where it branches.

Same ROM in -> identical files out (no timestamps).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "trace_analyser")]

from common.rom import load_rom  # noqa: E402
from assets.compression import enigma_decompress, nemesis_decompress  # noqa: E402
from assets.palette import md_to_rgb  # noqa: E402
import render_round as rr  # noqa: E402
import spawns  # noqa: E402

COLLISION_MAP_ENTRY = 68


def s16(v):
    return v - 0x10000 if v & 0x8000 else v


def collision_table(d, number):
    """The 256 bytes LoadCollisionTypes copies for table `number`."""
    if number == 0:
        return [0] * 256
    e = rr.MAP_TABLE_END + 10 * COLLISION_MAP_ENTRY - 10
    ptr, base = rr.u32(d, e), rr.u16(d, e + 8)
    bank, _ = (nemesis_decompress(d, ptr & ~1) if ptr & 1 else enigma_decompress(d, ptr, base))
    bank = bytes(bank)
    off = rr.u16(bank, 2 * number)
    t = list(bank[off:off + 256])
    # The last table (13, the final round) ends with the bank: the game's
    # copy reads on past it into RAM that is zero there (checked in the
    # emulator), so the export pads with zeros.
    return t + [0] * (256 - len(t))


def plane_header(d, p):
    start_x = rr.u32(d, p + 4)
    return dict(start_y=rr.u16(d, p), start_x=(start_x & 0x7FFFFFFF) >> 16,
                start_x_is_min=bool(start_x & 0x80000000),
                map_ram=rr.u32(d, p + 8) & 0xFFFFFF, rows=rr.u16(d, p + 12), width=rr.u16(d, p + 14))


def entry(w):
    return dict(tile=w & 0x7FF, hflip=bool(w & 0x800), vflip=bool(w & 0x1000),
                line=w >> 13 & 3, priority=bool(w & 0x8000))


def describe_loads(calls):
    out = []
    for kind, v in calls:
        if kind == "art_list":
            out.append(dict(kind="art_list"))
        elif kind in ("art", "maps", "ram_art"):
            out.append(dict(kind=kind, indices=list(rr.packed(v))))
        elif kind == "palette":
            out.append(dict(kind="palette", rom=f"${v:06X}"))
        elif kind == "poke_l":
            out.append(dict(kind="poke_l", ram=f"${v[0] & 0xFFFFFF:06X}", value=f"${v[1]:08X}"))
        elif kind == "anim":
            out.append(dict(kind="anim_slots", records=f"${v[0]:06X}", count=v[1] + 1, vram=f"${v[2]:04X}"))
        elif kind == "executed":
            out.append(dict(kind="setup_routine_executed", rom=f"${v:06X}"))
    return out


def art_loads(d, level, rnd, calls):
    """(ROM block, VRAM byte address, tile count) for every art load."""
    out = []
    for kind, v in calls:
        if kind == "art_list":
            g = rr.ART_LISTS + rr.u16(d, rr.ART_LISTS + 2 * level)
            cnt, off = rr.u16(d, g + 4 * rnd), rr.u16(d, g + 4 * rnd + 2)
            ents = [g + off + 8 * j for j in range(cnt + 1)]
        elif kind == "art":
            ents = [rr.INDEXED_ART_END + 8 * i - 8 for i in rr.packed(v)]
        else:
            continue
        for e in ents:
            cmd, ptr = rr.u32(d, e), rr.u32(d, e + 4)
            addr = (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14
            tiles, _ = nemesis_decompress(d, ptr)
            out.append(dict(rom=f"${ptr:06X}", vram=f"${addr:04X}", tiles=len(tiles) // 32,
                            first_tile=addr // 32))
    return out


def frame_plausible(pieces, base, loaded):
    """A frame is kept only if it looks like a mapping for this art: at
    most 24 pieces, offsets within +-96 pixels, and every tile it draws
    inside art the round loaded. The static search can pick up animation
    ids that belong to another table of the same handler; read with the
    wrong table they decode as garbage, and this filter drops them."""
    if not pieces or len(pieces) > 24:
        return bool(not pieces)
    for p in pieces:
        if abs(p.dx) > 96 or abs(p.dy) > 96:
            return False
        t0 = (p.tile + base) & 0x7FF
        for t in range(t0, t0 + p.width * p.height // 64):
            if not any(a <= t < b for a, b in loaded):
                return False
    return True


def export_enemies(d, analysis, level, rnd, vram, cram, out_dir: Path, loaded=()):
    """Every regular enemy of the round (the per-round table $0589FC,
    sprites.round_enemies): each animation id the handler sets (static
    search, sprites.type_sprite_setup), every frame drawn with the round's
    VRAM and palette as sprites/TT_AA_FF.png (unset pixels black), and its
    mapping pieces and timing in the returned list. Also the round's start
    objects (bosses, set pieces), with the tile base their handler stores."""
    import sprites
    from montage import write_png
    out = []
    jobs = [(t, base, pts, "enemy_table") for t, (base, pts) in sorted(sprites.round_enemies(d, level, rnd).items())]
    # Start objects (bosses and fixed set pieces): tile base and table from
    # the handler's own immediate stores (first found), no points.
    _, starts = spawns.start_objects(d, level, rnd)
    for t in sorted({o["type"] for o in starts} - {j[0] for j in jobs}):
        tables, bases, _ = sprites.type_sprite_setup(analysis, t, limit=3000)
        if tables and bases:
            jobs.append((t, bases[0], None, "start_object"))
    for t, base, pts, source in jobs:
        tables, _, ids = sprites.type_sprite_setup(analysis, t, limit=3000 if source == "start_object" else 600)
        ent = dict(type=f"${t:02X}", source=source, tile_base=f"${base:04X}", points=pts, animations=[])
        for tb in tables[:1]:
            for aid in ids:
                try:
                    count, delay, words = sprites.animation(d, tb, aid)
                except IndexError:
                    continue
                if not 0 < count <= 64:
                    continue
                frames = []
                maps = [sprites.frame_mapping(d, tb, aid, f) for f in range(count)]
                if not all(frame_plausible(m[2], base, loaded) for m in maps):
                    ent.setdefault("rejected_animation_ids", []).append(aid)
                    continue
                for f in range(count):
                    mir, hdr, pcs = maps[f]
                    w, h, rows, origin = sprites.render_frame(pcs, mir, base, vram, cram)
                    name = f"{t:02X}_{aid:02X}_{f:02X}.png"
                    if w:
                        (out_dir / "sprites").mkdir(parents=True, exist_ok=True)
                        write_png(out_dir / "sprites" / name, w, h, rows)
                    frames.append(dict(png=name if w else None, mirrored=mir, origin=list(origin),
                                       pieces=[dict(dx=p.dx, dy=p.dy, width=p.width, height=p.height,
                                                    tile=f"${p.tile:04X}") for p in pcs]))
                ent["animations"].append(dict(table=f"${tb:06X}", id=aid, delay=delay, frames=frames))
        out.append(ent)
    return out


def export_round(d, analysis, level, rnd, out_dir: Path):
    from montage import write_png
    ram, vram, cram, calls = rr.build_state(d, analysis, level, rnd)
    hdr = rr.round_header(d, level, rnd)
    pa, pb = plane_header(d, hdr + 14), plane_header(d, hdr + 30)
    col_no = rr.u16(d, hdr + 4)
    col = collision_table(d, col_no)

    def grid(p):
        m = p["map_ram"] & 0xFFFF
        return [list(ram[m + r * p["width"]:m + (r + 1) * p["width"]]) for r in range(p["rows"])]

    def defs(base):
        return [[entry(rr.u16(ram, base + 8 * b + 2 * k)) for k in range(4)] for b in range(256)]

    map_a, map_b = grid(pa), grid(pb)
    static_setup = rr.round_setup_calls(analysis, rr.setup_routine(d, level, rnd))
    data = dict(
        level=level, round=rnd, stage=rr.stage_of(d, level, rnd),
        header=dict(rom=f"${hdr:06X}", scroll_routine=rr.u16(d, hdr), parallax_routine=rr.u16(d, hdr + 2),
                    collision_table=col_no,
                    camera_window=dict(x_high=rr.u16(d, hdr + 6), x_low=rr.u16(d, hdr + 8),
                                       y_high=rr.u16(d, hdr + 10), y_low=rr.u16(d, hdr + 12)),
                    plane_a=pa, plane_b=pb),
        plane_a=dict(map=map_a, blocks=defs(0x0000)),
        plane_b=dict(map=map_b, blocks=defs(0x0800)),
        collision=dict(types=col, grid=[[col[b] for b in row] for row in map_a]),
        objects=spawns.round_objects(d, level, rnd),
        palette=dict(md=[f"${c:03X}" for c in cram], rgb=[f"#{r:02X}{g:02X}{b:02X}" for r, g, b in map(md_to_rgb, cram)]),
        loads=dict(level_start=describe_loads(calls), setup_static=describe_loads(static_setup),
                   art=art_loads(d, level, rnd, [c for c in calls + static_setup])),
    )
    out_dir.mkdir(parents=True, exist_ok=True)
    loaded = [(a["first_tile"], a["first_tile"] + a["tiles"]) for a in data["loads"]["art"]]
    data["enemies"] = export_enemies(d, analysis, level, rnd, vram, cram, out_dir, loaded)
    (out_dir / "round.json").write_text(json.dumps(data, indent=1, default=_jsonable) + "\n")
    for pl in "ab":
        w, h, rows = rr.render_plane(d, ram, vram, cram, level, rnd, pl)
        write_png(out_dir / f"plane_{pl}.png", w, h, rows)
    return data


def _jsonable(o):
    if isinstance(o, (bytes, bytearray)):
        return list(o)
    if hasattr(o, "__dict__"):
        return o.__dict__
    raise TypeError(type(o))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "extracted" / "levels"))
    ap.add_argument("--rom")
    ap.add_argument("--only", nargs="*", default=[])
    args = ap.parse_args(argv)
    import analyse
    rom = load_rom(args.rom)
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    out = Path(args.out)
    manifest = []
    for lv, n in enumerate(rr.ROUNDS_PER_LEVEL):
        for r in range(n):
            if args.only and f"{lv}-{r}" not in args.only:
                continue
            data = export_round(rom.data, a, lv, r, out / f"{lv}-{r}")
            rd = out / f"{lv}-{r}"
            files = sorted(f for f in rd.rglob("*") if f.is_file())
            manifest.append(dict(round=f"{lv}-{r}", stage=data["stage"],
                                 files={str(f.relative_to(rd)): hashlib.sha256(f.read_bytes()).hexdigest() for f in files}))
            print(f"{lv}-{r}: stage {data['stage']}, A {len(data['plane_a']['map'][0])}x{len(data['plane_a']['map'])}, "
                  f"collision table {data['header']['collision_table']}, "
                  f"{sum(len(g['records']) for g in data['objects']['spawn_list']['groups'].values())} placed objects")
    (out / "manifest.json").write_text(json.dumps(dict(rom_sha256=rom.sha256, rounds=manifest), indent=1) + "\n")


if __name__ == "__main__":
    main()
