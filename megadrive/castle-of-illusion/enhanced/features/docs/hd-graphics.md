# HD graphics: how the game builds its picture, and how art is replaced

Status 2026-12-07. Evidence levels follow docs/methodology.md: **measured**
= observed in the running game (tool named), **documented** = established
earlier in the faithful project's docs (cited), **design** = a decision of
this system, not a fact about the game.

## 1. The original graphics system

| Topic | Finding | Evidence |
|---|---|---|
| Tile format | 8×8 pixels, 4 bits per pixel, 32 bytes; colour 0 of each palette line is transparent | VDP format; the faithful renderer (native/recomp/src/render.rs) reproduces 2,939/2,940 recorded pictures |
| Tile storage | Nemesis-compressed art decompressed into VRAM; 2,048 tile slots | documented, docs/assets.md |
| Palettes | 4 lines × 16 colours (CRAM), 3 bits per channel | VDP; docs/assets.md |
| Screen | 320×224 (H40), planes 512×512 px in level 0-0 (64×64 cells) | measured, `coi-gfx-survey` |
| Planes | A = level (foreground), B = background, window = HUD (lines 192–223 in rounds: reg 18 = $98) | measured |
| Plane construction | The level is a byte map of 16×16-px **blocks**; a block definition is four name-table words (tile, flips, palette line, priority). Plane A in VRAM is exactly those definitions: 1,024/1,024 16×16 groups equal a definition at $FF0000 | documented (docs/levels.md, "Rendering from the ROM", "Block map"); measured (`coi-gfx-survey`) |
| Level 0-0 size | Plane A map 240×16 blocks = **3,840×256 px**; plane B 512×256 px used. The 4× targets in the brief (15,360×1,024 and 2,048×1,024) are therefore right | measured (`coi-hd-export` reads widths/rows from the plane state blocks $FFFA80/$FFFAC0) |
| Reuse | Frame 3000 of 0-0: plane A 4,096 cells use 105 distinct entries / 87 distinct tile patterns; plane B 361 entries / 180 patterns. The stage has 200 distinct blocks (both planes) | measured |
| Flips | Plane A cells: 3,854 none, 116 H, 70 V, 56 HV; plane B: 3,370 / 633 / 48 / 45 | measured |
| Palette use (0-0) | Plane A lines 1 and 2; plane B line 3 only | measured |
| Priorities | 550 plane A cells have the priority bit (drawn over low-priority sprites); plane B none | measured |
| Animated tiles | Animation slots DMA new tile frames into VRAM (`AnimSlotTick` $00F0C0). In 0-0 four plane tiles change: 365–368 = VRAM $2DA0, the flower sprouts | documented (docs/levels.md); measured by watching 512 frames |
| Map animation | Map slots write block ids into the map and plane while on screen | documented (docs/levels.md) |
| Palette cycling | $00DAD2 rotates entries 54–56, $00DAFE entries 42–44 (clock tower). None changed in 512 frames of 0-0 | documented; measured |
| Parallax | Plane B follows plane A by a per-stage ratio (11 routines), a line-wave table in stages 18–20 | documented (docs/levels.md, "Plane B parallax") |
| Collision | One collision type per **block id** (`CollisionTypes` $FF1400), probed by position; independent of the art | documented (docs/levels.md, "Collision") |
| Sprites | Built each frame from object animation tables and frame mappings: pieces of 1–4 × 1–4 tiles with offsets, tile base, flips; the player's 32 tiles are streamed per frame from 72 art blocks | documented (docs/sprites.md) |
| HUD | Window plane tiles (135 distinct tile/palette pairs in 0-0) plus a few fixed sprites | measured; docs/sprites.md |
| Fonts | The HUD text (TRIES, ITEMS, digits) is ordinary window tiles; no separate font renderer was found | measured (window tiles); a separate font system is not ruled out for menus and story screens (not examined) |

## 2. What to replace as what

| Graphics | Unit | Why |
|---|---|---|
| Level terrain | **block** (16×16), or **section** for large features | Blocks are the game's own unit for the map and collision, reused heavily (200 blocks draw the whole stage), and replacements stay aligned with collision by construction. Trees, canopies, rock faces span many blocks with no repeat: sections are easier to paint convincingly |
| Backgrounds | **section** (the whole plane B: 512×256 px in 0-0) | Small, unique, drawn by painters as one picture |
| HUD | **tile** (8×8 per palette line) | Few, reused, independent of position |
| Sprites | **frame** (whole animation frame, per mapping) | Pieces are arbitrary; artists draw frames. Not implemented yet (section 6) |

Tiles are not used for the level: a 16×16 block is the smallest unit the
level is built from, and its four tiles often only make sense together.

## 3. The replacement renderer (enhanced/features/present)

* Every output pixel is assigned to one original pixel; layers, plane
  coordinates, flips and priorities come from the VDP state of the
  frame (`layers`, the faithful layer logic, tested against the faithful
  renderer). Replacement art only changes colours, so collision, object
  sizes, sprite origins, timing, physics, camera and parallax cannot change.
* Lookup order per plane pixel: section → block → tile → original.
  Blocks and tiles are found by **content hash** of their tiles (with
  flips and palette lines), so reuse anywhere maps to the same art, and an
  animated tile that has changed simply no longer matches. Sections skip
  the stage's animated tiles.
* An asset at the output scale is drawn texel for texel (no resampling).
  Other scales are sampled nearest or bilinear **inside** the asset only,
  so there is no bleeding between neighbours and no padding is needed (the
  CPU renderer does not use atlases).
* Fades: the replacement colour is multiplied per palette line and channel
  by (current palette / the palette the art was made against), so the
  game's fades still work. Palette cycling is not followed (none in 0-0).
* Wrongly sized art is never stretched: the loader reports it and the
  original is kept. Pack file paths must stay inside the pack.

## 4. Proof of concept: forest 0-0 (measured)

* `coi-hd-export` writes template packs: 200 blocks, 9 section slots
  (8 for plane A, 1 for plane B), 135 HUD tiles, with metadata, 1×
  originals, masks and guides (block grid + collision overlay).
* **Geometry check:** a template pack rendered through the replacement
  path equals the classic picture enlarged, pixel for pixel, at 2×, 3×,
  4× and 8×, as blocks and as sections, at frames 3000, 3600 and 3950
  (after scrolling and animation): parallax, level coordinates, flips,
  priorities, window and animated tiles are all placed correctly. Test:
  `present/tests/templates.rs`.
* **Collision alignment:** follows from the above: blocks are drawn
  exactly where the map (and so the collision) puts them, and sections are
  in level coordinates checked the same way.
* Scale2x art (`--style scale2x`), cut from the whole plane, renders
  seamlessly; the validator reports silhouette changes of at most 0.4%
  per asset (corners filled by the filter).
* The user's forest background (1,774×887) was rejected as a 4× section
  (needs 2,048×1,024) with a clear message; resized explicitly to
  2,048×1,024 it renders sharply under the Scale2x foreground
  (comparison: build/m8/compare_crop.png, not committed).
* The earlier full-plane foreground (2,172 px wide for a 3,840 px level,
  misaligned by about 6 px) is why the first experiment was blurry: the
  art must be 4× the level, i.e. sections of 2,048×1,024 per 512×256.

Performance (CPU reference renderer, one core, release build): 4× frame
about 55–60 ms, 8× about 210 ms, 2× about 16 ms. Pack loading 5–250 ms.
Decoded memory: 3.7 MiB for all 200 blocks at 4×, 76.5 MiB for every
section of 0-0 at 4× plus the background. A real-time path needs the GPU
(textures per block in an atlas, or sections as textures); not built yet.

## 5. Graphics modes (design; frontend wiring pending)

* **Classic:** no packs (the faithful picture).
* **Enhanced Classic:** Codex's whole-frame filter (enhanced/frontend,
  Scale2x + 2× smoothing, 4×), or a generated Scale2x pack, which keeps
  sprites separate from the planes.
* **HD Remastered:** packs in load order; anything missing falls back to
  the packs before it (put the Scale2x pack first) and then the original.
* **Hybrid:** `Options::enabled(Category)` turns categories on or off per
  frame (`coi-hd-render --only foreground,hud`), so switching at run time
  costs nothing.

## 6. Not done yet / open

* Sprite replacement (player, enemies, objects, collectibles, effects) and
  its exports with animation metadata. The faithful tools already draw
  frames (tools/assets/sprites.py, export_player.py); the replacement
  unit would be a mapping frame, keyed by its pieces' tile contents.
* Menus, story screens and title (only in-level frames were examined).
* Palette cycling under replacement art (stages with it: clock tower).
* Map-slot animation (blocks written at run time) works as blocks but not
  under sections: not examined.
* GPU renderer, atlases, streaming and frontend integration (waits for
  Codex's frontend work, AGENTS.md rule 6 ownership).
* Other stages: the exporter works from any in-level frame, but only 0-0
  was checked.
