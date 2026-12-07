#!/usr/bin/env python3
"""Finish the HD artwork kit: README, MISSING_ASSETS, palette notes,
documentation and tool sources, checksums, and the archives (each one
test-extracted and checked against the checksums).

    hd_kit_finish.py RAW_DIR KIT_DIR OUT_DIR

Game content: the archives are private references; never commit them.
"""

import hashlib
import json
import shutil
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
FEATURES = HERE.parent
PROJECT = FEATURES.parents[1]
TOP = ["README.md", "ASSET_INDEX.json", "ASSET_INDEX.md", "EXTRACTION_REPORT.md", "MISSING_ASSETS.md", "PALETTE_NOTES.md"]


def jload(p):
    return json.loads(Path(p).read_text())


def palette_notes(kit):
    """Palette changes after the round's fade-in. In every stage recording
    the fade-in is the same 7 palette steps (snapshots 0-15) and the
    palette is settled by snapshot 24, so states first seen from snapshot
    20 on are the round's own changes."""
    rows, special = [], []
    for st in sorted(kit.glob("references/worlds/*/stage_*/stage_info.json")):
        i = jload(st)
        states = i["palette_states"]
        pool = [s for s in states if s["first_snapshot"] >= 20]
        settled = pool
        changing = sorted({k for a in pool for b in pool for k in range(64) if a["colours"][k] != b["colours"][k]})
        rows.append((i["stage"], i["name"], len(settled), changing))
        if changing:
            special.append((i["name"], len(settled), changing))
    md = ["# Palette notes", "",
          "Palette (CRAM) changes after each round's fade-in, measured frame by frame over the stage recordings (snapshots 20-599; the fade-in is snapshots 0-15). Replacement art is painted in one palette (the template's, snapshot 150); the renderer only follows fades (brightness per palette line and channel), so the stages below need special treatment.", "",
          "| Stage | Distinct palettes after the fade-in | Entries that change |", "|---|---|---|"]
    md += [f"| {n} | {k} | {', '.join(map(str, c)) or '-'} |" for _, n, k, c in rows]
    md += ["", "## Observed effects (render check at snapshot 450 against 150)", "",
           "* stage_01_0-1: the forest turns from day to night during the round (green to blue palette, gradually). Needs night (and in-between) art or a palette-following renderer.",
           "* stage_03_0-3, stage_10_2-1, stage_24_4-1: a few colours cycle (water/storm flicker): 98-100% of the differing pixels are exactly the template-time colours.",
           "* stage_12_2-3: colour flicker; about half the differing pixels are exactly the template-time colours, the rest are tinted by the renderer's fade following.",
           "* Clock tower and library (level 4): the table agrees with the routines in docs/levels.md: $00DAFE rotates entries 42-44 (stages 25, 26 = 4-2, 4-3) and $00DAD2 rotates entries 54-56 (stage 24 = 4-1). Paint those colours so that rotating them still reads (or plan animated replacement art).",
           "* stage_09_2-0, stage_11_2-2: a few colours change (3 and 7 palettes; entries in the table); not examined further.",
           "* stage_27_5-0 (Mizrabel's tower, final boss room): nearly every colour changes during the 600 recorded frames (20 palettes): a whole-screen palette effect; not examined further.",
           "* Fades: every round fades in from black (snapshots 0-~100); the renderer follows fades for replacement art.",
           "", "Palette states per stage: palettes/<stage>/palette_states.json (all states in order, 64 colours each) and swatches."]
    (kit / "PALETTE_NOTES.md").write_text("\n".join(md) + "\n")
    return special


def missing(kit, raw):
    sp = jload(kit / "references" / "sprites" / "sprites.json")
    seen = sorted(sp["object_types_seen"])
    report = jload(raw / "report.json")
    runs = {r.get("run"): r for r in report if "run" in r}
    chain = runs.get("chain", {})
    md = ["# Missing and incomplete assets", "",
          "What the kit does not contain, or contains with limits. Each point says how it was established.", "",
          "## Replacement support (renderer)", "",
          "| Category | Extracted | Replaceable now |", "|---|---|---|",
          "| Level blocks (plane A/B) | yes, all 28 stages | yes (blocks) |",
          "| Plane sections (512x256) | yes | yes (add the entry to manifest sections) |",
          "| HUD (window) tiles | yes | yes (tiles) |",
          "| Menu/story/intermission/ending screen tiles | yes (230 screens) | yes (interface pack, outside levels) |",
          "| Object sprites (enemies, bosses, items, effects, platforms) | yes, as displayed (see below) | no: not implemented |",
          "| Mickey | yes, every frame of the 40 animations with its streamed art | no: not implemented |",
          "| Fonts | as tiles (screen and HUD tiles) | as tiles |",
          "| Palette cycling / day-night | palettes recorded per frame | no (PALETTE_NOTES.md) |", "",
          "## Coverage limits", "",
          f"* Stages: all 28 (0-27) from their recordings. The native chain run reached stages {chain.get('stages_reached')}; stages 17-21 (castle rounds 3-4 to 3-8) were not reached by it because forcing level complete ends level 3 early, so their sprites come only from their 600-frame idle recordings (enemies that appear further into those rounds are missing).",
          "* Templates come from one moment per stage (snapshot 150). Map-slot animation (blocks written into the map only while on screen, docs/levels.md) is captured only for slots on screen in the recording; others show the ROM's map value.",
          "* Animated tiles: every state seen in 480 settled frames per stage was exported; an animation with a longer period could have unseen states.",
          f"* Object types seen displayed: {len(seen)} of the 197 seen in earlier analysis (docs/objects.md); objects that never appeared in these runs are missing. Types seen: {', '.join(seen)}.",
          "* Sprite frames are only those displayed in the runs; frames of an animation never shown are not drawn (animation_strips.json lists which frames each strip has). Frames are drawn from that moment's VRAM: art streamed by DMA could lag one frame; per animation frame and palette the most frequent render was kept and the others rejected (report.json: rejected_renders). Renders seen once (mid-fade, hit flash) are kept and flagged by 'sightings' in ASSET_INDEX.json.",
          "* Hitboxes: the mapping header bytes are exported (docs/sprites.md: bytes 1-2 / 3-4 are probably the hit box extents, tentative); docs/combat.md (HitBoxes $0699CE) is not applied to the frames.",
          "* Boss arenas: they are stages (e.g. 0-5 = stage 4, 5-0 = stage 27) and are exported as stages; bosses fought in boss_0_5 and boss_5_0 recordings and the chain run.",
          "* Screens: settled frames (palette unchanged for 8 frames), every 10th frame, at most 40 per game state and source; long sequences (the ~12,000-frame ending) are therefore sampled, not complete. Options screen and Practice/Hard variants were captured only as reached by the runs (game states in EXTRACTION_REPORT.md).",
          "* Screen tiles: one picture per tile key; a tile shown in different colours on different screens keeps the colours of the first capture.",
          "* Raster effects (stage 7 room flip, $10; stages 18-20 line-wave parallax) are visible in screenshots only; templates are unaffected by them.",
          "* Collision overlays use the block's collision type from the stage's CollisionTypes table; objects that act as platforms are not in the collision map."]
    (kit / "MISSING_ASSETS.md").write_text("\n".join(md) + "\n")


README = """# Castle of Illusion HD artwork kit

Private artwork-development references generated from a local copy of the
game (Mega Drive, USA/Europe) by the project's own tools. Not a
distributable texture pack: it contains the original game graphics.

Start here:

* `ASSET_INDEX.md`: counts by category and stage; `ASSET_INDEX.json`: every
  asset (id, renderer key, files, sizes at 1x/2x/4x/8x, stages, collision,
  support status).
* `EXTRACTION_REPORT.md`: how everything was made and validated.
* `MISSING_ASSETS.md`: what is not included or not yet replaceable.
* `PALETTE_NOTES.md`: palette cycling, day/night, fades: art that needs care.
* `documentation/texture-packs.md`: the pack format and painting rules;
  `documentation/hd-graphics.md`: how the game draws its pictures.

## Layout

* `templates/{2x,4x,8x}/<pack>/`: working texture packs (renderer format
  1). Each file is the original enlarged with hard pixels: paint over it at
  the same size. 8x is the master resolution; 4x and 2x can be derived
  from it (downscale by 2 and 4). Packs: one per world (blocks, HUD tiles,
  sections), `interface` (menu, story and intermission tiles), `sprites`
  (frames for painting; the renderer cannot load sprites yet).
* `references/`: originals at 1x, never to be shipped in a pack:
  `worlds/<world>/<stage>/` (plane A foreground and plane B background as
  separate images, sections at 1x, section previews with 64 px of
  neighbours, stage_info.json with plane sizes, scroll modes, parallax
  routine, camera limits, animated tiles, palette states),
  `blocks/`, `hud/`, `structures/` (groups of rarely used blocks that form
  one picture: trees, rocks, buildings; mapped back to their blocks),
  `animations/tiles/`, `sprites/` (frames, animation strips aligned on the
  object origin, Mickey), `menus/`, `cinematics/`, `intermissions/` (each
  screen: screenshot, planes, window, sprite layer, palette, tiles),
  `fonts_and_screen_tiles/`.
* `guides/`: kept apart from the art: `transparency/` (white drawn, black
  see-through), `silhouettes/`, `collisions/` (block grid + collision
  colours: red solid, blue jump-through, yellow slopes, black pits, cyan
  water, magenta damage), `boundaries/` (8 px tile and 16 px block grid).
* `contact_sheets/`: labelled overviews (labels outside the art).
* `screenshots/original|enhanced|hd/`: every stage at its template moment
  (classic, automatic Scale2x, and the user's HD forest background test),
  plus every captured screen.
* `palettes/`: palette states per stage with swatches.
* `tools/`: sources of the exporter, renderer, validator and kit builder.

## Painting rules (short)

1. Keep the exact size of the template you paint over.
2. Keep transparency where the original is transparent; keep outlines
   where the original has them (collision follows the original).
3. Blocks repeat: a block file is used everywhere that block appears
   (`uses_per_stage` in metadata.json). For a large unique feature use the
   section or the structure reference and cut the result into blocks.
4. File names are identifiers: keep them. `KEY_HASH.png`: KEY is the
   renderer key, HASH separates colour variants of the same key.
5. Sections are inactive until added to the pack's manifest `sections`;
   they then override blocks in their rectangle.

## Archives

The kit is split into independent archives, each with these top-level
indexes: documentation, one per world, sprites, interface, cinematics.
`checksums.sha256` lists every file of the whole kit.
"""


def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def main():
    raw, kit, out = map(Path, sys.argv[1:4])
    special = palette_notes(kit)
    missing(kit, raw)
    (kit / "README.md").write_text(README)
    doc = kit / "documentation"
    for f in ("enhanced/features/docs/hd-graphics.md", "enhanced/features/docs/texture-packs.md", "docs/sprites.md", "docs/levels.md",
              "docs/objects.md", "docs/assets.md", "docs/hardware/boot-and-interrupts.md"):
        shutil.copyfile(PROJECT / f, doc / Path(f).name)
    tools = kit / "tools"
    for f in list((FEATURES / "present" / "src").rglob("*.rs")) + [FEATURES / "present" / "Cargo.toml", HERE / "hd_kit.py", HERE / "hd_kit_finish.py"]:
        dst = tools / f.relative_to(FEATURES)
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(f, dst)
    (tools / "README.md").write_text("Sources of the tools that made this kit (enhanced/features in the project). Build: `cargo build --release -p coi-present` in enhanced/features; they need the ROM and the project's recordings. Not needed for painting.\n")
    # checksums of the whole kit
    files = sorted(p for p in kit.rglob("*") if p.is_file() and p.name != "checksums.sha256")
    sums = {str(p.relative_to(kit)): sha(p) for p in files}
    (kit / "checksums.sha256").write_text("".join(f"{h}  {n}\n" for n, h in sums.items()))
    print(f"{len(files)} files checksummed; palette special cases: {[s[0] for s in special]}")

    # archives
    worlds = sorted(p.name for p in (kit / "templates" / "4x").iterdir() if p.name.startswith("world_"))
    parts = {"COI-HD-00-Documentation": ["documentation", "tools", "palettes"]}
    for i, w in enumerate(worlds):
        stages = [p.name for p in (kit / "references" / "worlds" / w).iterdir()]
        sel = [f"templates/{s}x/{w}" for s in (2, 4, 8)] + [f"references/worlds/{w}", f"references/blocks/{w}", f"references/hud/{w}", f"references/structures/{w}"]
        sel += [f"references/animations/tiles/{s}" for s in stages] + [f"palettes/{s}" for s in stages]
        sel += [f"guides/{g}/{w}" for g in ("transparency", "silhouettes", "collisions", "boundaries")]
        sel += [f"contact_sheets/{w}", f"contact_sheets/interface/hud_tiles_{w}.png"] + [f"screenshots/{k}/{w}" for k in ("original", "enhanced", "hd")]
        parts[f"COI-HD-{i + 1:02}-{w.replace('world_', 'World').replace('_', '-')}"] = sel
    parts["COI-HD-Sprites"] = [f"templates/{s}x/sprites" for s in (2, 4, 8)] + ["references/sprites", "guides/transparency/sprites", "guides/silhouettes/sprites", "contact_sheets/sprites"]
    parts["COI-HD-Interface"] = [f"templates/{s}x/interface" for s in (2, 4, 8)] + ["references/fonts_and_screen_tiles", "references/menus", "references/intermissions", "references/other_screens", "contact_sheets/interface"]
    parts["COI-HD-Cinematics"] = ["references/cinematics", "screenshots/original/screens"]
    out.mkdir(parents=True, exist_ok=True)
    covered = set(TOP) | {"checksums.sha256"}
    results = []
    for name, sel in parts.items():
        z = out / f"{name}.zip"
        z.unlink(missing_ok=True)
        n = 0
        with zipfile.ZipFile(z, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
            for t in TOP + ["checksums.sha256"]:
                zf.write(kit / t, f"Castle-of-Illusion-HD-Artwork-Kit/{t}")
            for s in sel:
                p = kit / s
                for f in ([p] if p.is_file() else sorted(x for x in p.rglob("*") if x.is_file())) if p.exists() else []:
                    rel = str(f.relative_to(kit))
                    zf.write(f, f"Castle-of-Illusion-HD-Artwork-Kit/{rel}")
                    covered.add(rel)
                    n += 1
        results.append((z, n))
    left = [n for n in sums if n not in covered]
    # test-extract each archive and compare with the checksums
    test = out / "_extract_test"
    for z, n in results:
        shutil.rmtree(test, ignore_errors=True)
        with zipfile.ZipFile(z) as zf:
            bad = zf.testzip()
            zf.extractall(test)
        got = {str(p.relative_to(test / "Castle-of-Illusion-HD-Artwork-Kit")): p for p in (test / "Castle-of-Illusion-HD-Artwork-Kit").rglob("*") if p.is_file()}
        mism = [k for k, p in got.items() if k in sums and sha(p) != sums[k]]
        pngs = sum(1 for k in got if k.endswith(".png"))
        print(f"{z.name}: {z.stat().st_size / 1048576:.1f} MiB, {len(got)} files ({pngs} PNG), zip test {'ok' if bad is None else bad}, checksum mismatches {len(mism)}")
    shutil.rmtree(test, ignore_errors=True)
    print(f"files in no archive: {len(left)} {left[:10]}")
    full = out / "Castle-of-Illusion-HD-Artwork-Kit.zip"
    full.unlink(missing_ok=True)
    with zipfile.ZipFile(full, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        for f in sorted(p for p in kit.rglob("*") if p.is_file()):
            zf.write(f, f"Castle-of-Illusion-HD-Artwork-Kit/{f.relative_to(kit)}")
    shutil.rmtree(test, ignore_errors=True)
    with zipfile.ZipFile(full) as zf:
        bad = zf.testzip()
        zf.extractall(test)
    ex = {str(p.relative_to(test / "Castle-of-Illusion-HD-Artwork-Kit")): p for p in (test / "Castle-of-Illusion-HD-Artwork-Kit").rglob("*") if p.is_file()}
    mism = [k for k, p in ex.items() if k in sums and sha(p) != sums[k]]
    print(f"{full.name}: {full.stat().st_size / 1048576:.1f} MiB, {len(ex)} files ({sum(1 for k in ex if k.endswith('.png'))} PNG), zip test {'ok' if bad is None else bad}, checksum mismatches {len(mism)}, missing {len(set(sums) - set(ex))}")
    shutil.rmtree(test, ignore_errors=True)


if __name__ == "__main__":
    main()
