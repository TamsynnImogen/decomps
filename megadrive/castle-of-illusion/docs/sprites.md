# Sprites: mappings, animation, enemy graphics (partial)

## Building the sprite table — confirmed

Each frame, after the objects run, `$0019E0` fills `SpriteTableBuffer`
(`$FFF500`, 80 entries, DMA'd to the VDP sprite table in VBlank): first a
few fixed HUD sprites, then every object in the display queues
(`$FFE800`, the player at `$FFE880`, `$FFE882`…) through
`BuildObjectSprites` (`$001AB6`).

## Format — confirmed

| Object field | Use |
|---|---|
| `+$04` | tile base: added to every piece's tile word (tile, palette, priority) |
| `+$06` | animation table (ROM address) |
| `+$0A` | animation id (even byte offset into the table) |
| `+$0B` | current frame; `+$0C` frame timer |
| `+$02` bit 1 | animation frozen; bit 3 = position already in screen space |

* **Animation table:** word offsets from the table start, indexed by `+$0A`.
* **Animation:** byte frame count n, byte delay (frames per step), then
  n words, one per frame (`BuildObjectSprites` `$001ADA`: frame + 1, back
  to 0 when it reaches n; an earlier version of this page called the byte
  the last frame index, which made exports draw one frame too many): (offset + 2) from the start of this word list; bit 15
  = draw this frame mirrored.
* **Frame mapping:** byte n−1 (negative: nothing drawn), five header bytes
  (bytes 1–2 are copied to `+$20/+$21`, bytes 3–4 instead when mirrored —
  probably the hit box extents), then n pieces of five bytes:
  `dy` (signed), `size` (VDP: width−1 in bits 2–3, height−1 in bits 0–1),
  tile word (16 bits), `dx` (signed).
* **Placement:** VDP position = object position + `$80` − camera
  (`CameraX` `$FFFA84`, camera Y `$FFFA80`). Mirrored pieces: tile word
  XOR `$0800` (H flip) and x = −(dx + width). Pieces with y outside
  `$60`–`$17F` or x outside `$60`–`$1DF` are dropped.

`tools/assets/sprites.py` implements this (`frame_mapping`,
`sprite_entries`, `render_frame`). Evidence:
`test_sprite_mappings_match_sprite_table` predicts every piece of every
on-screen object for 300 frames of forest play from the objects' RAM
fields and finds each one in the game's sprite table.

## Enemy graphics — strong

Most enemies share two animation banks (`$05CAB2`, `$05D5FC`, set by
`$058994` / `$05899E`). Their tile base and points come from a per-round
table, `EnemyGfxTable` (`$0589FC`, `[CurrentLevel][CurrentRound]` → count,
offset → 6-byte entries `type, tile base, points`); the points (`+$2E`) are
doubled on Hard. Boss rounds have no entries of their own. Confirmed for the
forest: `$3C` → `$23DB`, `$3D` → `$240B`, `$50` → `$03C0` (the values the
objects carry in RAM); a bounced mushroom (`$50`, 200 points) scored 200.

`sprites.py LEVEL ROUND` draws the first frame of every enemy in that
round's table, using the round's VRAM and palette as reconstructed by
`render_round.py`, the animation bank found statically from the type's
handler and the first animation id that handler sets. The animation-id
choice is heuristic (first `moveq #n,d0` before a set-animation call, or
`move.b #n,(+$0A)`); types `$33 $38 $56 $59` find none, and one sprite in
1-2 renders garbled (wrong id or tiles not loaded statically).
