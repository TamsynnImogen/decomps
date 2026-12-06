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

## Object types identified — strong (screenshots)

Identified by playing through the forest (0/0) holding right and jumping
(POWER refilled every frame so the run does not end), taking a
screenshot when each type first comes near the player and cropping at
the object's screen position (x − `CameraX`, y − camera Y):

| Type | Object | How it appears |
|---|---|---|
| `$01` | the player | fixed slot `$FFDC00` (confirmed) |
| `$03` | hit sparkle / points | spawned when an enemy is bounced on (score +200 seen) |
| `$07` | (end-of-round object, two at x 3792) | forest start objects; not yet seen on screen |
| `$0B` | hanging vine | spawn list |
| `$0C` | apple (pickup in the trees) | spawn list |
| `$3C` | walking tree | spawn list |
| `$3D` | snapping flower | spawn list |
| `$3E` | the flower's seed projectile | spawned by `$3D` |
| `$50` | mushroom | spawn list |

Other levels, by the same screenshot method but reaching each type by
teleporting the player 300 pixels to one side of its first Normal
placement (from `spawns.py`) and walking towards it, so that its cell is
approached as in play:

| Type | Object | Seen in (level-round, stage) |
|---|---|---|
| `$04` | checked toy block | 1-1 (stage 6) |
| `$06` | spring | 1-1 (6) |
| `$09` | key | 1-0 (5) |
| `$32` | toy soldier | 1-0 (5) |
| `$33` | toy plane with a bomb-throwing rider | 1-0 (5) |
| `$38` | "?" item block | 1-1 (6) |
| `$40` | caterpillar | 3-0 (13) |
| `$45` | armoured knight | 4-0 (23) |
| `$57` | giant apple | 3-1 (14) |
| `$8C` | clock gear | 4-2 (25) |
| `$90` | "EXIT" sign | 0-1 (1) |
| `$91`, `$D9` | forest boss (tree face) and a part of it | 0-5 (4) |
| `$DB` | level 2 boss (stone statue) | 2-3 (12) |
| `$CA` | level 4 boss | 4-3 (26) |
| `$E1` | final boss (hooded witch) | 5-0 (27) |

Drawn from the ROM alone (`sprites.py`, docs/sprites.md; strong — the
drawing method is verified, the choice of frame is heuristic):

| Type | Object | Rounds |
|---|---|---|
| `$34` | clown on a unicycle | 1-2 |
| `$37` | jack-in-the-box | 1-0 |
| `$3B` | flying creature | 1-0 |
| `$3F` | bat | 0-1, 2-0, 2-1, 4-0, 4-2 |
| `$41` | letter "A" | 3-0 |
| `$42` | walking block | 3-5 |
| `$43` | fish | 3-5, 3-8 |
| `$44` | fish skeleton | 2-0 |
| `$46` | signpost | 0-1 |
| `$48` | orb | 4-0 |
| `$4C` | large ball | 4-0 |
| `$51` | spider | 0-3 |
| `$53` | leaf | 0-3 |
| `$54` | big apple (tentative: frame choice) | 0-0 |
| `$55` | ghost | 0-1 |
| `$58` | flying book | 3-0 |
| `$65` | block | 4-0 |
| `$6A` | screw / piston | 4-2 |

Captured but not identifiable from a 64×64 crop (the object was off the
crop, hidden, or ambiguous): `$07 $0A $0D $10 $3F $41 $42 $43 $46 $4D $4E
$4F $54 $56 $58 $8E $93 $94 $96 $97 $BF $C2 $CB $D2`; `$0C` with
param 1 in the toy level did not show an apple. Not captured (never
came on screen within 300 frames): `$0E $0F $37 $48 $4C $51 $53 $55
$59 $65 $6A $8D $92 $BE`. Decoding sprite mappings would let
these be identified from the ROM instead.

## Next steps

* Name the object types: type 1 is the player (confirmed). For others,
  record which type ids appear in the slots on each screen with
  `frame_trace.py` and compare with screenshots.
* Decode the animation table format behind `+$06`/`+$0A`.
* Name object types per level (spawns.py gives every placement; take
  emulator screenshots near each type's first position).
