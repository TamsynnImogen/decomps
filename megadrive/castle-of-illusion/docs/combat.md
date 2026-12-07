# Player ↔ object interaction — confirmed

## Boxes

`HitBoxes` (`$0699CE`) holds 4-byte boxes: dy, height, dx, width (signed
bytes, offsets from the object position, y at the feet, x at the centre).
Each object has two indices into it, copied from the header of the frame
mapping it is showing (docs/sprites.md: header bytes 1–2, or 3–4 when
mirrored):

* `+$20` body box: what touches and gets touched;
* `+$21` stomp/attack box: on enemies, the part the player can bounce on;
  on the player, the feet.

`BuildPlayerBoxes` (`$00941E`, once per frame from `PlayerHandler`)
stores the player's boxes as top, bottom, left, right: `PlayerBodyBox`
(`$FFF330`) and `PlayerAttackBox` (`$FFF338`). Overlap tests are
inclusive on every edge (`sub_009362`).

## What an enemy checks each frame

Regular enemies run the same three checks in order (e.g. `$001FAE`),
skipped while `+$28` is set or once the round is cleared
(`RoundClearFlag`):

1. `CheckBounced` (`$009318`). Only while the player is in the bounce
   stance (`BounceArmed`, `$FFF40B`). The enemy's stomp box is tested
   against `PlayerAttackBox`. A player moving up only counts if his feet,
   corrected by both velocities, were not already past the enemy's top.
   A player hanging from a rope always counts. A hit sets player `+$31`
   bit 1.
2. `CheckThrownItemHit` (`$0093A2`). Body box against the body box of
   each live thrown item (the first 5 `ObjectSlotsB` slots, `+$22` = 0).
   The item's slot is cleared.
3. `TouchDamagePlayer` (`$0092D2`). Body box against `PlayerBodyBox`,
   unless the player is invincible, dying or hanging. Overlap calls
   `DamagePlayer`.

A hit from 1 or 2 plays sound `$A8` and calls `DefeatEnemy` (`$0004F0`).
The slot becomes the score sparkle `$03` for `$37` frames, and the
enemy's points (`+$2E`, from `EnemyGfxTable`, doubled on Hard) are added
to `Score`. Some objects use `sub_0092B2`, a variant of 3 that first sets
`$FFF444`.

## The bounce

In the air, pressing jump (`PlayerInput` bit 5) or holding Down (bit 9)
in a state below `$13` enters the bounce stance: state `$13`/`$14` by
facing, animation `$1C`/`$1E` (`$00C7E4`). `PlayerBounceState`
(`$00B128`) arms `BounceArmed` every frame. When a hit has set `+$31`
bit 1, vy becomes −3.125 px/frame, or −6.125 if jump is still held (the
held byte's bit 5).

## Damage

`DamagePlayer` (`$0092EE`) sets 91 invincible frames
(`InvincibilityTimer` = `$5B`) and takes one POWER. At 0 POWER it sets the
death flag (player `+$31` bit 2) and takes a TRY. It plays sound `$A3`.

## Evidence

`test_bounce_and_touch` (emulator, forest stage 0). A mushroom (`$50`,
200 points) is bounced on after jump is pressed in the air: it turns into
`$03`, Score +200, POWER unchanged. The player's vy reads −2.959
(−3.125 + one frame of gravity, 0.166) or −5.959 with jump held. Walking
into the mushroom instead costs one POWER, starts the invincibility timer,
and the mushroom stays.

In the same test, an item thrown with Shot (A) from 90 px away uses one
item, and the mushroom turns into `$03` for +200, without touching POWER.

Not yet checked in the emulator: the rising-player rule.
