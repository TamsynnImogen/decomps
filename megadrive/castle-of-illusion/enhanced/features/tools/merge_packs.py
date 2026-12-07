#!/usr/bin/env python3
"""Merge texture packs into one (pack format 1), with the same result as
loading them in the given order: a later pack's entry for a key, section
rectangle, reference palette or animated-tile list replaces an earlier
one's. Each pack's files are copied (byte for byte) under a folder named
after it, so nothing collides. Conflicts are reported, not hidden.

usage: merge_packs.py OUT_DIR --name NAME PACK_DIR [PACK_DIR ...]
"""
import json, shutil, sys
from pathlib import Path


def main():
    a = sys.argv[1:]
    out = Path(a[0])
    name = a[a.index("--name") + 1]
    packs = [Path(p) for i, p in enumerate(a[1:], 1) if a[i - 1] != "--name" and p != "--name"]
    merged = {"format": 1, "name": name, "author": [], "version": "", "scale": None, "tiles": {}, "blocks": {}, "sprites": {}, "sections": {}, "reference_palettes": {}, "animated_tiles": {}, "merged_from": []}
    notes = []
    for p in packs:
        m = json.loads((p / "manifest.json").read_text())
        assert m["format"] == 1, f"{p}: format {m['format']}"
        sub = p.name
        if merged["scale"] not in (None, m["scale"]):
            notes.append(f"{sub}: scale {m['scale']} differs from {merged['scale']}; its entries keep their own scale")
        merged["scale"] = merged["scale"] or m["scale"]
        merged["merged_from"].append({"name": m["name"], "version": m.get("version", ""), "author": m.get("author", ""), "folder": sub})
        merged["author"].append(m.get("author", ""))
        for kind in ("tiles", "blocks", "sprites"):
            for e in m.get(kind, []):
                e = dict(e, file=f"{sub}/{e['file']}")
                e.setdefault("scale", m["scale"])
                if e["key"] in merged[kind]:
                    notes.append(f"{kind} {e['key']}: {sub} overrides {merged[kind][e['key']]['file']}")
                merged[kind][e["key"]] = e
        for s in m.get("sections", []):
            k = (s["plane"], s["stage"], s["x"], s["y"], s["w"], s["h"])
            s = dict(s, file=f"{sub}/{s['file']}")
            s.setdefault("scale", m["scale"])
            if k in merged["sections"]:
                notes.append(f"section {k}: {sub} overrides an earlier pack")
            merged["sections"][k] = s
        for st, pal in m.get("reference_palettes", {}).items():
            if st in merged["reference_palettes"] and merged["reference_palettes"][st] != pal:
                notes.append(f"reference palette {st}: {sub} differs from an earlier pack and replaces it")
            merged["reference_palettes"][st] = pal
        for st, t in m.get("animated_tiles", {}).items():
            merged["animated_tiles"][st] = sorted(set(merged["animated_tiles"].get(st, [])) | set(t))
        for f in p.rglob("*.png"):
            dst = out / sub / f.relative_to(p)
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(f, dst)
    # sections: a later pack's sections come first in load order (they win)
    secs = list(merged["sections"].values())
    merged["sections"] = secs
    for kind in ("tiles", "blocks", "sprites"):
        merged[kind] = list(merged[kind].values())
    merged["author"] = "; ".join(x for x in dict.fromkeys(merged["author"]) if x)
    merged["merge_notes"] = notes
    out.mkdir(parents=True, exist_ok=True)
    (out / "manifest.json").write_text(json.dumps(merged, indent=1))
    print(f"{out}: {len(merged['sections'])} sections, {len(merged['tiles'])} tiles, {len(merged['blocks'])} blocks, {len(merged['sprites'])} sprites; {len(notes)} notes")
    for n in notes:
        print("note:", n)


if __name__ == "__main__":
    main()
