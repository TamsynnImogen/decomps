# Object system (partial)

## Slots and the per-frame run — strong

`$0018AE` (part of the per-frame update) resets two display queues, then:

1. `RunObjectSlots` over the 48 slots at `$FFD000` (`$40` bytes each).
2. `PlayerObject` at `$FFDC00` (confirmed in the emulator, docs/player.md),
   run with the display queue pointer temporarily set to `$E880` so it
   always occupies a fixed queue position.
3. `RunObjectSlots` over the 15 slots at `$FFDC40`.

`RunObjectSlots` (`$0018EC`) skips slots whose type word is 0 and calls
`RunObjectByType` (`$001904`) with `a0` = slot.

`RunObjectByType`:
* type < `$C8`: handler = `TypeHandlerTableW[type]` (word addresses at
  `$001D40`);
* type ≥ `$C8`: handler = `TypeHandlerTableL[type-$C8]` (long addresses at
  `$001ED0`, 38 entries);
* `jsr` handler; afterwards, if the slot is still live, flags at `+2`
  decide display: bit 0 → `$001C94` (release/despawn path), bit 2 → not
  displayed, bit 7 → flagged queue (`$FFE800`), else normal queue.

Type ids `$5C`, `$5E` and `$63` have table entries that are not code;
they are presumably unused. Entry 0 of `TypeHandlerTableW` doubles as the
`bra.s` ending the code just before the table (id 0 is never dispatched).

## Slot fields

| Offset | Size | Meaning | Confidence |
|---|---|---|---|
| `+$00` | word | type id (0 = free) | confirmed |
| `+$02` | byte | flags: bit 0 despawn path, bit 2 hidden, bit 5/6 seen in `$001C94`, bit 7 queue select | strong |
| `+$03` | byte | state index used by `ObjDispatchState*` | confirmed |
| `+$06` | long | animation table pointer | strong |
| `+$0A` | byte | animation id (even byte offset into the table) | strong |
| `+$0B` | byte | animation frame/timer, reset by `ObjSetAnim` | strong |
| `+$0C/+$0D` | byte | first bytes of the current animation entry | tentative |
| `+$10` | long | X position, 16.16 fixed point | confirmed (player, emulator) |
| `+$14` | long | Y position, 16.16 | confirmed (player, emulator) |
| `+$18` | long | X velocity, 16.16 | confirmed (player, emulator) |
| `+$1C` | long | Y velocity, 16.16 | confirmed (player, emulator) |
| `+$24` | word | RAM address (low word) of the spawn record's "spawned" byte; 0 for start objects | confirmed (emulator) |
| `+$29` | byte | spawn parameter from the placement record | confirmed |
| `+$30` | byte | art frame for dynamic loading (player slot) | strong |

## Helpers

| Address | Name | Behaviour | Confidence |
|---|---|---|---|
| `$001C74` | `ObjDispatchStateAbs` | jump to word address `a1[(3,a0)]` | confirmed |
| `$001C84` | `ObjDispatchStateRel` | jump to `a1 + a1[(3,a0)]` | confirmed |
| `$001CD2` | `ObjApplyVelocity` | position += velocity (both axes) | confirmed |
| `$001CE4` | `ObjNextStateSetAnim` | state++ then `ObjSetAnim` | strong |
| `$001CE8` | `ObjSetAnim` | select animation d0 | strong |

122 call sites use the dispatch helpers; the analyser recognises them
(`[[dispatch_helper]]` in `symbols.toml`), which is how most object
handler code is currently reached.

## Placement — confirmed

`LoadRoundObjects` (`$06D6B4`, from `LevelStart`) prepares two kinds of
objects for `[CurrentLevel][CurrentRound]`:

* **Start objects** (`StartObjects`, `$06D80E`): a count byte (n−1), then
  7-byte records `flags, type, param, y.w, x.w`, spawned immediately.
* **Spawn list** (`SpawnLists`, `$06D78E`): a word (bit 15 set = Nemesis
  data follows, otherwise 1,280 raw bytes) unpacked to `SpawnListRam`
  (`$FFCA00`):

  | Offset | Content |
  |---|---|
  | +0 | word `T`: offset of the group pointer table |
  | +2, +3 | columns, rows of 128×128-pixel cells |
  | +4 | one group number per cell, row by row (0 = none) |
  | `T` + 2(g−1) | word offset from `T` to group g: count byte (n−1), n records of 9 bytes `flags, type, param, spawned, cond, y.w, x.w` |

  `UpdateSpawns` (`$06D52A`) runs when the camera crosses a 128-pixel
  boundary and calls `SpawnCellGroup` (`$06D612`) for the cells coming
  into range; a record is spawned once (bit 0 of its `spawned` byte), and
  the object's `+$24` points at that byte. Groups may list objects up to a
  cell away from their own cell (they appear early).

Record flags: bit 0/1/2 set = absent on Normal/Hard/Practice; bit 5 = only
when `cond` ≠ 0; bit 7 → slots from `$FFD000`, bit 6 → `$FFDD80`, neither →
`$FFD400`. Many enemies come in pairs: a Normal/Practice record (flags
`$22`) and a Hard-only one (`$25`) with another parameter.

**Original data bug:** forest 0/0's start list has a count of 6 but 5
records; the sixth is read from the start of 0/1's list (flags `$01`). On
Hard and Practice it spawns a type 4 object at x = `$B009` (far outside the
map); on Normal it is filtered out. Confirmed in the emulator.

`tools/assets/spawns.py` parses both tables for any round (JSON; `--overlay`
draws markers on the round render). Evidence:
`tests/integration/test_emulator_frames.py::test_object_placement`
(RAM list = decoder output, start objects, every object spawned while
walking through the forest, the Hard-mode extra object).

## Every object type

The handler tables have 256 ids. Ids `$00`, `$5C`, `$5E` and `$63` are
not code (see above). 21 ids point at a bare `rts` (`$001F68`): `$31 $4B
$66–$69 $88–$8B $99–$9F $A4 $C0 $C1 $E5`. That leaves **213 real types**,
all listed below.

### How they were found

* **Static graph** (`analysis`): every `move.w #id` into a slot type word,
  absolute or through `a1` after the allocator `sub_00A5C0`, gives "created
  by". Every placement record (start lists and spawn lists for each
  level-round, `spawns.py`) gives "placed".
* **Scene scripts** (confirmed, static read of `$00A254`/`$00A276`):
  `SceneScripts` (`$068620`) has 4 entries of 6 bytes: record count, a
  byte, and a pointer to records of 3 words `type, delay, param`.
  `$00A276` creates one object per record when `VBlankTimer` reaches 0,
  then loads the record's delay into the timer. Types `$1F`, `$20` and `$28`
  go into the fixed slots `$FFD1C0`, `$FFD200` and `$FFD240`. Type `$76`
  goes into `$FFD000`. All other types go into an allocated slot. Script 0
  (31 records) is the title intro (state `$06`). Script 1 (39) is the
  ending (state `$16`). Script 2 (7) is the opening castle scene (state
  `$2A`). Script 3 (8) is the witch-defeated scene (state `$2E`). This is
  where most of the `$11`–`$30`, `$6E`–`$81` and `$A0`–`$BD` objects come
  from.
* **Census** (`tools/trace_analyser/object_census.py`, emulator): the game
  is played through every stage. Each stage starts at a fresh boot, the
  player is teleported through its placements, and the boss rounds are
  fought. Separate runs cover the attract sequence, the ending, game over
  and the between-level screens. For each live slot the census records
  the stages, velocities, lifetime, what was alive when the object
  appeared, and its sprite, drawn from the live sprite table and VRAM.
  `tools/trace_analyser/object_sheet.py` puts the sprites on labelled
  contact sheets; the names below were read from those sheets. The census
  output is under `build/` (never committed: it contains game art).
* **Forced spawns**: for each type never seen, the type word was written
  into a free slot next to the player in 7 different stages, and the slot
  was followed for 240 frames.

Coverage: 197 of 213 types were seen in play or scenes. The other 16
have no creator; they are listed under [Not seen in play](#not-seen-in-play).

### Confidence used in the table

* **confirmed**: established end to end (code and emulator).
* **strong**: the census sprite shows the object unambiguously, or the
  handler is shared with a named type.
* **tentative**: the name is a judgement from a small or unclear sprite or
  from behaviour.
* **unknown**: no sprite and no behaviour that identifies it. Most of
  these are invisible scene-script objects, which probably drive palette,
  music or text.

"Where" columns:

* *placed* lists the level-rounds with placement records.
* *play* lists the level-rounds where the census saw the object.
* *seen* lists the other runs it appeared in.
* *script* names the scene scripts that create it.

| Type | Handler | Object | Where | Created by | Confidence |
|---|---|---|---|---|---|
| `$01` | `$00AEA2` | the player (Mickey) | seen: between levels, boss runs | fixed slot, level start | confirmed |
| `$02` | `$00CCC2` | thrown item (apple, marble, fireball: the art follows the level) | seen: attract, between levels, boss runs, ending run; play: 0-0 0-1 0-2 0-3 0-5 1-0 1-1 1-2 … | `$01`, `$00CC54` (player code) | strong |
| `$03` | `$0004FA` | hit stars / score sparkle | seen: attract, between levels, boss runs; play: 0-0 0-1 0-2 0-3 0-5 1-0 1-1 1-2 … | `$000516` | strong |
| `$04` | `$000536` | checked toy block | placed 0-0 1-1; seen: attract, ending run; play: 1-1 | — | strong |
| `$05` | `$0005C4` | block breaking (collision type 8 hit by a thrown item; lives ~13 frames) | seen: attract; play: 1-0 1-1 1-2 | thrown item `$02` at `$00CD4E` | strong |
| `$06` | `$0005F8` | spring | placed 1-1; seen: attract, ending run; play: 1-1 | — | strong |
| `$07` | `$000664` | doorway (round exit) | placed 0-0 0-1 0-2 0-3 1-0 1-1 …; seen: attract, between levels, ending run, game over; play: 0-0 0-1 0-2 0-3 1-0 1-1 1-2 2-0 … | — | tentative |
| `$08` | `$00076A` | up/down arrow block | placed 1-2; play: 1-2 | — | tentative |
| `$09` | `$000806` | key | placed 1-0; seen: between levels; play: 1-0 | — | strong |
| `$0A` | `$000854` | no sprite captured; moves (0-3) | placed 0-3; play: 0-2 0-3 | — | unknown |
| `$0B` | `$000A70` | hanging vine / rope | placed 0-0 0-2 3-1 3-2 3-3 3-4; seen: ending run, game over; play: 0-0 0-2 3-1 3-2 3-3 3-4 3-5 3-6 … | — | strong |
| `$0C` | `$000B56` | pickup item; its form depends on the parameter (apple, candle seen) | placed 0-0 0-1 0-2 0-3 1-0 1-1 …; seen: attract, between levels, boss runs, ending run; play: 0-0 0-1 0-2 0-3 1-0 1-1 1-2 2-0 … | — | strong |
| `$0D` | `$000CBE` | gear wheel; can fall | placed 2-0 3-0 3-1 3-2 3-3 3-4 …; seen: between levels; play: 2-0 3-0 3-1 3-2 3-3 3-4 3-8 4-0 … | — | strong |
| `$0E` | `$000DAC` | water fountain | placed 2-0; seen: between levels; play: 2-0 | — | strong |
| `$0F` | `$000E1E` | companion of the fountain, no sprite | placed 2-0; seen: between levels; play: 2-0 | — | unknown |
| `$10` | `$000E4C` | no sprite captured (3-8, 3-9) | placed 3-8 3-9; seen: between levels, boss runs; play: 3-0 3-8 3-9 | — | unknown |
| `$11` | `$006D28` | scene object, no sprite | script: ending, opening castle scene, title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$12` | `$006D72` | scene object, no sprite | script: ending, title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$13` | `$007026` | scene object, no sprite | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$14` | `$007066` | scene object, no sprite | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$15` | `$0071B0` | scene object (sprites captured blank) | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$16` | `$006DBC` | scene object, no sprite | script: ending, opening castle scene, title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$17` | `$006E06` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$18` | `$006F3E` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$19` | `$006E56` | intro-range handler; no creator found | only when forced | — | unknown |
| `$1A` | `$006EB0` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$1B` | `$0068E6` | Mickey (intro) | script: title intro; seen: attract | scene script (`$00A276`) | strong |
| `$1C` | `$006AFA` | Minnie (intro) | script: title intro; seen: attract | scene script (`$00A276`) | strong |
| `$1D` | `$006FA6` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$1E` | `$006BF0` | witch on a broom (intro) | script: title intro; seen: attract | scene script (`$00A276`) | strong |
| `$1F` | `$0072B6` | scene object in fixed slot `$FFD1C0`, slides left | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$20` | `$00734C` | scene object in fixed slot `$FFD200`, slides right | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$21` | `$0071FA` | scene object, no sprite | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | unknown |
| `$22` | `$006EF6` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$23` | `$0070C8` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$24` | `$007108` | scene object, no sprite | script: title intro; placed 1-0; seen: attract | scene script (`$00A276`) | unknown |
| `$25` | `$006886` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$26` | `$00674A` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$27` | `$00716A` | intro-range handler; no creator found | only when forced | — | unknown |
| `$28` | `$0066C6` | scrolling ground strip (intro); fixed slot `$FFD240` | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | strong |
| `$29` | `$006642` | scrolling bushes (intro) | script: title intro; seen: attract, ending run, game over | scene script (`$00A276`) | strong |
| `$2A` | `$0064FC` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$2B` | `$006314` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$2C` | `$006544` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$2D` | `$0065E0` | tree trunk (intro and ending) | seen: attract, ending run | `$2C`, `$7D` | strong |
| `$2E` | `$00626E` | scene object, no sprite | script: title intro; seen: attract | scene script (`$00A276`) | unknown |
| `$2F` | `$0061DC` | Mickey's face, close-up (intro) | seen: attract | `$1B` | strong |
| `$30` | `$006180` | castle on fire / castle silhouette (intro) | seen: attract, ending run, game over | `$2B` | tentative |
| `$32` | `$003554` | toy soldier | placed 1-0 1-1 1-2; seen: attract, between levels; play: 1-0 1-1 1-2 | — | strong |
| `$33` | `$00370A` | toy plane with a rider | placed 1-0 1-1 1-2 3-0 3-1 3-2 …; seen: attract, ending run; play: 1-0 1-1 1-2 3-1 3-2 3-3 3-4 3-5 … | — | strong |
| `$34` | `$0038E6` | clown on a unicycle | placed 1-1 1-2; play: 1-1 1-2 | — | strong |
| `$35` | `$003B3A` | unicycle left behind by the clown | play: 1-2 | `$34` | strong |
| `$36` | `$003554` | shares the toy-soldier handler (`$3554`); no creator found | only when forced | — | strong |
| `$37` | `$0031A6` | jack-in-the-box | placed 1-0 1-1; play: 1-0 1-1 | — | strong |
| `$38` | `$003328` | jack-in-the-box punching sideways (earlier listed as a "?" block: the census sprite shows the jack) | placed 1-0 1-1; seen: attract; play: 1-0 1-1 | — | strong |
| `$39` | `$0034E2` | spring segment of `$38` | seen: attract; play: 1-0 1-1 | `$38` | strong |
| `$3A` | `$00380C` | juggling ball thrown by the clown | play: 1-2 | `$34` | strong |
| `$3B` | `$002906` | shares the ghost handler (`$2906`) with `$55`; no creator found | only when forced | — | strong |
| `$3C` | `$0045C2` | walking tree | placed 0-0 0-2; seen: attract, ending run, game over; play: 0-0 0-2 | — | strong |
| `$3D` | `$0047BA` | snapping flower | placed 0-0; play: 0-0 | — | strong |
| `$3E` | `$004880` | flower's seed | play: 0-0 | `$3D` | strong |
| `$3F` | `$0048DE` | bat | placed 0-1 2-0 2-1 2-2 4-0 4-2; play: 2-0 2-1 2-2 4-0 4-2 | — | strong |
| `$40` | `$004BC4` | caterpillar | placed 3-0 3-1 3-2 3-3 3-4; play: 3-0 3-1 3-2 3-3 3-4 3-5 3-6 3-7 | — | strong |
| `$41` | `$004D64` | letter "A" | placed 3-0 3-1 3-2 3-3 3-4; play: 3-0 3-1 3-2 3-3 3-4 3-5 3-6 | — | strong |
| `$42` | `$004C6C` | walking block | placed 3-5 3-6 3-7; play: 3-5 3-6 3-7 | — | strong |
| `$43` | `$005110` | leaping fish | placed 3-8; play: 3-0 3-8 | — | strong |
| `$44` | `$0052F2` | fish skeleton (swimming) | placed 2-0 4-1; play: 2-0 4-1 | — | strong |
| `$45` | `$0057F4` | armoured knight | placed 4-0; seen: boss runs; play: 4-0 | — | strong |
| `$46` | `$00449E` | signpost | placed 0-1; play: 0-1 | — | strong |
| `$47` | `$005A1E` | knight's thrown weapon | seen: boss runs; play: 4-0 | `$45` | tentative |
| `$48` | `$00570C` | bubble | placed 4-0; play: 4-0 | — | strong |
| `$49` | `$0045C2` | shares the walking-tree handler (`$45C2`); no creator found | only when forced | — | strong |
| `$4A` | `$0045C2` | shares the walking-tree handler (`$45C2`); no creator found | only when forced | — | strong |
| `$4C` | `$005AB8` | large dark ball | placed 4-0; play: 4-0 | — | strong |
| `$4D` | `$000EAC` | gem | placed 0-0 0-5 1-2 1-3 2-0 2-3 …; seen: between levels, boss runs; play: 0-1 0-5 1-2 1-3 2-3 3-0 3-8 3-9 … | — | strong |
| `$4E` | `$00106C` | skull | placed 3-8 4-0; seen: boss runs; play: 3-0 3-8 4-0 | — | strong |
| `$4F` | `$00113C` | moving platform (moves on a circle: vx, vy ±0.87) | placed 3-8 4-2; seen: ending run; play: 3-0 3-8 4-1 4-2 | — | strong |
| `$50` | `$002F74` | mushroom | placed 0-0 0-1 0-2 2-0; seen: between levels; play: 0-0 0-1 2-0 | — | strong |
| `$51` | `$002DC2` | spider | placed 0-3; play: 0-2 0-3 | — | strong |
| `$52` | `$002D7E` | spider's thread | play: 0-2 0-3 | `$51` | strong |
| `$53` | `$002BEA` | leaf | placed 0-0 0-2 0-3; play: 0-2 0-3 | — | strong |
| `$54` | `$002A28` | big rolling apple | placed 0-2; seen: ending run, game over; play: 0-0 0-2 | — | strong |
| `$55` | `$002906` | ghost | placed 0-1; play: 0-1 | — | strong |
| `$56` | `$0027FA` | leaping fish skeleton | placed 2-0 2-1; play: 2-0 2-1 | — | strong |
| `$57` | `$002644` | giant rolling apple | placed 3-1 3-2 3-3 3-4; play: 3-1 3-2 3-3 3-4 3-7 | — | strong |
| `$58` | `$002270` | book (platform) | placed 3-1 3-2 3-3 3-4; play: 3-1 3-2 3-3 3-4 3-7 | — | tentative |
| `$59` | `$0024A8` | no sprite; creates `$5A`/`$5B` (2-1) | placed 2-1; play: 2-1 | — | strong |
| `$5A` | `$0023A0` | falling water column | play: 2-1 | `$59` | tentative |
| `$5B` | `$002444` | falling water column | play: 2-1 | `$59` | tentative |
| `$5D` | `$00260E` | no creator; when forced, GameState becomes 0 within 25–43 frames | only when forced | — | unknown |
| `$5F` | `$002ADC` | no creator; forced spawn does nothing visible | only when forced | — | unknown |
| `$60` | `$002DB8` | no creator; when forced, GameState becomes 0 | only when forced | — | unknown |
| `$61` | `$002F06` | no creator; when forced, GameState becomes 0 | only when forced | — | unknown |
| `$62` | `$001F9C` | sparkles: four created when the 4-3 boss is beaten | play: 4-3 (census, boss hit counter `+$2A` set to 15) | `$C8` at `$013E18` | strong |
| `$64` | `$0020C6` | no creator; when forced, GameState becomes 0 | only when forced | — | unknown |
| `$65` | `$002138` | green block | placed 4-0; seen: boss runs; play: 4-0 | — | strong |
| `$6A` | `$00202A` | piston / screw | placed 4-2; play: 4-2 | — | strong |
| `$6B` | `$0079B4` | toy soldier variant (created by `$A8`) | seen: attract | `$A8` | tentative |
| `$6C` | `$00CE0A` | sparkle burst | seen: ending run | `$01`, `$6C` | strong |
| `$6D` | `$001F6A` | no sprite; game-over / between-level controller (state `$18` creates it) | seen: between levels, boss runs, game over; play: 0-5 2-3 3-8 | state `$18` | tentative |
| `$6E` | `$007C70` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$6F` | `$007D1E` | witch on a broom (ending) | script: ending; seen: ending run | scene script (`$00A276`) | strong |
| `$70` | `$0083D4` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$71` | `$0080D4` | Mickey and Minnie (ending) | seen: ending run | `$6F` | strong |
| `$72` | `$008574` | scene object, no sprite; creates `$B3` | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$73` | `$0086E6` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$74` | `$008426` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$75` | `$00882E` | scrolling bushes (ending) | script: ending; seen: ending run | scene script (`$00A276`) | strong |
| `$76` | `$0088A2` | scrolling ground strip (ending) | script: ending; seen: ending run | scene script (`$00A276`) | strong |
| `$77` | `$008256` | Minnie running (ending) | seen: ending run | `$6F` | strong |
| `$78` | `$008956` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$79` | `$008A02` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$7A` | `$008A42` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$7B` | `$008916` | scene object, no sprite (frequent in scripts) | script: ending, witch-defeated scene; seen: attract, ending run | `$A8`, scene script (`$00A276`) | unknown |
| `$7C` | `$008B14` | dust / debris particles (ending) | script: ending; seen: ending run | scene script (`$00A276`) | tentative |
| `$7D` | `$008AA4` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$7E` | `$008B5E` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$7F` | `$008478` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$80` | `$008C9C` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$81` | `$008E42` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$82` | `$001F70` | scripted Mickey, between-level screen (player slot) | seen: between levels, boss runs | state `$20` (`$07ACFE`) | confirmed |
| `$83` | `$001F7E` | doors, between-level screen | seen: attract, between levels, boss runs | state `$20` (`$07AD0C`) | strong |
| `$84` | `$001F84` | between-level screen object, created by `$82` | seen: attract, between levels, boss runs | `$82`, state `$20` (`$07AD22`) | unknown |
| `$85` | `$001F8A` | rainbow segment (parameter 8–21), between-level screen | seen: between levels after level 4, and at the end of Practice | helper `$07C002` (from `$82` at `$07B40A`/`$07B7D2`, and `$07BEEA`) | strong |
| `$86` | `$001F90` | witch on a broom: end of Practice (after 2-3) | seen: between-level screen after 2-3 on Practice | `$82` at `$07B376` / `$07B3D6` | strong |
| `$87` | `$001F96` | digits / text, between-level screen | seen: between levels, boss runs | `$82` | strong |
| `$8C` | `$00122E` | clock gear | placed 4-2; play: 4-2 | — | strong |
| `$8D` | `$001284` | pendulum bob (swings: vx ±4) | placed 4-2; seen: ending run; play: 4-1 4-2 | — | strong |
| `$8E` | `$001394` | no sprite captured (3-8, 3-9) | placed 3-8; play: 3-0 3-8 | — | unknown |
| `$8F` | `$00140C` | no sprite captured; level 3 rounds | placed 3-1 3-2 3-3 3-4; play: 3-1 3-2 3-3 3-4 3-5 3-6 3-7 | — | unknown |
| `$90` | `$001446` | "EXIT" sign | placed 0-0 0-1 0-2 1-0 1-1 1-2 …; seen: attract, between levels, boss runs, ending run, game over; play: 0-0 0-1 0-2 0-3 1-0 1-1 1-2 2-0 … | — | strong |
| `$91` | `$0014BA` | forest boss part, no sprite captured | placed 0-5; seen: between levels; play: 0-1 0-5 | — | strong |
| `$92` | `$0014DA` | chain links | placed 4-2; play: 4-2 | — | tentative |
| `$93` | `$001558` | white splash / dust puff | placed 1-0 1-1 1-2 3-0 3-1 3-2 …; seen: attract, between levels, boss runs, ending run; play: 1-0 1-1 1-2 2-0 3-0 3-1 3-2 3-3 … | `$01`, `$93`, `$97` | strong |
| `$94` | `$0016EE` | no sprite captured | placed 0-2 1-0; seen: between levels, ending run, game over; play: 0-0 0-2 1-0 | — | unknown |
| `$95` | `$00175A` | ring of stars (gem collected) | seen: between levels, boss runs; play: 0-5 1-3 2-3 3-8 | `$4D`, `$98` | strong |
| `$96` | `$0017A0` | no sprite captured | placed 3-1 3-2 3-3 3-4; play: 3-1 3-2 3-3 3-4 3-5 3-6 3-7 | — | unknown |
| `$97` | `$0017DA` | no sprite captured | placed 4-0 4-1; play: 4-0 4-1 | — | unknown |
| `$98` | `$00184C` | no sprite captured; created by `$6D` | seen: between levels, boss runs; play: 0-5 2-3 3-8 | — | unknown |
| `$A0` | `$008EDE` | scene object (ending) | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$A1` | `$007518` | scene object, no sprite | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | unknown |
| `$A2` | `$007B84` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$A3` | `$008FF6` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$A5` | `$007B3A` | scene object, no sprite | script: opening castle scene; seen: attract | scene script (`$00A276`) | unknown |
| `$A6` | `$007A4E` | scene object, no sprite | script: opening castle scene; seen: attract | scene script (`$00A276`) | unknown |
| `$A7` | `$007868` | hooded witch (opening scene) | script: opening castle scene; seen: attract | scene script (`$00A276`) | strong |
| `$A8` | `$0075D0` | Mickey jumping (opening scene) | script: opening castle scene; seen: attract | scene script (`$00A276`) | strong |
| `$A9` | `$00793C` | small fragment created by `$A7` | seen: attract | `$A7` | unknown |
| `$AA` | `$007C18` | scene object, no sprite | seen: attract | `$A8` | unknown |
| `$AB` | `$007BCE` | scene object, no sprite | script: opening castle scene; seen: attract | scene script (`$00A276`) | unknown |
| `$AC` | `$007404` | scene object, no sprite | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | unknown |
| `$AD` | `$007460` | scene object, no sprite | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | unknown |
| `$AE` | `$0074BC` | scene object, no sprite | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | unknown |
| `$AF` | `$005C2C` | witch in a white flash (witch-defeated scene) | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | strong |
| `$B0` | `$005DF4` | Minnie (witch-defeated scene) | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | strong |
| `$B1` | `$005F78` | Mickey and Minnie (witch-defeated scene) | script: witch-defeated scene; seen: ending run | scene script (`$00A276`) | strong |
| `$B2` | `$00613E` | scene object, no sprite | seen: ending run | `$B1` | unknown |
| `$B3` | `$00860C` | radial burst | seen: ending run | `$72` | strong |
| `$B4` | `$007574` | no creator; forced spawn lives ~75 frames, no sprite | only when forced | — | unknown |
| `$B5` | `$008DFC` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$B6` | `$0084CC` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$B7` | `$008520` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$B8` | `$008D52` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$B9` | `$008F62` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$BA` | `$008FAC` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$BB` | `$009040` | scene object, no sprite | script: ending; seen: ending run | scene script (`$00A276`) | unknown |
| `$BC` | `$0090FE` | Mickey's head, waving (ending) | script: ending; seen: ending run | scene script (`$00A276`) | strong |
| `$BD` | `$009152` | Minnie's head (ending) | script: ending; seen: ending run | scene script (`$00A276`) | strong |
| `$BE` | `$00FDFC` | cake tower | placed 3-8; play: 3-0 3-8 | — | strong |
| `$BF` | `$00FE0C` | cake base | placed 3-8; play: 3-0 3-8 | — | strong |
| `$C2` | `$0044C6` | falling armour pieces | placed 4-0; play: 4-0 | — | tentative |
| `$C3` | `$0045C2` | shares the walking-tree handler (`$45C2`); no creator found | only when forced | — | strong |
| `$C4` | `$003FC2` | Mickey in a ring of vines (attract) | seen: attract | — | strong |
| `$C5` | `$0041E2` | small "8" sprites, created by `$C4` | seen: attract | `$C4` | unknown |
| `$C6` | `$00420E` | orange bar, created by `$C4` | seen: attract | `$C4` | unknown |
| `$C7` | `$004258` | orange bars, created by `$C4` | seen: attract | `$C4` | unknown |
| `$C8` | `$0138F2` | 4-3 boss, lower body; hits in `+$2A` (beaten at 16, `$013DD6`), attack cycles in `+$26` | seen: between levels, boss runs; play: 4-2 4-3 | `$CA` | strong |
| `$C9` | `$01415E` | 4-3 boss, head | seen: between levels, boss runs; play: 4-2 4-3 | `$CA` | strong |
| `$CA` | `$0142D2` | 4-3 boss, upper part (placed record) | placed 4-3; seen: between levels, boss runs; play: 4-2 4-3 | — | strong |
| `$CB` | `$013088` | 3-9 boss | placed 3-9; seen: between levels, boss runs; play: 3-9 | — | strong |
| `$CC` | `$012FEC` | 3-9 boss's blob | seen: between levels, boss runs; play: 3-9 | `$CB` | strong |
| `$CD` | `$013042` | 3-9 boss's striped shot | seen: between levels, boss runs; play: 3-9 | `$CB` | strong |
| `$CE` | `$011B44` | 2-3 boss minion (frog creature) | seen: between levels; play: 2-3 | `$DD` | strong |
| `$CF` | `$01122E` | witch-defeat object, no sprite | seen: ending run | `$D0` | unknown |
| `$D0` | `$010DEE` | witch, defeated form | seen: ending run | `$E1` | strong |
| `$D1` | `$010DB0` | witch's magic bolt | seen: ending run | `$E1` | strong |
| `$D2` | `$012156` | 1-3 boss, spring legs | placed 1-3; seen: between levels; play: 1-2 1-3 | — | strong |
| `$D3` | `$01260E` | 1-3 boss, diamond-pattern body | seen: between levels; play: 1-2 1-3 | `$D2` | strong |
| `$D4` | `$0127B8` | 1-3 boss, clown face | seen: between levels; play: 1-2 1-3 | `$D3` | strong |
| `$D5` | `$012ADC` | 1-3 boss, boxing gloves | seen: between levels; play: 1-2 1-3 | `$D3` | strong |
| `$D6` | `$012DB8` | rings thrown by the 1-3 boss | seen: between levels; play: 1-2 1-3 | `$D5` | strong |
| `$D7` | `$012F06` | spring stack (1-3 boss) | seen: between levels; play: 1-3 | `$D4` | strong |
| `$D8` | `$0104D2` | boss hit sparkles | seen: between levels; play: 0-5 1-3 2-3 | `$D3`, `$D4`, `$D9`, `$DB`, `$DC` | strong |
| `$D9` | `$011D70` | forest boss (tree face) | placed 0-5; seen: between levels; play: 0-1 0-5 | — | strong |
| `$DA` | `$0120C6` | acorns dropped by the forest boss | seen: between levels; play: 0-1 0-5 | `$D9` | strong |
| `$DB` | `$01132C` | 2-3 boss, stone statue | placed 2-3; seen: between levels; play: 2-3 | — | strong |
| `$DC` | `$011682` | 2-3 boss, statue body | seen: between levels; play: 2-3 | `$DB` | strong |
| `$DD` | `$011814` | 2-3 boss, frog creature | seen: between levels; play: 2-3 | `$DE` | strong |
| `$DE` | `$011C28` | stone rubble | seen: between levels; play: 2-3 | `$DB` | strong |
| `$DF` | `$011D14` | no creator; handler next to the 2-3 boss's; art not loaded when forced | only when forced | — | unknown |
| `$E0` | `$011D42` | no creator; handler next to the 2-3 boss's; art not loaded when forced | only when forced | — | unknown |
| `$E1` | `$01051A` | final boss (witch) | placed 5-0; seen: ending run; play: 5-0 | — | confirmed |
| `$E2` | `$01109C` | witch-defeat object, no sprite | seen: ending run | `$D0` | unknown |
| `$E3` | `$010BF2` | green skull ghost (witch's magic) | seen: ending run; play: 5-0 | — | strong |
| `$E4` | `$010B60` | witch controller, no sprite | seen: ending run; play: 5-0 | `$E1` | tentative |
| `$E6` | `$010BFC` | green skull ghost | seen: ending run; play: 5-0 | — | strong |
| `$E7` | `$010C22` | green skull ghost | seen: ending run; play: 5-0 | — | strong |
| `$E8` | `$005C2C` | shares the `$AF` handler (`$5C2C`); no creator found | only when forced | — | strong |
| `$E9` | `$011122` | witch-defeat object, no sprite | seen: ending run | `$D0` | unknown |
| `$EA` | `$010F24` | crystal ball | seen: ending run; play: 5-0 | `$E1` | strong |
| `$EB` | `$010F9E` | Mickey and Minnie (final room) | seen: ending run; play: 5-0 | `$E1` | strong |
| `$EC` | `$0111A8` | witch-defeat object, no sprite | seen: ending run | `$D0` | unknown |
| `$ED` | `$0112B4` | witch fight, no sprite; created by `$E1` | seen: ending run; play: 5-0 | `$E1` | unknown |

### Not seen in play

| Types | Evidence | Status |
|---|---|---|
| `$36`, `$3B`, `$49`, `$4A`, `$C3`, `$E8` | They share a handler with a named type (`$3554` soldier, `$2906` ghost, `$45C2` walking tree, `$5C2C`). Nothing creates them: no immediate store, no placement record, no scene script. When forced, they behave like their sibling type but with the wrong art. | unused (strong) |
| `$19`, `$27` | Handlers among the intro objects (`$6E56`, `$716A`). They are not in any scene script and nothing else creates them. | unused (strong) |
| `$5D`, `$60`, `$61`, `$64` | Handlers (`$260E`, `$2DB8`, `$2F06`, `$20C6`) have no references. When forced, GameState becomes 0 within 25–43 frames in every stage tried. | unused (strong); the reset is observed, not explained |
| `$5F`, `$B4`, `$DF`, `$E0` | No references. When forced: `$5F` stays in state 0; `$B4` ends after ~75 frames with nothing drawn; `$DF`/`$E0` draw with art that is not loaded. | unused (strong) |

Three types first listed here were later reached:
* `$62`: the 4-3 boss counts hits in `+$2A` (`$013DC0`) and is beaten at
  16 (`$013DD6`). Beating it adds 10,000 points (Hard: 20,000) and creates
  four `$62`.
* `$85`: created by a helper (`$07C002`). The first static graph
  attributed that helper to `$85`'s own handler.
* `$86`: the between-level screen picks its state sequence from
  `dat_07AD6E`, or from `dat_07AD7A` when Difficulty = 2 (`$07ACEE`). On
  Practice, beating 2-3 plays a closing scene with `$86`, then the game
  returns to the copyright and title screens.

"Unused (strong)" means there is no creator in the static graph, which
covers immediate stores, placements and scripts. A creator that computes
the type id at run time would be missed. None was seen for these ids in
any census run.

### Corrections to earlier notes

* `$38` was listed as a "?" item block from a 64×64 screenshot crop. Its
  own sprite is a jack-in-the-box punching sideways on a spring made of
  `$39` segments (created by `$38`, `$0033FE`).
* `$3B` was drawn as a "flying creature" in 1-0 from `EnemyGfxTable`. That
  table lists art to load, not objects: `$3B` has no placement or creator.
* Type `$05`'s creator was at first inside bytes rendered as data
  (`$00CCF6`–`$00CDA6`). That region is a 17-entry collision-type jump
  table of the thrown item (`$02`, `loc_00CCD4`), followed by its targets.
  It is now declared in `symbols.toml`. For collision type 8, target
  `$00CD1A` sets `$FFF413` and stores the 32-pixel-aligned cell position
  in `$FFF34C`/`$FFF34E`. It then creates `$05` there (slot from
  `$FFDD80`) and despawns the item. The `$00CD4E` address was first found
  by replaying the object update in Unicorn with a write hook on slot type
  words.

## Next steps

* The 86 "unknown" types are mostly invisible scene-script objects.
  Reading their handlers (palette fades, text, music cues) would name them.
