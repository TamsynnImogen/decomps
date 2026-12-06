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
| `+$24` | word | pointer (low word) to a spawn-record byte, cleared on despawn | tentative |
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

## Next steps

* Name the object types: type 1 is the player (confirmed). For others,
  record which type ids appear in the slots on each screen with
  `frame_trace.py` and compare with screenshots.
* Decode the animation table format behind `+$06`/`+$0A`.
* Find the spawn/placement data that fills slots (look for writers of
  `+$00` with immediate type ids).
