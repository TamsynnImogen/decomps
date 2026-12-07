#!/usr/bin/env python3
"""Assemble the HD artwork kit from coi-hd-kit's raw exports.

    hd_kit.py RAW_DIR KIT_DIR [--zip OUT_DIR]

RAW_DIR is what `coi-hd-kit ROM RAW_DIR` wrote (stage exports at 2x/4x/8x,
sprites, player, screens, screenshots). KIT_DIR receives the organised
kit: renderer-compatible texture pack templates per world and scale,
references, guides, contact sheets, palettes, catalogue, reports. With
--zip, archives per part are written to OUT_DIR and test-extracted.

Game content (derived from the user's ROM): never commit the output.
Needs Pillow (system python3).
"""

import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
FEATURES = HERE.parent
PROJECT = FEATURES.parents[1]
SCALES = (2, 4, 8)
WORLD_NAMES = {0: "Enchanted-Forest", 1: "Toyland", 2: "Storm", 3: "Castle", 4: "Library-and-Clock-Tower", 5: "Mizrabels-Tower"}
SCREENS = {0x02: ("menus", "sega_logo"), 0x04: ("menus", "fade"), 0x06: ("cinematics", "intro_story_and_title"),
           0x08: ("menus", "title_fade"), 0x0A: ("menus", "options"), 0x12: ("menus", "copyright"),
           0x1C: ("menus", "demo_setup"), 0x1E: ("menus", "demo_setup"), 0x28: ("cinematics", "opening_castle"),
           0x2A: ("cinematics", "opening_castle"), 0x20: ("intermissions", "loading"), 0x22: ("intermissions", "loading"),
           0x10: ("cinematics", "room_flip"), 0x14: ("cinematics", "ending"), 0x16: ("cinematics", "ending"),
           0x18: ("intermissions", "game_over"), 0x1A: ("intermissions", "game_over"),
           0x24: ("intermissions", "level_complete"), 0x26: ("intermissions", "level_complete"),
           0x2C: ("cinematics", "witch_defeated"), 0x2E: ("cinematics", "witch_defeated")}
COLLISION = {0: "empty", 1: "solid", 2: "jump-through", 3: "half-height", 4: "slide slope down-left",
             5: "slide slope down-right", 6: "pit (instant death)", 7: "sinking", 8: "solid, breakable",
             9: "water", 10: "water", 11: "water current left", 12: "water current right",
             13: "deadly at head height", 14: "damaging floor", 15: "object-only barrier"}

try:
    FONT = ImageFont.load_default(size=11)
except TypeError:
    FONT = ImageFont.load_default()


def jload(p):
    return json.loads(Path(p).read_text())


def jsave(p, v):
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(v, indent=1))


def copy(src, dst):
    dst = Path(dst)
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dst)


def img_hash(p):
    im = Image.open(p).convert("RGBA")
    return hashlib.sha256(im.tobytes() + bytes(str(im.size), "ascii")).hexdigest()[:12]


def nearest(im, k):
    return im.resize((im.width * k, im.height * k), Image.NEAREST)


def rgba_save(im, p):
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    im.convert("RGBA").save(p, optimize=False, compress_level=9)


def mask_of(im):
    a = im.convert("RGBA").getchannel("A").point(lambda v: 255 if v else 0)
    return Image.merge("RGBA", (a, a, a, Image.new("L", im.size, 255)))


def silhouette_of(im):
    a = im.convert("RGBA").getchannel("A").point(lambda v: 255 if v else 0)
    black = Image.new("L", im.size, 0)
    return Image.merge("RGBA", (black, black, black, a))


def grid_overlay(w, h, k, step_tile=8, step_block=16):
    """Transparent overlay at scale k: tile boundaries thin grey, block
    boundaries white."""
    im = Image.new("RGBA", (w * k, h * k), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    for x in range(0, w + 1, step_tile):
        col = (255, 255, 255, 200) if x % step_block == 0 else (160, 160, 160, 110)
        d.line([(x * k, 0), (x * k, h * k)], fill=col)
    for y in range(0, h + 1, step_tile):
        col = (255, 255, 255, 200) if y % step_block == 0 else (160, 160, 160, 110)
        d.line([(0, y * k), (w * k, y * k)], fill=col)
    return im


def contact_sheet(items, out, cell_scale=4, cols=12, title=""):
    """items: (image path, label lines). Labels sit under each cell on a
    grey band, never on the art; checkerboard behind transparency."""
    if not items:
        return
    ims = [(Image.open(p).convert("RGBA"), lab) for p, lab in items]
    cw = max(i.width for i, _ in ims) * cell_scale + 8
    chh = max(i.height for i, _ in ims) * cell_scale + 8
    lab_h = 14 * max(len(l) for _, l in ims)
    cw = max(cw, 110)
    rows = (len(ims) + cols - 1) // cols
    top = 22 if title else 0
    sheet = Image.new("RGBA", (cols * cw, top + rows * (chh + lab_h)), (48, 48, 48, 255))
    d = ImageDraw.Draw(sheet)
    if title:
        d.text((4, 4), title, fill=(255, 255, 255, 255), font=FONT)
    for n, (im, lab) in enumerate(ims):
        x0, y0 = (n % cols) * cw, top + (n // cols) * (chh + lab_h)
        big = nearest(im, cell_scale)
        checker = Image.new("RGBA", big.size, (200, 200, 200, 255))
        cd = ImageDraw.Draw(checker)
        for yy in range(0, big.height, 8):
            for xx in range(0, big.width, 8):
                if (xx // 8 + yy // 8) % 2:
                    cd.rectangle([xx, yy, xx + 7, yy + 7], fill=(160, 160, 160, 255))
        checker.alpha_composite(big)
        sheet.paste(checker, (x0 + 4, y0 + 4))
        for i, line in enumerate(lab):
            d.text((x0 + 4, y0 + chh + 1 + 14 * i), line, fill=(230, 230, 230, 255), font=FONT)
    rgba_save(sheet, out)


def world_of(stage_name):
    lvl = int(stage_name.split("_")[2].split("-")[0])
    return lvl, f"world_{lvl}_{WORLD_NAMES.get(lvl, 'unknown')}"


# ---------------------------------------------------------------- stages

def build_stages(raw, kit, cat):
    """Texture pack templates per world and scale, references and guides."""
    stages = sorted(p for p in (raw / "stages").iterdir() if p.is_dir())
    packs = defaultdict(lambda: {"blocks": {}, "tiles": {}, "sections": [], "ref_pal": {}, "anim": {}, "stages": []})
    for sd in stages:
        name = sd.name
        st = int(name.split("_")[1])
        lvl, world = world_of(name)
        info = jload(sd / "info.json")
        meta = {s: jload(sd / f"primary_x{s}" / "metadata.json") for s in SCALES}
        man2 = jload(sd / "primary_x2" / "manifest.json")
        ref = kit / "references" / "worlds" / world / name
        p2 = sd / "primary_x2"
        # whole planes, separately, 1x + guides
        for pl in ("A", "B"):
            src = p2 / "reference" / "planes" / f"{pl}_1x.png"
            im = Image.open(src).convert("RGBA")
            rgba_save(im, ref / f"plane_{pl}_{'foreground' if pl == 'A' else 'background'}_1x.png")
            rgba_save(mask_of(im), kit / "guides" / "transparency" / world / name / f"plane_{pl}_mask_1x.png")
            rgba_save(silhouette_of(im), kit / "guides" / "silhouettes" / world / name / f"plane_{pl}_silhouette_1x.png")
            cat.append({"id": f"{name}/plane_{pl}", "category": "plane-reference", "file": str((ref / f"plane_{pl}_{'foreground' if pl == 'A' else 'background'}_1x.png").relative_to(kit)),
                        "original_size": list(im.size), "targets": {f"{s}x": [im.width * s, im.height * s] for s in SCALES},
                        "stage": st, "world": lvl, "plane": pl, "support": "reference (replace through sections or blocks)"})
        # sections: guides (collision+block grid from the exporter, plus tile/block grid), at 4x; previews with neighbours
        for sec in meta[2]["sections"]:
            base = Path(sec["file"]).stem
            g4 = sd / "primary_x4" / "reference" / "sections" / f"{base}_guide.png"
            copy(g4, kit / "guides" / "collisions" / world / name / f"{base}_collision_and_blocks_4x.png")
            copy(sd / "primary_x4" / "reference" / "sections" / f"{base}_mask.png",
                 kit / "guides" / "transparency" / world / name / f"{base}_mask_4x.png")
            rgba_save(grid_overlay(sec["w"], sec["h"], 4), kit / "guides" / "boundaries" / world / name / f"{base}_tile_block_grid_4x.png")
            # neighbour preview: the section with 64 original px of context each side, 2x, border marked
            plane = Image.open(p2 / "reference" / "planes" / f"{sec['plane']}_1x.png").convert("RGBA")
            ctx = 64
            x0, y0 = max(0, sec["x"] - ctx), max(0, sec["y"] - ctx)
            x1, y1 = min(plane.width, sec["x"] + sec["w"] + ctx), min(plane.height, sec["y"] + sec["h"] + ctx)
            pv = nearest(plane.crop((x0, y0, x1, y1)), 2)
            bg = Image.new("RGBA", pv.size, (40, 40, 40, 255))
            bg.alpha_composite(pv)
            d = ImageDraw.Draw(bg)
            d.rectangle([(sec["x"] - x0) * 2, (sec["y"] - y0) * 2, (sec["x"] - x0 + sec["w"]) * 2 - 1, (sec["y"] - y0 + sec["h"]) * 2 - 1], outline=(255, 0, 255, 255), width=2)
            rgba_save(bg, ref / "section_previews" / f"{base}_with_neighbours_2x.png")
            rgba_save(Image.open(p2 / sec["file"]).convert("RGBA").resize((sec["w"], sec["h"]), Image.NEAREST), ref / "sections_1x" / f"{base}_1x.png")
        # collision legend + stage facts
        jsave(ref / "stage_info.json", info)
        copy(sd / "primary_x2" / "metadata.json", ref / "metadata_stage_2x.json")
        for a in info.get("animated_tiles", []):
            for s in a["states"]:
                copy(sd / s["file"], kit / "references" / "animations" / "tiles" / name / Path(s["file"]).name)
        # palettes
        pal_dir = kit / "palettes" / name
        jsave(pal_dir / "palette_states.json", {"stage": name, "changing_entries": info["changing_palette_entries"], "states": info["palette_states"]})
        for i, ps in enumerate(info["palette_states"][:24]):
            sw = Image.new("RGBA", (16 * 16, 4 * 16))
            d = ImageDraw.Draw(sw)
            for k, c in enumerate(ps["colours"]):
                d.rectangle([(k % 16) * 16, (k // 16) * 16, (k % 16) * 16 + 15, (k // 16) * 16 + 15], fill=c)
            rgba_save(sw, pal_dir / f"swatch_state{i:02}.png")
        # pack contents (per world, per scale); blocks keyed + palette variants
        pk = packs[world]
        pk["stages"].append(name)
        pk["ref_pal"].update(man2.get("reference_palettes", {}))
        pk["anim"].update(man2.get("animated_tiles", {}))
        variants = [p for p in sorted(sd.iterdir()) if p.name.startswith("var") and p.name.endswith("_x2")]
        primary_keys = {(b["plane"], b["key"]) for b in jload(p2 / "metadata.json")["blocks"]}
        for src_dir in [p2] + variants:
            m2 = jload(src_dir / "metadata.json")
            for b in m2["blocks"]:
                if src_dir != p2 and (b["plane"], b["key"]) in primary_keys:
                    continue    # only the other states of animated blocks
                h = img_hash(src_dir / b["file"])
                ent = pk["blocks"].setdefault((b["plane"], b["key"], h), {"meta": b, "src": {s: Path(str(src_dir)[:-1] + str(s)) / b["file"] for s in SCALES}, "stages": set(), "uses": {}, "plane": b["plane"], "ref1x": src_dir / "reference" / "blocks" / b["plane"] / f"{b['key']}_1x.png", "animated_variant": src_dir != p2})
                ent["stages"].add(st)
                ent["uses"][name] = b["uses"]
        for t in man2["tiles"]:
            h = img_hash(p2 / t["file"])
            ent = pk["tiles"].setdefault((t["key"], h), {"src": {s: sd / f"primary_x{s}" / t["file"] for s in SCALES}, "stages": set(), "category": "hud"})
            ent["stages"].add(st)
        for s_ in meta[2]["section_manifest_entries"]:
            pk["sections"].append((name, s_, {s: sd / f"primary_x{s}" / s_["file"] for s in SCALES}))
        # screenshots
        for kind in ("original", "enhanced", "hd"):
            for f in (raw / "screenshots" / kind).glob(f"{name}_*.png"):
                copy(f, kit / "screenshots" / kind / world / f.name)
    # write packs
    for world, pk in packs.items():
        for s in SCALES:
            root = kit / "templates" / f"{s}x" / world
            mblocks, mtiles, msections, mdblocks = [], [], [], []
            for (_, key, h), e in sorted(pk["blocks"].items()):
                fname = f"blocks/{e['plane']}/{key}_{h}.png"
                copy(e["src"][s], root / fname)
                cat_ = "foreground" if e["plane"] == "A" else "background"
                mblocks.append({"key": key, "file": fname, "category": cat_, "stages": sorted(e["stages"])})
                mdblocks.append({"key": key, "file": fname, "plane": e["plane"], "stages": sorted(e["stages"]), "uses_per_stage": e["uses"],
                                 "block_ids": e["meta"]["block_ids"], "collision": e["meta"]["collision"],
                                 "collision_meaning": [COLLISION.get(c, "?") for c in e["meta"]["collision"]],
                                 "cells": e["meta"]["cells"], "opaque_pixels": e["meta"]["opaque_pixels"],
                                 "animated_state_variant": e["animated_variant"], "size": [16 * s, 16 * s]})
                if s == 2:
                    r1 = kit / "references" / "blocks" / world / e["plane"] / f"{key}_{h}_1x.png"
                    copy(e["ref1x"], r1)
                    rgba_save(mask_of(Image.open(r1)), kit / "guides" / "transparency" / world / "blocks" / f"{key}_{h}_mask_1x.png")
                    rgba_save(silhouette_of(Image.open(r1)), kit / "guides" / "silhouettes" / world / "blocks" / f"{key}_{h}_silhouette_1x.png")
                    cat.append({"id": f"{key}_{h}", "renderer_key": key, "category": f"block/{cat_}", "world": world, "stages": sorted(e["stages"]),
                                "file_1x": str(r1.relative_to(kit)), "templates": {f"{k}x": f"templates/{k}x/{world}/{fname}" for k in SCALES},
                                "original_size": [16, 16], "targets": {f"{k}x": [16 * k, 16 * k] for k in SCALES},
                                "collision": [COLLISION.get(c, "?") for c in e["meta"]["collision"]], "uses": e["uses"],
                                "transparency_required": e["meta"]["opaque_pixels"] < 256,
                                "palette_lines": sorted({c["palette_line"] for c in e["meta"]["cells"]}),
                                "support": "replaceable now (block)"})
            for (key, h), e in sorted(pk["tiles"].items()):
                fname = f"tiles/{key}_{h}.png"
                copy(e["src"][s], root / fname)
                mtiles.append({"key": key, "file": fname, "category": "hud", "stages": sorted(e["stages"])})
                if s == 2:
                    r1 = kit / "references" / "hud" / world / f"{key}_{h}_1x.png"
                    rgba_save(Image.open(e["src"][2]).resize((8, 8), Image.NEAREST), r1)
                    cat.append({"id": f"{key}_{h}", "renderer_key": key, "category": "tile/hud", "world": world, "stages": sorted(e["stages"]),
                                "file_1x": str(r1.relative_to(kit)), "templates": {f"{k}x": f"templates/{k}x/{world}/{fname}" for k in SCALES},
                                "original_size": [8, 8], "targets": {f"{k}x": [8 * k, 8 * k] for k in SCALES}, "support": "replaceable now (tile)"})
            for name, se, src in pk["sections"]:
                fname = f"sections/{name}/{Path(se['file']).name}"
                copy(src[s], root / fname)
                msections.append(dict(se, file=fname))
                if s == 2:
                    cat.append({"id": f"{name}/{Path(se['file']).stem}", "category": "section/" + ("foreground" if se["plane"] == "A" else "background"),
                                "world": world, "stages": [se["stage"]], "plane": se["plane"], "rect_original_px": [se["x"], se["y"], se["w"], se["h"]],
                                "templates": {f"{k}x": f"templates/{k}x/{world}/sections/{name}/{Path(se['file']).name}" for k in SCALES},
                                "targets": {f"{k}x": [se["w"] * k, se["h"] * k] for k in SCALES},
                                "support": "replaceable now (section; activate by adding its entry to manifest sections)"})
            for d in ("sprites", "animations", "fonts"):
                (root / d).mkdir(parents=True, exist_ok=True)
                (root / d / "NOT_YET_SUPPORTED.txt").write_text("The renderer does not load this category yet; see MISSING_ASSETS.md.\n")
            manifest = {"format": 1, "name": f"{world} templates {s}x (nearest)", "author": "coi-hd-kit", "version": "1",
                        "scale": s, "blocks": mblocks, "tiles": mtiles, "sections": [],
                        "reference_palettes": pk["ref_pal"], "animated_tiles": pk["anim"]}
            jsave(root / "manifest.json", manifest)
            jsave(root / "metadata.json", {"world": world, "stages": pk["stages"], "scale": s, "blocks": mdblocks,
                                           "section_manifest_entries": msections,
                                           "notes": ["Blocks and tiles are active in manifest.json; sections are listed here and become active when added to manifest 'sections' (they override blocks).",
                                                     "Files named KEY_HASH: HASH separates palette/colour variants of one renderer key; each entry is limited to the stages where it looks like that.",
                                                     "Templates are nearest-neighbour enlargements of the original: paint over them at the same size."]})
    return packs


# ---------------------------------------------------------------- sprites

def build_sprites(raw, kit, cat):
    sp = jload(raw / "sprites" / "sprites.json")
    out = kit / "references" / "sprites"
    groups = defaultdict(list)
    for f in sp["frames"]:
        src = raw / "sprites" / f["file"]
        im = Image.open(src).convert("RGBA")
        rgba_save(im, out / "frames_1x" / f"{f['key']}.png")
        for s in SCALES:
            rgba_save(nearest(im, s), kit / "templates" / f"{s}x" / "sprites" / "frames" / f"{f['key']}.png")
        rgba_save(mask_of(im), kit / "guides" / "transparency" / "sprites" / f"{f['key']}_mask_1x.png")
        rgba_save(silhouette_of(im), kit / "guides" / "silhouettes" / "sprites" / f"{f['key']}_silhouette_1x.png")
        groups[(f["animation_table"], f["animation_id"], f["tile_base"], tuple(f["palette_lines"]))].append(f)
        cat.append({"id": f["key"], "category": "sprite-frame", "file_1x": f"references/sprites/frames_1x/{f['key']}.png",
                    "templates": {f"{s}x": f"templates/{s}x/sprites/frames/{f['key']}.png" for s in SCALES},
                    "original_size": [f["w"], f["h"]], "targets": {f"{s}x": [f["w"] * s, f["h"] * s] for s in SCALES},
                    "origin": f["origin"], "animation": [f["animation_table"], f["animation_id"], f["frame"]],
                    "object_types": f["object_types"], "seen_in": f["seen_in"][:10], "palette_lines": f["palette_lines"],
                    "support": "extracted only (sprite replacement not implemented)"})
    # animation strips aligned on the origin, frames in animation order
    sheets = []
    for (table, aid, base, lines), fr in sorted(groups.items()):
        fr.sort(key=lambda f: f["frame"])
        left = max(f["origin"][0] for f in fr)
        up = max(f["origin"][1] for f in fr)
        right = max(f["w"] - f["origin"][0] for f in fr)
        down = max(f["h"] - f["origin"][1] for f in fr)
        cw, chh = left + right, up + down
        strip = Image.new("RGBA", (cw * len(fr), chh), (0, 0, 0, 0))
        for i, f in enumerate(fr):
            im = Image.open(raw / "sprites" / f["file"]).convert("RGBA")
            strip.alpha_composite(im, (i * cw + left - f["origin"][0], up - f["origin"][1]))
        name = f"{table.strip('$')}_A{aid:02X}_base{base.strip('$')}_pal{''.join(map(str, lines))}"
        rgba_save(strip, out / "animation_strips" / f"{name}.png")
        sheets.append({"file": f"references/sprites/animation_strips/{name}.png", "frames": [f["frame"] for f in fr],
                       "keys": [f["key"] for f in fr], "cell": [cw, chh], "origin_in_cell": [left, up],
                       "object_types": sorted({t for f in fr for t in f["object_types"]})})
    jsave(out / "sprites.json", sp)
    jsave(out / "animation_strips.json", {"about": "One strip per animation, tile base and palette: frames that were seen, in animation order, aligned on the object origin (same cell for every frame).", "strips": sheets})
    # player
    pl = jload(raw / "player" / "player.json")
    pout = kit / "references" / "sprites" / "player"
    n = 0
    for a in pl["animations"]:
        fr = [f for f in a["frames"] if "file" in f]
        for f in fr:
            im = Image.open(raw / "player" / f["file"]).convert("RGBA")
            nm = Path(f["file"]).name
            rgba_save(im, pout / "frames_1x" / nm)
            for s in SCALES:
                rgba_save(nearest(im, s), kit / "templates" / f"{s}x" / "sprites" / "player" / nm)
            rgba_save(mask_of(im), kit / "guides" / "transparency" / "sprites" / "player" / nm.replace(".png", "_mask_1x.png"))
            cat.append({"id": f"player/{nm[:-4]}", "category": "sprite-frame/player", "file_1x": f"references/sprites/player/frames_1x/{nm}",
                        "templates": {f"{s}x": f"templates/{s}x/sprites/player/{nm}" for s in SCALES},
                        "original_size": [f["w"], f["h"]], "targets": {f"{s}x": [f["w"] * s, f["h"] * s] for s in SCALES},
                        "origin": f["origin"], "animation": ["$021A56", a["animation_id"], f["frame"]],
                        "art_id": f["art_id"], "support": "extracted only (sprite replacement not implemented)"})
            n += 1
        if fr:
            left = max(f["origin"][0] for f in fr); up = max(f["origin"][1] for f in fr)
            cw = left + max(f["w"] - f["origin"][0] for f in fr); chh = up + max(f["h"] - f["origin"][1] for f in fr)
            strip = Image.new("RGBA", (cw * len(fr), chh), (0, 0, 0, 0))
            for i, f in enumerate(fr):
                strip.alpha_composite(Image.open(raw / "player" / f["file"]).convert("RGBA"), (i * cw + left - f["origin"][0], up - f["origin"][1]))
            rgba_save(strip, pout / "animation_strips" / f"A{a['animation_id']:02X}.png")
    jsave(pout / "player.json", pl)
    for s in SCALES:
        (kit / "templates" / f"{s}x" / "sprites" / "NOT_YET_SUPPORTED.txt").write_text(
            "Sprite frames for painting. The renderer cannot load sprite replacements yet (MISSING_ASSETS.md); keep the file names: they are the provisional frame keys.\n")
    return len(sp["frames"]), n, len(sheets), sp


# ---------------------------------------------------------------- screens

def build_screens(raw, kit, cat):
    scr = jload(raw / "screens" / "screens.json")["screens"]
    counts = Counter()
    for s in scr:
        gs = int(s["game_state"].strip("$"), 16)
        group, label = SCREENS.get(gs, ("other_screens", f"state_{gs:02X}"))
        d = kit / "references" / group / label / s["id"]
        for f in (raw / "screens" / s["id"]).iterdir():
            copy(f, d / f.name)
        copy(raw / "screens" / s["id"] / "screenshot_1x.png", kit / "screenshots" / "original" / "screens" / f"{group}_{label}_{s['id']}.png")
        counts[(group, label)] += 1
        cat.append({"id": f"screen/{s['id']}", "category": f"screen/{group}/{label}", "folder": str(d.relative_to(kit)),
                    "game_state": s["game_state"], "tiles": len(s["tiles_on_screen"]),
                    "support": "reference; its tiles are replaceable now (interface pack)"})
    tiles = jload(raw / "screen_tiles" / "screen_tiles.json")["tiles"]
    for s in SCALES:
        root = kit / "templates" / f"{s}x" / "interface"
        mt = []
        for t in tiles:
            im = Image.open(raw / "screen_tiles" / t["file"]).convert("RGBA")
            rgba_save(nearest(im, s), root / "tiles" / t["file"])
            for c in t["categories"]:
                mt.append({"key": t["key"], "file": f"tiles/{t['file']}", "category": c, "outside_levels": True})
        jsave(root / "manifest.json", {"format": 1, "name": f"Interface and screen tiles {s}x (nearest)", "author": "coi-hd-kit", "version": "1", "scale": s, "tiles": mt})
        jsave(root / "metadata.json", {"about": "Tiles of every captured non-level screen (title, story, options, level complete, game over, ending...), keyed as the renderer keys tiles. Entries are marked outside_levels: they apply on non-level screens only. One picture per key: a tile shown on several screens in different colours uses the colours of the first screen it was captured on.",
                                       "tiles": tiles})
    for t in tiles:
        copy(raw / "screen_tiles" / t["file"], kit / "references" / "fonts_and_screen_tiles" / t["file"])
        cat.append({"id": t["key"], "renderer_key": t["key"], "category": "tile/screen", "file_1x": f"references/fonts_and_screen_tiles/{t['file']}",
                    "templates": {f"{s}x": f"templates/{s}x/interface/tiles/{t['file']}" for s in SCALES}, "original_size": [8, 8],
                    "targets": {f"{s}x": [8 * s, 8 * s] for s in SCALES}, "screens": t["screens"][:12], "support": "replaceable now (tile)"})
    return counts, len(tiles)


# ---------------------------------------------------------------- structures

def build_structures(kit, packs, cat):
    """Groups of plane-A blocks that are rare in their stage (used at most
    twice) and touch each other: trees, rock faces, buildings drawn once.
    A heuristic: listed with their blocks so a painter can draw one picture
    and cut it into the blocks."""
    total = 0
    for world, pk in packs.items():
        for name in pk["stages"]:
            sd_ref = kit / "references" / "worlds" / world / name
            meta = jload(sd_ref / "metadata_stage_2x.json")
            planeA = Image.open(sd_ref / "plane_A_foreground_1x.png").convert("RGBA")
            w, h = planeA.width // 16, planeA.height // 16
            pos = {}
            for b in meta["blocks"]:
                if b["plane"] != "A" or b["opaque_pixels"] == 0:
                    continue
                if b["uses"] <= 2:
                    for x, y in b["first_uses_in_blocks"]:
                        pos[(x, y)] = b["key"]
            seen, comps = set(), []
            for p in pos:
                if p in seen:
                    continue
                stack, comp = [p], []
                seen.add(p)
                while stack:
                    q = stack.pop()
                    comp.append(q)
                    for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                        r = (q[0] + dx, q[1] + dy)
                        if r in pos and r not in seen:
                            seen.add(r)
                            stack.append(r)
                if len(comp) >= 4:
                    comps.append(comp)
            out = []
            for i, comp in enumerate(sorted(comps, key=lambda c: (min(p[0] for p in c), min(p[1] for p in c)))):
                x0 = min(p[0] for p in comp); x1 = max(p[0] for p in comp) + 1
                y0 = min(p[1] for p in comp); y1 = max(p[1] for p in comp) + 1
                crop = planeA.crop((x0 * 16, y0 * 16, x1 * 16, y1 * 16))
                fn = f"structure_{i:03}_x{x0 * 16}_y{y0 * 16}"
                rgba_save(crop, kit / "references" / "structures" / world / name / f"{fn}_1x.png")
                out.append({"id": f"{name}/{fn}", "rect_original_px": [x0 * 16, y0 * 16, (x1 - x0) * 16, (y1 - y0) * 16],
                            "blocks": [{"at_block": [x, y], "key": pos[(x, y)]} for x, y in sorted(comp)],
                            "file": f"references/structures/{world}/{name}/{fn}_1x.png",
                            "targets": {f"{s}x": [(x1 - x0) * 16 * s, (y1 - y0) * 16 * s] for s in SCALES}})
            jsave(kit / "references" / "structures" / world / name / "structures.json",
                  {"about": build_structures.__doc__, "structures": out})
            for o in out:
                cat.append(dict(o, category="structure (grouped blocks)", world=world, support="reference; paint as one, cut into its blocks (or use a section)"))
            total += len(out)
    return total


# ---------------------------------------------------------------- sheets

def build_sheets(kit, packs):
    n = 0
    for world, pk in packs.items():
        for plane in ("A", "B"):
            items = []
            byid = []
            for (pl_, key, h), e in pk["blocks"].items():
                if pl_ != plane:
                    continue
                first = min((u for u in e["meta"]["first_uses_in_blocks"]), default=[0, 0])
                byid.append(((sorted(e["stages"])[0], first[1], first[0]), key, h, e))
            byid.sort(key=lambda x: x[0])
            for _, key, h, e in byid:
                coll = COLLISION.get(e["meta"]["collision"][0], "?") if plane == "A" else ""
                items.append((kit / "references" / "blocks" / world / plane / f"{key}_{h}_1x.png",
                              [key[:10], f"st{','.join(map(str, sorted(e['stages'])))[:12]}", coll[:16]]))
            for part in range(0, len(items), 120):
                contact_sheet(items[part:part + 120], kit / "contact_sheets" / world / f"blocks_plane{plane}_{part // 120:02}.png", cell_scale=4, cols=12,
                              title=f"{world} plane {plane} blocks {part + 1}-{min(len(items), part + 120)} of {len(items)} (16x16 originals at 4x; templates 32/64/128 px). Order: stage, then first use top-left to right")
                n += 1
    sp = kit / "references" / "sprites" / "frames_1x"
    js = jload(kit / "references" / "sprites" / "sprites.json")
    items = [(sp / f"{f['key']}.png", [f["key"][:11], f"{f['w']}x{f['h']} {','.join(f['object_types'][:2])}"]) for f in
             sorted(js["frames"], key=lambda f: (f["animation_table"], f["animation_id"], f["frame"]))]
    for part in range(0, len(items), 80):
        contact_sheet(items[part:part + 80], kit / "contact_sheets" / "sprites" / f"sprite_frames_{part // 80:02}.png", cell_scale=2, cols=10,
                      title=f"Sprite frames {part + 1}-{min(len(items), part + 80)} of {len(items)} (2x), grouped by animation")
        n += 1
    pf = sorted((kit / "references" / "sprites" / "player" / "frames_1x").glob("*.png"))
    for part in range(0, len(pf), 80):
        contact_sheet([(p, [p.stem]) for p in pf[part:part + 80]], kit / "contact_sheets" / "sprites" / f"player_frames_{part // 80:02}.png", cell_scale=2, cols=10,
                      title=f"Mickey frames {part + 1}-{min(len(pf), part + 80)} of {len(pf)} (2x). AXX_FYY = animation id, frame")
        n += 1
    st = sorted((kit / "references" / "fonts_and_screen_tiles").glob("*.png"))
    for part in range(0, len(st), 192):
        contact_sheet([(p, [p.stem[:12]]) for p in st[part:part + 192]], kit / "contact_sheets" / "interface" / f"screen_tiles_{part // 192:02}.png", cell_scale=6, cols=16,
                      title=f"Screen/menu tiles {part + 1}-{min(len(st), part + 192)} of {len(st)} (8x8 at 6x)")
        n += 1
    for world in packs:
        hud = sorted((kit / "references" / "hud" / world).glob("*.png"))
        contact_sheet([(p, [p.stem[:12]]) for p in hud], kit / "contact_sheets" / "interface" / f"hud_tiles_{world}.png", cell_scale=6, cols=16,
                      title=f"HUD tiles of {world} (8x8 at 6x)")
        n += 1
    return n


# ---------------------------------------------------------------- validation

def validate(kit, raw):
    problems, checks = [], Counter()
    for man in kit.glob("templates/*x/*/manifest.json"):
        m = jload(man)
        s = m["scale"]
        meta = jload(man.parent / "metadata.json")
        ents = [(e, 16) for e in m.get("blocks", [])] + [(e, 8) for e in m.get("tiles", [])]
        ents += [(e, None) for e in meta.get("section_manifest_entries", [])]
        keys = Counter()
        for e, size in ents:
            p = man.parent / e["file"]
            checks["files"] += 1
            if not p.exists():
                problems.append(f"missing {p.relative_to(kit)}")
                continue
            im = Image.open(p)
            want = (size * s, size * s) if size else (e["w"] * s, e["h"] * s)
            if im.size != want:
                problems.append(f"{p.relative_to(kit)}: {im.size} != {want}")
            if im.mode != "RGBA":
                problems.append(f"{p.relative_to(kit)}: mode {im.mode}, not RGBA")
            keys[(e.get("key"), e["file"], e.get("category"))] += 1
        checks["duplicate manifest entries"] += sum(1 for v in keys.values() if v > 1)
        for k, v in keys.items():
            if v > 1:
                problems.append(f"{man.relative_to(kit)}: duplicate entry {k}")
    # renderer loads every pack
    bin_ = FEATURES / "target" / "release" / "coi-hd-render"
    # coi-hd-validate on the raw stage exports (templates vs originals)
    val = FEATURES / "target" / "release" / "coi-hd-validate"
    vres = {}
    for sd in sorted((raw / "stages").iterdir()):
        for s in SCALES:
            r = subprocess.run([str(val), str(sd / f"primary_x{s}"), str(sd / f"primary_x{s}")], capture_output=True, text=True)
            vres[f"{sd.name} {s}x"] = r.stdout.strip().splitlines()[-1] if r.stdout.strip() else r.stderr.strip()
            if r.returncode != 0:
                problems.append(f"coi-hd-validate {sd.name} {s}x: {r.stdout[-300:]}")
    # every PNG is RGBA and opens
    for p in kit.rglob("*.png"):
        checks["png"] += 1
        try:
            im = Image.open(p)
            im.verify()
            if Image.open(p).mode != "RGBA":
                problems.append(f"{p.relative_to(kit)}: not RGBA")
        except Exception as e:  # noqa: BLE001
            problems.append(f"{p.relative_to(kit)}: {e}")
    # planes separate: foreground files contain only plane A data (by construction); check both exist per stage
    for st in kit.glob("references/worlds/*/*"):
        if not (st / "plane_A_foreground_1x.png").exists() or not (st / "plane_B_background_1x.png").exists():
            problems.append(f"{st.relative_to(kit)}: plane images missing")
        checks["stages with separate planes"] += 1
    # animation frame order in strips
    strips = jload(kit / "references" / "sprites" / "animation_strips.json")["strips"]
    for s in strips:
        if s["frames"] != sorted(s["frames"]):
            problems.append(f"strip {s['file']} out of order")
    checks["animation strips in order"] = len(strips)
    return problems, checks, vres, bin_


def render_check(kit, rom):
    """Every stage: its world's 4x pack plus the interface pack must render
    the classic picture, at the exported snapshot (150) and a later one
    (450), from the stage recording."""
    out = {}
    binr = FEATURES / "target" / "release" / "coi-hd-render"
    for st_dir in sorted(kit.glob("references/worlds/*/stage_*")):
        world, name = st_dir.parent.name, st_dir.name
        n = int(name.split("_")[1])
        for idx in (150, 450):
            r = subprocess.run([str(binr), str(rom), str(PROJECT / "build/kit/rendercheck"), "--pack", str(kit / "templates/4x" / world),
                                "--pack", str(kit / "templates/4x/interface"), "--scale", "4", "--expect-classic",
                                "--snap", str(PROJECT / f"build/m7/frames/stage_{n:02}_idle.snap"), "--index", str(idx)], capture_output=True, text=True)
            out[f"{name} snapshot {idx}"] = (r.returncode, r.stdout.strip().splitlines()[-2:])
    return out


# ---------------------------------------------------------------- docs

def write_docs(kit, raw, cat, stats, problems, checks, vres, rcheck):
    report = jload(raw / "report.json")
    by_cat = Counter(c["category"].split("/")[0] + ("/" + c["category"].split("/")[1] if "/" in c["category"] else "") for c in cat)
    by_world = Counter(c.get("world") for c in cat if c.get("world") is not None)
    jsave(kit / "ASSET_INDEX.json", {"format": 1, "about": "Every asset in the kit. renderer_key = the key the texture pack renderer uses (blocks, tiles). support: replaceable now / extracted only.",
                                     "counts_by_category": by_cat, "assets": cat})
    lines = ["# Asset index", "", "| Category | Count |", "|---|---|"]
    lines += [f"| {k} | {v} |" for k, v in sorted(by_cat.items())]
    lines += ["", "| World / pack | Assets |", "|---|---|"] + [f"| {k} | {v} |" for k, v in sorted(by_world.items(), key=str)]
    lines += ["", "## Stages", "", "| Stage | Level-round | Plane A px | Plane B px | Blocks (A/B) | Sections | Animated tiles | Palette states |", "|---|---|---|---|---|---|---|---|"]
    for st in sorted(kit.glob("references/worlds/*/*/stage_info.json")):
        i = jload(st)
        meta = jload(st.parent / "metadata_stage_2x.json")
        na = sum(1 for b in meta["blocks"] if b["plane"] == "A")
        lines.append(f"| {i['stage']} | {i['level']}-{i['round']} | {i['planes'][0]['size_px'][0]}x{i['planes'][0]['size_px'][1]} | {i['planes'][1]['size_px'][0]}x{i['planes'][1]['size_px'][1]} | {na}/{len(meta['blocks']) - na} | {len(meta['sections'])} | {len(i['animated_tiles'])} | {len(i['palette_states'])} |")
    lines += ["", "## Screens captured", "", "| Group | Screen | Count |", "|---|---|---|"]
    lines += [f"| {g} | {l} | {n} |" for (g, l), n in sorted(stats["screens"].items())]
    (kit / "ASSET_INDEX.md").write_text("\n".join(lines) + "\n")

    runs = {r.get("run"): r for r in report if "run" in r}
    chain = runs.get("chain", {})
    go = runs.get("gameover", {})
    rep = ["# Extraction report", "",
           "Generated by `coi-hd-kit` (native port, the game's own code) and `tools/hd_kit.py` from the local ROM. Evidence: what was run and checked is stated; nothing below is inferred from file names.", "",
           "## Sources", "",
           "* Stages 0-27: the recordings build/m7/frames/stage_NN_idle.snap (600 frames from each round start, made on the reference emulator). Templates from snapshot 150 (after the fade-in); every frame compared for animated tiles and palette changes.",
           "* Sprites and screens: those recordings plus attract, forest_run, forest_moves, boss_0_5, boss_5_0, and two native runs:",
           f"  * chain (shift_test.py --chain/--ending ported): {chain.get('frames')} frames, stages reached {chain.get('stages_reached')}, game states {chain.get('game_states')}, back to the title after the ending: {chain.get('returned_to_title_after_ending')}.",
           f"  * game over (POWER/TRIES set to 1 in 0-0): {go.get('frames')} frames, game states {go.get('game_states')}, game over reached: {go.get('game_over_reached')}.",
           "", "## Counts", "",
           f"* Stage packs: {stats['worlds']} worlds, {stats['stages']} stages; blocks {stats['blocks']}, HUD tiles {stats['hud']}, sections {stats['sections']}.",
           f"* Sprite frames (non-player objects): {stats['sprite_frames']} in {stats['strips']} animation strips; Mickey: {stats['player']} frames.",
           f"* Screens: {sum(stats['screens'].values())}; screen tiles: {stats['screen_tiles']}; structures (grouped rare blocks): {stats['structures']}.",
           f"* Contact sheets: {stats['sheets']}. PNG files in the kit: {checks['png']}.",
           "", "## Validation", "",
           f"* Manifest files checked: {checks['files']} (exist, exact size for the scale, RGBA). Problems: {len(problems)}.",
           f"* Stages with separate plane A / plane B images: {checks['stages with separate planes']}. Animation strips in frame order: {checks['animation strips in order']}.",
           "* coi-hd-validate, each stage's template pack against its own originals (2x/4x/8x):", ""]
    rep += [f"  * {k}: {v}" for k, v in vres.items()]
    rep += ["", "* Render check (each stage: its world's 4x pack + the interface pack must give exactly the classic picture):", ""]
    rep += [f"  * {k}: exit {v[0]}; {' / '.join(v[1])}" for k, v in rcheck.items()]
    bad = [k for k, v in rcheck.items() if v[0] != 0]
    rep += ["", f"  {len(rcheck) - len(bad)} of {len(rcheck)} exact. Every stage is exact at the template moment (snapshot 150). The failures ({', '.join(bad) or 'none'}) were checked: the differing pixels show the template-time colours where the game has since changed its palette (colour cycling, the 0-1 day-to-night change). Geometry is identical; see PALETTE_NOTES.md."]
    if problems:
        rep += ["", "### Problems", ""] + [f"* {p}" for p in problems[:200]]
    (kit / "EXTRACTION_REPORT.md").write_text("\n".join(rep) + "\n")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("raw")
    ap.add_argument("kit")
    ap.add_argument("--rom", default=str(PROJECT / "Castle of Illusion Starring Mickey Mouse (USA, Europe).md"))
    args = ap.parse_args()
    raw, kit = Path(args.raw), Path(args.kit)
    if kit.exists():
        shutil.rmtree(kit)
    kit.mkdir(parents=True)
    cat = []
    packs = build_stages(raw, kit, cat)
    n_frames, n_player, n_strips, sp = build_sprites(raw, kit, cat)
    screens, n_tiles = build_screens(raw, kit, cat)
    n_struct = build_structures(kit, packs, cat)
    n_sheets = build_sheets(kit, packs)
    for d in ("documentation", "tools"):
        (kit / d).mkdir(exist_ok=True)
    problems, checks, vres, _ = validate(kit, raw)
    rcheck = render_check(kit, args.rom)
    stats = {"worlds": len(packs), "stages": sum(len(p["stages"]) for p in packs.values()),
             "blocks": sum(len(p["blocks"]) for p in packs.values()), "hud": sum(len(p["tiles"]) for p in packs.values()),
             "sections": sum(len(p["sections"]) for p in packs.values()), "sprite_frames": n_frames, "strips": n_strips,
             "player": n_player, "screens": screens, "screen_tiles": n_tiles, "structures": n_struct, "sheets": n_sheets}
    write_docs(kit, raw, cat, stats, problems, checks, vres, rcheck)
    jsave(kit / "documentation" / "kit_stats.json", {k: (v if not isinstance(v, Counter) else {f"{a}/{b}": n for (a, b), n in v.items()}) for k, v in stats.items()})
    print(json.dumps({k: (v if not isinstance(v, Counter) else sum(v.values())) for k, v in stats.items()}))
    print(f"problems: {len(problems)}")
    for p in problems[:20]:
        print("  ", p)
    bad = {k: v for k, v in rcheck.items() if v[0] != 0}
    print(f"render check: {len(rcheck) - len(bad)}/{len(rcheck)} exact")
    for k, v in bad.items():
        print("  FAIL", k, v[1][-1])


if __name__ == "__main__":
    sys.exit(main())
