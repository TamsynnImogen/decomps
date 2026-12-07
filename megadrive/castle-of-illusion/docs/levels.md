# Levels, rounds, maps and collision (partial)

## Structure — strong

The game has **6 levels** (`CurrentLevel`, `$FFFF44`) divided into
**rounds** (`CurrentRound`, `$FFFF46`): 6, 4, 4, 10, 4 and 1 rounds.
The same counts appear in three independent tables, which is the main
evidence for the structure:

* `ArtLists` (`$003D1C`): tile sets per round (6 groups);
* `RoundHeaders` (`$00E8F2`): round headers;
* the six round tables at `$00DC92`–`$00DCCA` used at `$00DC7E`.

Observed: level 0 = forest (a new game starts at 0/0), level 1 = toy
level, level 4 = clock-tower level (from the attract demos). "Round"
here means an area slot of a level; boss rooms and repeated entries are
likely among them (level 0's list uses the same header twice).

## Stages — strong

`Stage` (`$FFFF42`, 0–27) is the progression index. `SetLevelRoundFromStage`
(`$009FF0`) sets `CurrentLevel`/`CurrentRound` from the byte tables
`StageLevel` (`$00A008`) and `StageRound` (`$00A024`):

| Stages | Level | Rounds |
|---|---|---|
| 0–4 | 0 | 0, 1, 2, 3, 5 (slot 4 shares round 2's setup and is not used by any stage) |
| 5–8 | 1 | 0–3 |
| 9–12 | 2 | 0–3 |
| 13–22 | 3 | 0–9 |
| 23–26 | 4 | 0–3 |
| 27 | 5 | 0 |

The attract demos play stages 2, 6 and 25 (`DemoStages`, `$00994E`) =
(0,2), (1,1), (4,2): **confirmed**, those are the rounds the emulator shows.
`NextStage` (`$0098BE`) gives the following stage; it is not sequential
(forest 0 → 2 → 3 → 1 → 4; level 3 branches), consistent with rounds
being areas rather than an ordered list (tentative).

## Loading a stage — strong

`LevelStart` (`$0095D2`) runs, in order: common indexed art
(`$211F22`, and `$132B` except on one Practice-mode path), the base palette
`$068D04`, `SetLevelRoundFromStage`, the stage's art (`StageArt`
`$0099EE` → `LoadIndexedArt` `$00A78E`), `LoadArtList` (sprite tiles from
VRAM `$7800`), `LoadStagePalette` (`$00CF7C`, table `$069004`), the round
setup routine (`$00DC2A` → per-level tables `$00DC92`…), then
`LoadRoundHeader`. Round setup routines call `LoadMapsByIndex` (block
definitions, block maps), `LoadIndexedArt` (background tiles),
`LoadPalette` and `LoadIndexedRamArt` (`$00E4AE`), and some patch the loaded
data afterwards (priority bits over definitions at `$00DEF6`, map bytes at
`$00DEB2`, `$FF5000` bytes at `$00DD20`).

## Rendering from the ROM — confirmed (forest 0-0 and demo rounds 0-2, 1-1, 4-2)

`tools/assets/render_round.py LEVEL ROUND [--plane a|b]` (or `--all`)
renders a whole plane: block map → 16×16 block definitions (`$FF0000`
plane A, `$FF0800` plane B; four VDP name-table words each) → 8×8 tiles →
palette. Plane fields come from the round header: map pointer at +22/+38,
rows at +26/+42, width at +28/+44.

How the state is built (`build_state`):

1. The level-start loads (common and stage art, ArtList, base and stage
   palettes) are replayed statically.
2. The round's setup routine, `LoadRoundHeader`, one tick of the animation
   slots (`$00F0C0`) and the DMA queue flush (`$00F1F0`) are **executed**
   on the Unicorn 68000 (`routine_runner.py`) with a minimal VDP model
   (ports, auto-increment, 68k→VRAM DMA, fill, copy; registers seeded from
   the boot table `$00ACC6`). This picks up every patch the setup code
   makes, which the older static replay (`execute=False`) missed.
3. Map slots are drawn regardless of the camera (see below).

`test_round_render_matches_emulator` compares both planes of forest 0-0
and the three attract-demo rounds with the game's own RAM, VRAM and
palette 80 frames in: **pixel-identical**. Only run-time animation is
taken from the emulator: tiles in the animation slots or that change
within 64 frames, the palette-cycled entries (ours must be a rotation of
the game's) and map-slot cells (both values must be frames of that slot).
Every other map byte and palette entry must match exactly.

The clock-tower palette difference reported earlier came from comparing
during the ~70-frame fade-in, not from the data; it is gone.

## Run-time animation — confirmed

* **Animation slots** (`AnimSlots`, `$FFFF9400`, 32 × 32 bytes), set up
  by `SetupAnimSlots` (`$00F472`) from per-round records and run every
  frame by `AnimSlotTick` (`$00F0C0`). Each slot has a frame list, a
  delay and a frame table. Tile slots (flag bit 0 clear) queue a DMA of
  the current frame's tiles to consecutive VRAM from `$FFFF9806`. Map
  slots (bit 0 set) write w×h block ids into the level map and the plane
  (`$00F224`), but only while their area is on screen (`$00F32E`: within
  20 blocks of `CameraX`/16 and 14 blocks of the V-scroll). Until then the
  map in RAM holds the ROM's value (often 0). Examples: the forest flower
  sprouts (tile slot, VRAM `$2DA0`); the dark red blocks in toy level
  1-1 (map slots, blocks `$9F`–`$A6`).
* **Palette cycling:** `$00DAD2` rotates entries 54–56 every 16 frames;
  `$00DAFE` rotates entries 42–44 every `$FFFF9873`+1 frames (the clock
  tower).
* The DMA queue (`$FFFF982E`, terminated by `$FFFFFFFF`) is sent by
  `$00F1F0` in VBlank.

## Round header — strong (layout), tentative (some fields)

`LoadRoundHeader` (`$00E896`) reads
`RoundHeaders[level][round]` → header:

| Offset | Size | Use | Confidence |
|---|---|---|---|
| +0 | word | → `$FFFF9808`: index into the 13-entry routine table `$00F6FE` (per-round scrolling/raster behaviour) | strong (max value 12 = table size) |
| +2 | word | → `$FFFF9802`: index into the 12-entry routine table `$00FB20` | strong (max 11) |
| +4 | word | collision table number for `LoadCollisionTypes` | strong |
| +6 | long | → `CameraDeadZone` `$FFFF9820`: X high, X low edge (forest `$00C0`, `$0080`) | confirmed (see Camera) |
| +10 | long | → `$FFFF9824`: Y high, Y low edge (forest `$0090`, `$0038`) | confirmed |
| +14 | 16 bytes | plane A: +8 long map pointer, +12 rows, +14 width (blocks); first 8 bytes: start Y (word, +2 unused here), start X long (bit 31: also the minimum X), copied by `InitScrollPlane` (`$00EEAC`) | strong (map/size used by the renderer, matches RAM) |
| +30 | 16 bytes | plane B, same layout | strong |

## Camera — confirmed

Plane A's state block at `$FFFA80`: +0 Y (`PlaneA_VScroll`), +4 X
(`CameraX`), +8 map pointer, +`$C` rows, +`$E` width, +`$1C`/+`$1E` this
frame's Y/X step, +`$20`/`$22`/`$24`/`$26` min Y, min X, max Y, max X.
Plane B has the same layout at `$FFFAC0`.

* `InitScrollPlane` (`$00EEAC`) sets the clamps from the header: min 0
  (min X = start X when the start long has bit 31 set), max Y =
  rows×16 − 224, max X = width×16 − 320.
* `CameraDeadZoneStep` (`$00F762`): the player's screen position past an
  edge of the window `CameraDeadZone` is the step; inside it the step is
  0. No speed limit: the camera keeps the player exactly on the edge.
* `ScrollPlaneApply` (`$00F872`): position += step, clamped; then queues
  the newly exposed blocks when a 16-pixel boundary is crossed.

Reference model `tools/reference/camera.py`: predicts the camera exactly
on every frame of 1,200-frame runs (walking both ways, jumping) in stages
0, 1, 5, 9 and 13 (6,000 frames); integration test
`test_camera_follows_dead_zone_model`. Rounds with their own scroll
routine (auto-scroll, the raster scene) are not modelled.

### Plane B parallax — confirmed

Header +2 → `ParallaxRoutine` (`$FFFF9802`) selects a routine in
`$00FB20` that sets plane B's step to *target − current* (A = plane A):

| Routine | X target | Y target | Stages (emulator) |
|---|---|---|---|
| 0 | — | — | 11 |
| 1 | A/2 | 7A/8 | 0, 1, 2, 4, 6, 8 |
| 2, 8 | A/2 | A/2 | 3; 10, 12 |
| 3 | A/2 | A/11 | 5 |
| 4 | A/2 | — | 7 |
| 5 | A | A | 13–17 |
| 6 | 7A/8 | A | 23, 24 |
| 7 | A/2 | 2A/3 | 9 |
| 9 | A | A, plus a line-wave table (`$00FBEA`) | 18–20 |
| 10 | 5A/4 | A | 21, 22 |
| 11 | A/4 | 2A/5 | 25, 26 |

Halving is `asr.w`, the thirds/fifths/elevenths `divu.w`. Then
`ScrollPlaneApply` clamps plane B to its own bounds, unless bit 0 of the
byte `$FFFF9800` is set (`$00F7B4`), when the steps are added unclamped
(stage 9). Checked frame by frame in all 27 stages (600 frames each,
walking both ways and jumping): exact on every frame without screen shake
in 26 stages; stage 11's plane B is moved by its `$FF9808` routine (`$00F6FE`
entry 11, not analysed). Integration test `test_plane_b_parallax_model`;
Rust port `coi_gameplay::camera` (tested against recorded frames), used by
the native viewer.

## Block map — confirmed

Levels are grids of 16×16-pixel blocks, one byte per block.
`LevelMapPtr` (`$FFFA88`) points at the map in RAM, `LevelMapWidth`
(`$FFFA8E`) gives blocks per row. In the forest (0/0) the map is at
`$FF2000`, 240 × 16 blocks (3,840 × 256 pixels), and is **Nemesis**
block `$022D0E` (entry 9 of the map table used by `LoadMapsByIndex`):
its decompressed bytes equal RAM `$FF2000`–`$FF2EFF` in a real run.

## Collision — confirmed (types 1, 2, 4–10, 13, 14), strong (11, 12, 15), unused (3, 16, 17)

`GetCollisionType` (`$009454`): position + offset → block →
`CollisionTypes[block]` (`$FF1400`, 256 bytes). The type tables live in
Enigma block `$00EF28` (map-table entry 68), decompressed to `$FFA000`:
a word offset index, then 256-byte tables; `LoadCollisionTypes` copies the
round's table.

`PlayerMoveAndCollide` (`$00BCB0`) moves the player and probes the map
(positions relative to the feet, x is the centre):

1. y += vy; floor probes at the centre (`ProbeFloorCentre`, handles
   slopes), x−8, x+8, and x±4 in standing states; each probe that finds
   ground sets its bit in `FloorContact` (`$FFF410`).
2. Head probes at y−32, x±8 (`ProbeCeiling`).
3. x += vx; wall probes at y−2, −16, −32 on each side (`ProbeWallLeft`,
   `ProbeWallRight`).

Each probe dispatches the type through its own 18-entry table, all sharing
the `jmp` at `$00BEDE` (floor `$00BEE2`, ceiling `$00BFA6`, left wall
`$00C064`, right wall `$00C0C6`):

| Type | Floor | Ceiling | Walls | Meaning | Evidence |
|---|---|---|---|---|---|
| 0 | — | — | — | empty | |
| 1, 8 | land: y snapped to the block top, vy = 0 | head bump (sound `$A7`) | solid | solid; 8 is breakable: a thrown item (`$02`) hitting it creates `$05` (table `$00CCF6`, `$00CD1A`) | emulator (1; 8 lands like 1, toy round 1-0); code (breaking) |
| 2 | land only when falling and the feet were above the block last frame | — | — | jump-through platform | emulator: lands from above, the forest demo jumps up through it |
| 3 | land at mid-block when the feet are in the lower half | head bump | solid in the upper half | half-height block | code only; no round's map contains it (export_levels.py) |
| 4 / 5 | slide: x kept on the 45° diagonal, vy held at `$38000`, state `$1E`/`$1D`, `SlopeContact` 1/2 | — | right (4) / left (5) wall solid unless sliding or airborne | slide slope, down-left / down-right | emulator (5; 4: state `$1E`, the single type-4 block of round 2-0) |
| 6 | `PitContact` → `LoseLifeNow`: POWER 0, TRIES −1, state `$21`/`$22`, sound `$A6` | — | — | instant death (pit) | emulator |
| 7 | — | kills if the block at y−40 is type 7 as well | vx/2, vy/4 | sinking: the player sinks in slowly (about 0.05 px/frame after 90 frames, 12 px deep) and dies when it closes over his head | emulator (toy round 1-1, its 168 blocks; the old static reconstruction had missed them) |
| 9–12 | — | 9: splash object `$93`, sound `$B0` (rounds 0–3) | — | water; the only passable types while swimming. 11 and 12 are currents: while swimming (`$00BBF0`) type 12 adds `$600` to vx every frame and keeps vx ≥ −0.75 px/frame, type 11 the mirror (pushes left); bubbles/splashes `$93` drift 1.5 px/frame with them (`$00163E`) | emulator: state `$27` in types 9 and 10; code (currents, rounds 2-0 and 4-1) |
| 13 | — | kills (death flag `$FFDC31` bit 2) | — | deadly at head height | emulator: state `$1F`, TRIES −1 (clock tower 4/0) |
| 14 | `DamagePlayer` (POWER −1, 91 invincible frames, sound `$A3`), then vy = −7 px/frame | — | — | damaging floor (spikes) | emulator (stage 21) |
| 15 | — | — | — | nothing for the player; objects probing with `sub_003F8C` treat any non-zero type as solid, so 15 is a barrier only objects feel | code; it stands in single vertical columns (3 blocks) in castle rounds 3-0 to 3-4. Not yet observed in play |
| 16, 17 | — | — | — | no effect; no round's map contains them | export_levels.py |

Swimming (player states `$27`/`$28` → `$00B292` → `PlayerSwimMove`
`$00B9FE`) uses different probes (`$00BB7E`): fall capped at `$14000`
(1.25 px/frame), and every type except 9–12 blocks, including 0. That is
why those probes looked inverted when read alone.

Health: `PlayerPower` (`$FFF322`, 3 at the start of a Normal game) and
`PlayerTries` (`$FFF324`, 3); `InvincibilityTimer` (`$FFF446`).

`tests/integration/test_emulator_frames.py::test_collision_types` starts
real games at stages 2 and 21, drops the player onto blocks of types 6, 2,
5 and 14, and checks the outcomes above.

## Next

* Types 15–17 and 7: find who uses them (objects may write map blocks).
* Wading out of water, splash and type 10–12 differences.
* Only four rounds are compared with the game; others are rendered by the
  same path but not checked (strong).
