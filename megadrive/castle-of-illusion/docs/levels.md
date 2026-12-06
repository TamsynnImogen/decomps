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
| +14… | | vertical scroll setup for planes A and B (`$00EEAC`) | unknown |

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
* Map table entries for every round (which map, which layout), then a
  renderer: blocks → 16×16 metatiles → 8×8 tiles, compared against
  emulator screenshots.
