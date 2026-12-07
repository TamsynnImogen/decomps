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
| Sprites | **frame** (whole animation frame, per mapping and tile base) | Pieces are arbitrary; artists draw frames (section 3b) |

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

## 3b. Sprite replacement

**Unit and key.** One replacement per displayed animation frame, keyed
`m{MAPPING:06X}{n|h}{BASE:04X}`: the ROM address of the frame's mapping,
`n` or `h` (the frame word's mirror bit, bit 15), and the object's tile
base (`+$04`). Mapping and base fix every piece's tile, flips, palette
line, priority and offset, so the key names exactly what the original
draws. It does not depend on the colours (fades, flashes), on which
animation shows the frame (Mickey shares frames between animations) or on
where the object is. Mickey's art is streamed per frame, but its art id is
in the mapping header, so the key covers it too. Keys are specific to this
ROM revision, like every address in the project.

*Alternatives examined:* a hash of the drawn image (the artwork kit's
provisional `s…` keys) changes with every fade step: the forest preview
held 161 captures of 35 frames. Object type plus animation id plus frame
is ambiguous (several types share tables; Mickey shows one mapping from
several animations: 219 frames, 138 distinct keys) and misses frames drawn
past the end of a list (below).

**Which objects are on screen.** At the end of a frame's logic the game
has built the sprite table in RAM; it reaches VRAM in the next VBlank. So
the picture after frame N's logic shows the objects as they were after
frame N−1's logic. Measured (`coi-sprite-check`): the objects of the
frame before explain 99.9% of the drawn sprite pixels in three forest
recordings, those of the same frame only 54–68%. `sprites::scan` reads
the object slots (player `$FFDC00`, 48 at `$FFD000`, 15 at `$FFDC40`),
skipping `+$02` bits 0 and 2 as `BuildObjectSprites` ($001AB6) does.
It does **not** bound the frame index by the animation's frame count:
the game draws the stored index as it is, and a frozen animation (`+$02`
bit 1) can hold an index past the list. Mickey's one-frame bounce
animation `$1C` sits at frame 1 and is drawn from the word after the list
(578 frames of the 0-0 test run).

**Where and in what order.** `sprites::place` predicts each object's
pieces (`docs/sprites.md` placement, as `tools/assets/sprites.py`) and
finds them in the sprite table as the VDP walks its links. That gives the
object's draw order (its frontmost piece's rank), its box on screen (the
original frame image's box) and, per pixel of the box, the priority and
palette line of the frontmost piece. Objects with no piece in the table
are not drawn.

**Drawing.** Per output pixel, sprite candidates are the replaced objects
whose box contains the pixel and, if the VDP's sprite pixel there belongs
to no replaced object, that original pixel. They are composited front to
back in the game's order (a transparent texel shows the next sprite),
and the result goes between the planes with the frontmost contributor's
priority, as on the VDP. A replaced object is drawn only on lines where
the VDP drew its pieces: the game hides sprites behind the HUD with
sprite masking (entries at x = 0), and the per-line limit applies the
same way. A frame whose key is missing but whose mirror (`n`↔`h`) exists
is drawn from the mirror flipped: every piece mirrors about the origin,
so the image is exactly the flip. Fades follow the reference palette per
palette line, as for planes.

**Evidence.** Replacing every displayed object by its own original image
at 4× must give exactly the classic picture: `coi-sprite-identity` does
this on every third snapshot of all 33 recordings (11,053 pictures,
including both boss runs, the attract mode and every stage's idle run):
0 differing pixels. With every image stored under the mirror key (the
flip path), forest_run, forest_moves and boss_0_5: 0. `present/tests/sprites.rs` does the same during real play
(the stage bot, jumps included) and checks that no drawn sprite pixel
lacks an owner.

**Fades.** The game fades by scaling each colour component by step/64
and truncating ($07C2FE), so dark colours reach black long before bright
ones. While a palette line is fading, a plane pixel is darkened by the
luminance ratio of the original colour it replaces (reference palette
against CRAM), not the line's average, so bright grass stays visible
while the trees go dark, as in the original. Outside fades the output is
unchanged.

**Same key, other art.** Mapping and base do not pin down the tiles'
contents when art is loaded per scene: the title-screen Mickey (type $30,
`m04F422n8090`) has the key of a frame captured in the attract scene with
other art in VRAM, and the preview's texture drew scrambled tiles there.
Sprite entries may carry the `silhouette` of the original they were made
from; the renderer compares it with the frame's silhouette in VRAM now
(colour-independent, so fades still match) and draws the fallback when
they differ (`OtherArt`).

**Not covered.** A replacement is drawn inside the original frame's box
only (its own alpha decides inside it); a sprite cut mid-line by the
320-dots-per-line limit is drawn whole; sprites from the sprite table
that no object slot accounts for stay original (none in the 0-0 run).

**Fallback.** `Options::fallback`: where no replaced art is visible in an
output pixel, the original enlarged (Original) or the Enhanced picture's
pixel (Enhanced: Codex's coi-enhanced filter, copied to `enhance.rs` and
computed only for the pixels that need it). The renderer only reads the
machine, so gameplay cannot depend on the mode: the RAM digest of the
whole 0-0 run is identical in Classic, Enhanced, HD and Hybrid.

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

Performance (first version, one core): 4× frame about 55–60 ms. The
renderer now splits rows over threads, composes front to back (stopping
at the first opaque layer), skips block and tile lookups under sections
and avoids libm calls in the inner loop: one core 37 ms, 16 threads
5–7 ms for a forest frame at 4× (see section 7). Decoded memory: 3.7 MiB
for all 200 blocks at 4×, 76.5 MiB for every section of 0-0 at 4× plus
the background. A GPU path (sections and frames as textures) would free
the CPU; not built (section 6).

## 5. Graphics modes (`coi-hd-play --mode`; coi-enhanced wiring pending)

* **Classic:** no packs (the faithful picture).
* **Enhanced:** Codex's whole-frame filter (Scale2x + 2× smoothing, 4×).
* **HD Remastered:** packs in load order; anything missing falls back to
  the packs before it and then to the Original or Enhanced picture
  (`--fallback original|enhanced`).
* **Hybrid:** `--off CATEGORY,…` draws those categories from the fallback
  instead of the packs: foreground, background, player, enemies, objects
  (environmental sprites, platforms), collectibles, effects, hud.
  Categories are per asset in the pack (sprite categories from
  `data/object_categories.json` when a pack is built), checked per frame,
  so switching at run time costs nothing.

## 6. Not done yet / open

* The artwork kit's sprite exports (coi-hd-kit) still use image-hash keys
  and miss frames drawn past an animation's list (Mickey's bounce pose):
  re-export with frame keys from play coverage (`coi-hd-play --missing`).
* Menus, story screens and title (only in-level frames were examined).
* Palette cycling under replacement art (stages with it: clock tower).
* Map-slot animation (blocks written at run time) works as blocks but not
  under sections: not examined.
* GPU renderer, atlases, streaming and integration into coi-enhanced
  (Codex's frontend, AGENTS.md rule 6 ownership). `coi-hd-play` is the
  stand-alone test player until then.
* Other stages: the exporter works from any in-level frame, but only 0-0
  was checked.

## 7. Stage 0-0 HD test (environment v0.2, sprite and HUD previews)

Packs: *Enchanted Forest HD – stage 0-0 environment* v0.2 (8 plane-A
sections and the whole plane B), the forest sprite preview (converted by
`tools/sprite_pack_from_preview.py`: 173 frame keys, 138 of them Mickey's;
126 fade captures and 81 identical duplicates left out), the HUD preview
(135 tiles). All three load together without merging (`--pack` three
times), or as one pack made by `tools/merge_packs.py` (same picture, byte
for byte). Load problems: none. Validator: environment and HUD 0 findings
against the 0-0 templates; sprites 0 findings (`coi-hd-validate PACK
--sprites ROM`).

Run: `coi-hd-play --bot stage00` plays 0-0 from power-on with pad input
only to the round exit (frames 2270–4942), deterministic.

* **Gameplay:** RAM digest identical in Classic, Enhanced, HD (both
  fallbacks), Hybrid, headless and in a real-time window.
* **Coverage:** plane samples 99.7% from the packs (sections 89.2%, HUD
  tiles 10.6%); 48 of 57 sprite frames shown are replaced, 1 is invisible
  (the round-exit doorway draws a blank tile), 8 are missing: Mickey's
  bounce pose (above) and the 7 frames of the hit-stars effect (type $03).
  Still original: the 12 animation states of the sprout tiles (VRAM
  365–368, never under sections) and score digits 1, 2, 4–9 (the HUD pack
  was made while the score showed only 0). Exported with
  `coi-hd-play --missing` for further painting.
* **Placement:** section joins, background wrap, ground line, platform
  edges and HUD were checked in close-ups: no seams from the renderer.
  The v0.2 art itself repeats mirrored samples, visible as symmetric
  patterns in rock faces and parts of the canopy, and keeps the original's
  dithered transparency along the grass edge (a row of see-through dots).
* **Performance** (Ryzen 7 260, 16 threads, 4×): render 7.3 ms average,
  11.1 ms p99, 1% low 80 fps; in a vsync window the presented rate is the
  game's 58.8–59.9 fps (the only drops are the game's own loading pauses,
  equally in Classic), CPU about 3.5 cores, GPU about 8% busy. 317 PNG
  files (87.5 MiB) decoded once at load in 0.25–0.45 s, none during play;
  peak RSS 111 MiB headless. With 4 threads the 1% low drops to 58 fps.
