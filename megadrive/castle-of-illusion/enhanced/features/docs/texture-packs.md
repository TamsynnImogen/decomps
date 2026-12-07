# Texture packs: format and guide for artists

A texture pack is a folder of PNG files and a `manifest.json`. It replaces
how the game looks, never how it plays: art is drawn at the game's own
positions, and collision, sizes and timing come from the game.

Packs are kept outside the game data and never contain the original
graphics' guides (`reference/` from the exporter is for artists only).
Do not distribute packs made of the original art (the exporter's
untouched templates).

## Getting started

```sh
# from the castle-of-illusion folder, with your own ROM
cd enhanced/features && cargo build --release -p coi-present && cd ../..
B=enhanced/features/target/release
$B/coi-hd-export ROM build/packs/forest --scale 4          # templates + guides
$B/coi-hd-export ROM build/packs/forest_s2x --scale 4 --style scale2x
# paint over files in build/packs/forest/blocks or sections, then:
$B/coi-hd-validate build/packs/forest build/packs/forest
$B/coi-hd-render ROM build/shot --pack build/packs/forest_s2x --pack build/packs/forest --scale 4
```

`--frame N` and `--script S` choose the moment (and so the stage) to
export or render; the default script plays into forest 0-0.

## Folder layout

```
manifest.json
blocks/A/<key>.png      level blocks (foreground)
blocks/B/<key>.png      background blocks
sections/<name>.png     rectangles of a whole plane
tiles/<key>.png         8x8 tiles (HUD)
sprites/<key>.png       object animation frames (Mickey, enemies, items…)
reference/              guides (exporter only; not part of a pack)
metadata.json           exporter only: what each asset is and where it is used
```

Only `manifest.json` matters to the game; files may be organised freely
inside the pack (paths must be relative and may not leave the pack).

## manifest.json

```json
{
  "format": 1,
  "name": "Forest HD",
  "author": "you",
  "version": "1.0",
  "game": ["<SHA-256 of the ROM revision>"],
  "scale": 4,
  "blocks":   [{"key": "b9f3…", "file": "blocks/A/b9f3….png", "category": "foreground", "stages": [0]}],
  "tiles":    [{"key": "0123…-2", "file": "tiles/0123…-2.png", "category": "hud"}],
  "sections": [{"plane": "A", "stage": 0, "x": 0, "y": 0, "w": 512, "h": 256, "file": "sections/A_x00000_y0000.png"}],
  "sprites":  [{"key": "m021ADAn0040", "file": "sprites/m021ADAn0040.png", "category": "player"}],
  "reference_palettes": {"0": ["#000000", "…64 colours…"]},
  "animated_tiles": {"0": [365, 366, 367, 368]}
}
```

| Field | Meaning |
|---|---|
| `format` | 1. Other values are refused |
| `scale` | Default replacement scale; an entry may give its own `scale` |
| `game` | ROM revisions the pack was made for (informational for now) |
| block `key` | Content hash of the block's four tiles with flips and palette lines (`b` + 16 hex digits). The same block anywhere uses the same art |
| tile `key` | Content hash of the tile pattern + `-` palette line |
| sprite `key` | `m` + the frame mapping's ROM address (6 hex digits) + `n` or `h` (drawn mirrored) + the object's tile base (4 hex digits), e.g. `m05D822n23DB` (a walking tree). Exports, coverage reports and `missing_sprites.json` give the keys |
| `stages` | Optional: only in these stages (`$FFFF42`, 0 = forest 0-0) |
| `category` | foreground, background, player, enemies, objects, collectibles, effects, hud, fonts: lets players switch groups on and off (Hybrid mode) |
| `clip` | true: show the art only where the original is drawn (keeps the silhouette exactly) |
| section | `plane` A (level coordinates) or B (plane coordinates), `stage`, rectangle `x y w h` in original pixels |
| `reference_palettes` | The palette the art was painted against, per stage; used to follow the game's fades. The exporter fills it in |
| `animated_tiles` | VRAM tiles the game animates, per stage; sections are not drawn over them. The exporter fills it in |

### Sizes

Every image must be exactly its original size times its scale:

| Asset | 1× | 2× | 4× | 8× |
|---|---|---|---|---|
| tile | 8×8 | 16×16 | 32×32 | 64×64 |
| block | 16×16 | 32×32 | 64×64 | 128×128 |
| section 512×256 | 512×256 | 1024×512 | 2048×1024 | 4096×2048 |
| sprite frame | its original image (e.g. 40×40) | 80×80 | 160×160 | 320×320 |
| forest 0-0 plane A (whole) | 3840×256 | 7680×512 | 15360×1024 | — |

A wrong size is never stretched: the game logs it and shows the original.

### Precedence and several packs

Packs load in the order given; a later pack overrides an earlier one for
the same asset. Environment, sprite and HUD packs can stay separate and
load together (`--pack env --pack sprites --pack hud`);
`tools/merge_packs.py` makes one pack with the same result. Within the picture, per pixel: section, then block, then
tile, then the original. A good set-up is a generated Scale2x pack first
(everything looks clean) and hand-painted packs after it.

## Painting guide

1. Export templates at the scale you paint at. Each file is the original
   enlarged with hard pixels: paint over it and keep its size.
2. Keep transparency where the original is transparent
   (`reference/.../*_mask.png`: white drawn, black see-through). The
   player collides with the original shapes: a ledge painted 3 px higher
   than the original looks like Mickey floating.
3. Sections are for big unique features; blocks for repeating terrain. A
   painted section must still meet the next one: paint across the join
   and cut, or check with the validator.
4. Guides: `reference/sections/*_guide.png` overlays the 16-px block grid
   and the collision types (red solid, blue jump-through, yellow slopes,
   black pits, cyan water, magenta damage).
5. Image generators: ask for a redraw at exactly the template size, same
   composition, same outlines and transparent areas, no new objects.

### Sprites

* One image per frame key, exactly the original frame image times the
  scale: the template (`*_x4_template.png`) shows the size and where the
  object's origin is (`origin` in the metadata). The renderer places it
  where the game places the original, in the game's draw order and with
  its priority against the planes; it never moves or resizes it.
* Draw inside the box. Transparent texels show what is behind, so the
  silhouette may be finer than the original's pixels.
* `silhouette` (optional, written by the pack tools): the original
  frame's drawn pixels as a hash. With it, the art is used only while the
  game shows that same art for the key; otherwise the fallback is drawn.
  One mapping can show different art: Mickey on the title screen uses
  mapping `$04F422` with other tiles loaded than in the attract scene.
* `h` frames are the `n` frame mirrored: one of the two is enough, the
  other is drawn flipped.
* Paint at full brightness: the renderer follows the game's fades and
  flashes. Palette variants (another tile base, e.g. a different enemy
  colour) have their own keys.
* Categories for Hybrid mode: player, enemies, objects (environmental
  sprites, platforms), collectibles, effects (and projectiles).
* A frame with no replacement is drawn as the original or the Enhanced
  picture (`--fallback`).

## Validator

`coi-hd-validate PACK TEMPLATE` checks each block and section of a pack
against the exported originals: size, silhouette changes (warning under
2%, error above), missing transparency, art that looks shifted (error),
and colour steps at section joins (warning). Exit status 1 on errors.

`coi-hd-validate PACK --sprites ROM` checks the sprite entries: key
format, that the key names a frame mapping in the ROM, image size against
the frame's box, empty images, duplicate keys.
