#!/usr/bin/env python3
"""Sprite pack from redrawn frames (PixelLab or any artist): a folder of
KEY.png files, each the original frame size times a whole number (2, 3,
4, ...). Writes a pack (format 1, `sprites`, per-entry scale) with the
category and the original's silhouette from the redraw package, and
reports frames with a wrong size (left out) and how far each redraw's
silhouette strays from the original's (informational: the art may differ
inside the frame's box).

usage: pixellab_import.py REDRAWS_DIR PACKAGE.zip OUT_PACK_DIR [--name NAME]
"""
import json, shutil, sys, zipfile, io
from pathlib import Path
from PIL import Image


def fnv64(bs):
    h = 0xcbf29ce484222325
    for b in bs:
        h = ((h ^ b) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h


def main():
    a = sys.argv[1:]
    redraws, package, out = Path(a[0]), Path(a[1]), Path(a[2])
    name = a[a.index("--name") + 1] if "--name" in a else "Sprites (redrawn)"
    z = zipfile.ZipFile(package)
    frames = {f["key"]: f for f in json.loads(z.read("frames.json"))}
    entries, report = [], []
    (out / "sprites").mkdir(parents=True, exist_ok=True)
    for p in sorted(redraws.glob("*.png")):
        k = p.stem
        f = frames.get(k)
        if not f:
            report.append(f"{p.name}: not a frame of the package; left out")
            continue
        im = Image.open(p).convert("RGBA")
        w, h = f["size"]
        scale = im.width // w
        if scale < 1 or im.size != (w * scale, h * scale):
            report.append(f"{p.name}: {im.width}x{im.height}, but must be {w}x{h} times a whole number ({w*2}x{h*2}, {w*4}x{h*4}, ...); left out")
            continue
        orig = Image.open(io.BytesIO(z.read(f"{f['category']}/{k}/original_1x.png"))).convert("RGBA")
        oa = list(orig.getchannel("A").getdata())
        sil = fnv64(list(w.to_bytes(4, "big")) + list(h.to_bytes(4, "big")) + [1 if v else 0 for v in oa])
        # redraw coverage per original pixel (any opaque texel in its block)
        ra = im.getchannel("A")
        drawn = [ra.crop((x * scale, y * scale, (x + 1) * scale, (y + 1) * scale)).getextrema()[1] > 0 for y in range(h) for x in range(w)]
        lost = sum(1 for o, d in zip(oa, drawn) if o and not d)
        added = sum(1 for o, d in zip(oa, drawn) if not o and d)
        n = max(1, sum(1 for v in oa if v))
        if lost / n > 0.05 or added / n > 0.10:
            report.append(f"{k}: silhouette differs: {100*lost/n:.0f}% of the original's pixels empty, {100*added/n:.0f}% new pixels (check the pose matches)")
        shutil.copyfile(p, out / "sprites" / p.name)
        entries.append({"key": k, "file": f"sprites/{p.name}", "scale": scale, "category": f["category"], "silhouette": "%016x" % sil})
    manifest = {"format": 1, "name": name, "author": "", "version": "0.1", "scale": 4, "sprites": entries}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=1))
    missing = sorted(set(frames) - {e["key"] for e in entries})
    (out / "import_report.txt").write_text("\n".join(report + [f"not redrawn yet: {k}" for k in missing]) + "\n")
    print(f"{out}: {len(entries)} frames imported, {len(missing)} of {len(frames)} not redrawn yet, {len(report)} notes")
    for r in report:
        print("note:", r)


if __name__ == "__main__":
    main()
