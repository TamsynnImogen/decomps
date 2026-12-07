#!/usr/bin/env python3
"""Side-by-side comparisons (Original | Enhanced | HD Remastered) from
coi-hd-play shot files (fNNNNN_1_classic.png, _2_enhanced.png, _3_hd.png)
or coi-hd-render outputs (PREFIX_classic_x4.png, _enhanced_x4.png,
_hd_x4.png), labelled, at full resolution.

usage: hd_compare.py OUT_DIR SHOT_DIR [--render PREFIX LABEL ...]
"""
import sys
from pathlib import Path
from PIL import Image, ImageDraw


def panel(paths, title, out):
    ims = [Image.open(p).convert("RGB") for p in paths]
    w, h = ims[0].size
    gap, top = 16, 40
    o = Image.new("RGB", (w * 3 + gap * 2, h + top), (24, 24, 24))
    d = ImageDraw.Draw(o)
    for i, (im, lab) in enumerate(zip(ims, ("1. Original", "2. Enhanced", "3. HD Remastered"))):
        o.paste(im, (i * (w + gap), top))
        d.text((i * (w + gap) + 8, 12), f"{lab}   {title}", fill=(240, 240, 240))
    o.save(out)


def main():
    out, shots = Path(sys.argv[1]), Path(sys.argv[2])
    (out / "comparisons").mkdir(parents=True, exist_ok=True)
    (out / "hd").mkdir(parents=True, exist_ok=True)
    for hd in sorted(shots.glob("f*_3_hd.png")):
        f = hd.name[:6]
        panel([shots / f"{f}_1_classic.png", shots / f"{f}_2_enhanced.png", hd], f"bot run frame {int(f[1:])}", out / "comparisons" / f"{f}_original_enhanced_hd.png")
        Image.open(hd).save(out / "hd" / f"{f}_hd.png")
    args = sys.argv[3:]
    while args and args[0] == "--render":
        prefix, label = args[1], args[2]
        args = args[3:]
        panel([f"{prefix}_classic_x4.png", f"{prefix}_enhanced_x4.png", f"{prefix}_hd_x4.png"], label, out / "comparisons" / f"{label}_original_enhanced_hd.png")
        Image.open(f"{prefix}_hd_x4.png").save(out / "hd" / f"{label}_hd.png")


if __name__ == "__main__":
    main()
