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

## Rendering from the ROM — confirmed (forest), strong (others)

`tools/assets/render_round.py LEVEL ROUND [--plane a|b]` (or `--all`)
replays the loads above statically (without the patches) and renders a
whole plane: block map → 16×16 block definitions (`$FF0000` plane A,
`$FF0800` plane B; four VDP name-table words each) → 8×8 tiles → palette.
Plane fields come from the round header: map pointer at +22/+38, rows at
+26/+42, width at +28/+44.

* Forest 0/0 plane A: **pixel-identical** to the same renderer fed the
  emulator's RAM, VRAM and palette buffer, apart from animated tiles
  (the flower sprouts at VRAM `$2DA0`); the whole 64-colour palette
  matches (integration test).
* Attract demos compared the same way: 0/2 plane A identical; 1/1 plane B
  identical; the remaining differences (1–2% of pixels in 1/1 A and 4/2)
  are animated tiles (VRAM `$4DA0`–`$5680` changes every few frames) and
  block definitions patched by setup code. The clock tower (4/2) palette
  still differs from ours in lines 1–2: not yet explained.

## Round header — strong (layout), tentative (some fields)

`LoadRoundHeader` (`$00E896`) reads
`RoundHeaders[level][round]` → header:

| Offset | Size | Use | Confidence |
|---|---|---|---|
| +0 | word | → `$FFFF9808`: index into the 13-entry routine table `$00F6FE` (per-round scrolling/raster behaviour) | strong (max value 12 = table size) |
| +2 | word | → `$FFFF9802`: index into the 12-entry routine table `$00FB20` | strong (max 11) |
| +4 | word | collision table number for `LoadCollisionTypes` | strong |
| +6 | long | → `$FFFF9820` (e.g. `$00C00080`): possibly camera dead-zone X bounds | tentative |
| +10 | long | → `$FFFF9824` (e.g. `$00900038`): possibly dead-zone Y bounds | tentative |
| +14 | 16 bytes | plane A: +8 long map pointer, +12 rows, +14 width (blocks); first 8 bytes read by `$00EEAC` (scroll setup, not decoded) | strong (map/size used by the renderer, matches RAM) |
| +30 | 16 bytes | plane B, same layout | strong |

## Block map — confirmed

Levels are grids of 16×16-pixel blocks, one byte per block.
`LevelMapPtr` (`$FFFA88`) points at the map in RAM, `LevelMapWidth`
(`$FFFA8E`) gives blocks per row. In the forest (0/0) the map is at
`$FF2000`, 240 × 16 blocks (3,840 × 256 pixels), and is **Nemesis**
block `$022D0E` (entry 9 of the map table used by `LoadMapsByIndex`):
its decompressed bytes equal RAM `$FF2000`–`$FF2EFF` in a real run.

## Collision — strong

`GetCollisionType` (`$009454`): position + offset → block →
`CollisionTypes[block]` (`$FF1400`, 256 bytes). The type tables live in
Enigma block `$00EF28` (map-table entry 68), decompressed to `$FFA000`:
a word offset index, then 256-byte tables; `LoadCollisionTypes` copies the
round's table. Observed forest values: 0 = air, 1 = solid; 2, 4, 5, 6
also occur (meanings not yet tested).

Floor probing (`$00BED0`) dispatches on the type through the 18-entry table
at `$00BEE2`: types 0, 7, 9–13, 15–17 do nothing; 1/8, 2, 3, 4, 5, 6 and
14 have handlers (slopes and special floors are the likely meanings; not
yet confirmed).

One movement mode (`$00B9FE`: slow fall capped at `$14000`, then probes at
`$00BB7E`) treats types 9–12 as passable for ceiling/wall checks and
everything else as solid; which player state uses it is not yet known.

## Next

* Walk through each type's floor handler and confirm in the emulator
  (stand the player on blocks of each type).
* Replay the setup routines' data patches (or run them in Unicorn) so
  every round renders exactly; the animated-tile scripts (`$00F472`,
  `$FFFF9806`).
* Explain the clock-tower palette difference (palette cycling?).
