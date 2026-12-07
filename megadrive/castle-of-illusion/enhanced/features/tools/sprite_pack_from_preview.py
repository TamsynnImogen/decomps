#!/usr/bin/env python3
"""Make a loadable sprite pack (pack format 1, `sprites`) from a sprite
preview package exported from the artwork kit (metadata/replacements.json,
metadata/stage_*_objects.json, metadata/player.json, sprites/...).

Keys become the renderer's frame keys, m{MAPPING}{n|h}{BASE}
(present/src/sprites.rs). The kit captured a frame once per distinct
drawn image, so fades gave several captures of one frame; the renderer
applies fades itself, so one capture per key is kept: the most-sighted,
which is checked to also be the brightest (reported otherwise). PNGs are
copied byte for byte.

With --kit RAW_DIR (the artwork kit's raw output, holding player/frames
and sprites/frames), each entry also gets the silhouette of the original
frame it was made from, so the renderer uses it only while the game shows
that art (present/src/sprites.rs `silhouette`).

usage: sprite_pack_from_preview.py PREVIEW_DIR OUT_DIR [--name NAME] [--kit RAW_DIR]
"""
import json, shutil, sys
from pathlib import Path
from PIL import Image

HERE = Path(__file__).resolve().parent


def key(mapping, mirrored, base):
    return "m%06X%s%04X" % (int(mapping.strip("$"), 16), "h" if mirrored else "n", int(base.strip("$"), 16))


def fnv64(bs):
    h = 0xcbf29ce484222325
    for b in bs:
        h = ((h ^ b) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h


def silhouette(png):
    im = Image.open(png).convert("RGBA")
    w, h = im.size
    a = im.tobytes()[3::4]
    return "%016x" % fnv64(list(w.to_bytes(4, "big")) + list(h.to_bytes(4, "big")) + [1 if v else 0 for v in a])


def brightness(p):
    b = Image.open(p).convert("RGBA").tobytes()
    px = [b[i] + b[i + 1] + b[i + 2] for i in range(0, len(b), 4) if b[i + 3]]
    return sum(px) / max(1, len(px))


def main():
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    name = sys.argv[sys.argv.index("--name") + 1] if "--name" in sys.argv else "Forest 0-0 sprites (4x enhanced preview)"
    kit = Path(sys.argv[sys.argv.index("--kit") + 1]) if "--kit" in sys.argv else None
    cats = json.loads((HERE.parent / "data" / "object_categories.json").read_text())
    rep = json.loads((src / "metadata/replacements.json").read_text())
    objs = {f["file"]: f for f in json.loads(next((src / "metadata").glob("stage_*_objects.json")).read_text())["frames"]}
    player = json.loads((src / "metadata/player.json").read_text())
    pframes = {f["file"]: f for a in player["animations"] for f in a["frames"] if "file" in f}
    groups, report = {}, {"source": str(src.name), "kept": 0, "fade_duplicates_dropped": [], "identical_duplicates_dropped": [], "warnings": []}
    for a in rep["assets"]:
        if a["texture_size"] != [a["logical_size"][0] * rep["scale"], a["logical_size"][1] * rep["scale"]]:
            report["warnings"].append(f"{a['path']}: texture size is not logical size x scale")
            continue
        if a["category"] == "player":
            f = pframes[a["source"]]
            k, cat, sightings = key(f["mapping"], f["mirrored"], player["tile_base"]), cats["player"], 1
        else:
            f = objs[a["source"]]
            k = key(f["mapping"], f["mirrored"], f["tile_base"])
            cat = cats["types"].get(f["object_types"][0], "objects")
            sightings = f.get("sightings", 1)
        if Image.open(src / a["path"]).size != tuple(a["texture_size"]):
            report["warnings"].append(f"{a['path']}: file size differs from metadata")
            continue
        groups.setdefault(k, []).append((sightings, a, cat))
    entries = []
    for k, g in sorted(groups.items()):
        g.sort(key=lambda t: -t[0])
        best = g[0]
        if len(g) > 1:
            bright = max(g, key=lambda t: brightness(src / t[1]["path"]))
            if bright[1]["path"] != best[1]["path"]:
                report["warnings"].append(f"{k}: most-sighted capture {best[1]['path']} is not the brightest ({bright[1]['path']})")
            same = lambda t: (src / t[1]["path"]).read_bytes() == (src / best[1]["path"]).read_bytes()
            report["identical_duplicates_dropped"] += [t[1]["path"] for t in g[1:] if same(t)]
            report["fade_duplicates_dropped"] += [t[1]["path"] for t in g[1:] if not same(t)]
        dst = out / best[1]["path"]
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src / best[1]["path"], dst)
        e = {"key": k, "file": best[1]["path"], "category": best[2]}
        if kit:
            orig = kit / ("player" if best[2] == "player" else "sprites") / best[1]["source"]
            if orig.exists():
                e["silhouette"] = silhouette(orig)
            else:
                report["warnings"].append(f"{k}: no kit original {orig}; no silhouette")
        entries.append(e)
    manifest = {"format": 1, "name": name, "author": "Immy / ChatGPT (art); converted by sprite_pack_from_preview.py",
                "version": "0.1", "scale": rep["scale"], "sprites": entries}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=1))
    report["kept"] = len(entries)
    (out / "conversion_report.json").write_text(json.dumps(report, indent=1))
    print(f"{len(entries)} sprite keys ({sum(1 for e in entries if e['category'] == 'player')} player), "
          f"{len(report['fade_duplicates_dropped'])} other captures of a kept frame dropped (fades), "
          f"{len(report['identical_duplicates_dropped'])} identical duplicates dropped, {len(report['warnings'])} warnings")
    for w in report["warnings"]:
        print("warning:", w)


if __name__ == "__main__":
    main()
