#!/usr/bin/env python3
"""Sprite redraw package (for PixelLab or any pixel artist) from a
`coi-hd-play --missing DIR --all-sprites` export: one folder per frame
the stage showed, with the original, enlarged references, the mask and
the exact sizes a replacement may have, grouped by category, plus contact
sheets and frames.json. Mirrored frames (key ending in h) are left out
when their unmirrored frame is present: the renderer draws the mirror
from it. Private artwork reference: no ROM, not a texture pack.

usage: sprite_art_package.py EXPORT_DIR OUT_ZIP [--stage-name NAME]
"""
import json, sys, zipfile, io
from pathlib import Path
from PIL import Image

HERE = Path(__file__).resolve().parent


def enlarge(im, k):
    return im.resize((im.width * k, im.height * k), Image.NEAREST)


def on(bg, im):
    o = Image.new("RGBA", im.size, bg)
    o.alpha_composite(im)
    return o


def png_bytes(im):
    b = io.BytesIO()
    im.save(b, "PNG")
    return b.getvalue()


def main():
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    stage = sys.argv[sys.argv.index("--stage-name") + 1] if "--stage-name" in sys.argv else "stage 0-0"
    cats = json.loads((HERE.parent / "data" / "object_categories.json").read_text())
    meta = json.loads((src / "missing_sprites.json").read_text())
    keys = {m["key"] for m in meta}
    frames = []
    for m in sorted(meta, key=lambda m: m["key"]):
        k = m["key"]
        if k[7] == "h" and (k[:7] + "n" + k[8:]) in keys:
            continue
        t = m["object_types"][0]
        cat = cats["player"] if t == "$01" else cats["types"].get(t, "objects")
        frames.append(dict(m, category=cat))
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        sheets = {}
        for f in frames:
            k, cat = f["key"], f["category"]
            im = Image.open(src / "sprites" / f"{k}.png").convert("RGBA")
            w, h = im.size
            d = f"{cat}/{k}"
            z.writestr(f"{d}/original_1x.png", png_bytes(im))
            z.writestr(f"{d}/reference_2x.png", png_bytes(enlarge(im, 2)))
            z.writestr(f"{d}/reference_4x.png", png_bytes(enlarge(im, 4)))
            z.writestr(f"{d}/reference_4x_on_grey.png", png_bytes(on((128, 128, 128, 255), enlarge(im, 4))))
            mask = Image.new("L", im.size)
            mask.putdata([255 if a else 0 for a in im.getchannel("A").getdata()])
            z.writestr(f"{d}/mask_1x.png", png_bytes(mask.convert("RGBA")))
            f["sizes"] = {"2x": [w * 2, h * 2], "3x": [w * 3, h * 3], "4x": [w * 4, h * 4]}
            f["mirror_also_covered"] = (k[:7] + "h" + k[8:]) in keys
            sheets.setdefault(cat, []).append((k, im))
        for cat, ims in sheets.items():
            cols = 8
            cw = max(i.width for _, i in ims) * 3 + 8
            ch = max(i.height for _, i in ims) * 3 + 8
            sheet = Image.new("RGBA", (cols * cw, ((len(ims) + cols - 1) // cols) * ch), (128, 128, 128, 255))
            for n, (_, i) in enumerate(ims):
                sheet.alpha_composite(enlarge(i, 3), ((n % cols) * cw + 4, (n // cols) * ch + 4))
            z.writestr(f"sheets/{cat}.png", png_bytes(sheet))
        z.writestr("frames.json", json.dumps(frames, indent=1))
        counts = {c: len(v) for c, v in sheets.items()}
        z.writestr("README.md", f"""# Castle of Illusion, {stage}: sprite redraw package

Every sprite frame the game showed in {stage} ({len(frames)} frames: {', '.join(f'{v} {c}' for c, v in counts.items())}),
for redrawing (e.g. with PixelLab). Private artwork reference: no ROM.

Each `CATEGORY/KEY/` folder:

* `original_1x.png`: the frame as the game draws it (transparent background).
* `reference_2x.png`, `reference_4x.png`: the same, enlarged with hard pixels;
  `reference_4x_on_grey.png` for viewing.
* `mask_1x.png`: white = drawn pixel.

`frames.json`: per frame the key, category, size, origin (the object's
position inside the image; Mickey's feet), object type, animation table,
animation id and frame, palette lines, how often it was shown, and the
exact sizes of a 2x, 3x or 4x replacement.

## Rules for a replacement

1. **Exact size:** original size times 2, 3 or 4 (`sizes` in frames.json),
   same framing: the character stands where it stands in the reference
   (the image is placed by the original's box, never moved or scaled).
2. **Transparent background** (PNG with alpha). Stay inside the box.
3. **Full brightness:** the game applies its own fades and flashes.
4. **One direction is enough:** frames that also appear mirrored are
   marked `mirror_also_covered`; the game flips your image for those.
5. Name the file `KEY.png` (e.g. `m021ADAn0040.png`) and put all of them
   in one folder; `pixellab_import.py` makes the sprite pack and checks
   sizes and silhouettes.

## PixelLab workflow (suggested)

* Settle the look on one frame first (Mickey standing,
  `player/m021ADAn0040`): image-to-image / edit with `reference_2x.png`
  as the init image, side view, transparent background, at 2x size.
* Use that approved frame as the **style image** for every other frame,
  each with its own reference as the init image, so all frames match.
* 2x (pixel art at twice the detail, shown crisp at 4x) keeps the
  pixel-art look; 4x gives finer detail. Mix per frame if needed.
* Keep poses and outlines close to the reference: the game's hit boxes
  and animation timing are the original's.
""")
    print(f"{out}: {len(frames)} frames ({counts})")


if __name__ == "__main__":
    main()
