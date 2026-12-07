# Player — physics confirmed, states partly identified

## Identity — confirmed

The player is the object in the dedicated slot `PlayerObject` (`$FFDC00`),
type id 1, handler `PlayerHandler` (`$00AEA2`). Confirmed in Genesis Plus GX
from scripted input: holding Right increases X (`+$10`), Left reverses
`+$18`, C makes `+$1C` negative and Y (`+$14`) decrease
(`tests/integration/test_emulator_frames.py`).

## Velocity rules

Units are 16.16 fixed point per frame (1.0 = `$10000` = one pixel/frame).
Input bits are the held byte of `PlayerInput` (`$FFF310`): 1 down, 2 left,
3 right, 5 jump; new presses are the low byte.

| Rule | Value | Routine | Status |
|---|---|---|---|
| Walk acceleration | vx ± `$2000`, then friction `$1000`: net `$1000`/frame | `PlayerGroundMove` `$00C8E8` (`$00C9A6` left, `$00C9BA` right) | verified |
| Turning on the ground | net `$3000`/frame towards the new direction | same | verified |
| Walk speed cap | `$16000` (1.375 px/f); above `$18000` an extra `$2000`/frame down to `$16000` | same | verified |
| Ground friction (no input, or Down = crouch) | −`$1000`/frame towards 0 | same; `ApplyGroundFriction` `$00B53A` | verified |
| Friction in states `$11`/`$12` | −`$1800`/frame | `$00C980` | verified (routine) |
| Animation-change frame | the walk animation is switched and the routine returns **before** friction/cap, so vx keeps the full ±`$2000` that frame | `$00CA06` | verified: explains `$0 → $2000` on the first frame and `$7000 → $9000` at the slow→fast walk switch (`$8000`), and vx holding still when slowing past it |
| Air steering | vx ± `$1000`, drag `$800`: net `$800`/frame; cap `$1A000`; above `$1A000` an extra `$1000`/frame down to it, hard cap `$40000` | `PlayerAirMove` `$00C718` | verified (routine) |
| Jump take-off | new jump press: vy = −`$32000`, sound `$A2`; from slide states ≥ `$1D` vx = min(old vy, `$40000`) in the facing direction | `PlayerJumpStart` `$00C834` | verified |
| Variable jump | while jump is held: counter `$FFF405` + 1, vy re-set to −`$32000` while counter < 20; release (or counter > `$26`) sets flags bits 0–2 | `PlayerJumpHold` `$00C8A8` | verified |
| Observed take-off vy | −`$2F580` = −`$32000` + rising gravity in the same frame | — | verified |
| Long hold | counter = `$26` (38 frames held) sets `PlayerPhysicsFlags` bit 3 → slower falling gravity | `$00C8D8` | verified (routine) |
| Gravity, rising (vy < 0) | +`$2A80` | `ApplyGravity` `$00BB2A` | verified |
| Gravity, falling (vy ≥ 0) | +`$2800` (`$12C0`+`$1540`) | same | verified |
| Gravity, falling, long hold | +`$1540` | same | verified |
| Fall speed cap | `$60000` (6 px/f) | same | verified (routine) |
| Water current (block types 11/12) | vx ± `$600`, floor −`$C000` | `$00BBF4` | code only |

"Verified" means a Python model (`tools/reference/player_physics.py`)
matches the ROM routine executed on an emulated 68000 for thousands of
situations (`tests/regression/test_routines.py`), *and* reproduces values
recorded frame by frame in the emulator (`test_walk_matches_model`: 97
frames of walking, coasting and turning; jump/gravity recordings).
"Verified (routine)" has only the first. The Rust port is
`native/gameplay/src/player_physics.rs` (`Movement`), tested against the
same recordings.

How the routines were found: one frame of `PlayerHandler` was executed on
Unicorn from the emulator's RAM with a write hook on vx/vy; it reproduced
the emulator's next-frame velocities exactly and named each writer.

## States — partly identified

`PlayerHandler` dispatches on `+$03` through `tbl_00AF5C` (51 entries,
`$00AF5C`). Apart from 0 and the last four, states come in pairs: odd
faces right, even faces left, and both run the same routine. The meanings
below come from scripted input in the emulator (stage 0 unless noted,
player kept alive), by `tools/trace_analyser/player_states.py`.
Rows marked *code* come from the routine alone.

| States | Routine | Seen when | Evidence |
|---|---|---|---|
| 0 | `$00AFC2` | initialisation | code |
| 1/2 | `$00B0A8` | standing; Up alone changes nothing | emulator |
| 3/4 | `$00B0BC` | walking | emulator |
| 5/6 | `$00B0C8` | rising after a jump press | emulator |
| 7/8 | `$00B0D4` | airborne without a jump: dropped in at the round start, after a teleport | emulator |
| 9/10 | `$00B0E0` | airborne entry seen in the sinking-block drop and in the touch-damage run | emulator, meaning not settled |
| `$0D`/`$0E` | `$00B0F8` | on the 2-0 slide block (type 4), before `$03` and the slide | emulator |
| `$0F`/`$10` | `$00B10C` | crouching (Down) | emulator |
| `$11`/`$12` | `$00B11C` | falling after a jump; friction `$1800` (Velocity rules) | emulator |
| `$13`/`$14` | `PlayerBounceState` | bounce stance (docs/combat.md) | emulator |
| `$15`/`$16` | `$00B15A` | throwing while standing | emulator |
| `$17`/`$18` | `$00B166` | throwing in the air | emulator |
| `$1B`/`$1C` | `$00B17E` | throwing while crouching | emulator |
| `$1D`/`$1E` | `$00B18A` | sliding down a slide slope (types 4/5, docs/levels.md) | emulator (`test_collision_types_more`) |
| `$1F`/`$20` | `$00B192` | the end of the sinking-block drop (sunk under) | emulator |
| `$21`/`$22` | `$00B1C4` | dying (pit, last try), then state 0 | emulator |
| `$25`/`$26` | `$00B1FA` | hanging from an object (`HangObject`; Jump lets go) | code |
| `$27`/`$28` | `$00B292` | swimming (`PlayerSwimMove`) | emulator (4-1) |
| `$2F`–`$32` | `$00B3CC`, `$00B404`, `$00B460`, `$00B47C` | after the final boss (set at `$00B4B2`/`$00B4E8`). `$2F`: falls to y `$1D0` and lands. `$30`: walks to x `$F0`, then sets `$FFF420`. `$31` → `$32`: `sub_00CBDC` steps on | emulator (`$2F`/`$30`, boss_fight.py); code (rest) |
| `$0B`/`$0C` | `$00B0EC` | landing with horizontal speed from states `$0F`–`$1C` (`$00B994`); seen once, after walking off the 2-0 slide | code; emulator (once) |
| `$19`/`$1A` | `$00B172` | throwing from the bounce stance (`$00B8D8`: airborne, Shot pressed, an item left and a free item slot) | code |
| `$23` | `$00B1E8` | knocked down for `$7F` frames: `$FFF444` bit 0 is set by `sub_0092B2`, the touch check used by the rolling apples (`$54`, `$57`) and the dark ball (`$4C`) (`$00CA4A`) | code |
| `$29`/`$2A` | `$00B2A2` | entered when trigger zone `$0F` sets `$FFF44D` (`$00B59A`): position saved to `$FFF35E`/`$FFF360`, sound `$B4`, animation `$48`, routine chosen by the zone's parameter. In 2-0 (zones 1–5, in the water) the player is carried off and reappears elsewhere about 110 frames later (zone 1: from (1208, 608) to (856, 149)) | code; emulator |
| `$2B`/`$2C` | `$00B322` | entered when trigger zone `$8F` sets `$FFF452` (`$00B56C`): velocity cleared, `PlayerDying` = 1 (so nothing hurts him meanwhile). In 3-1 the two zones at x 1264 move the player between y 480 and y 992 (about 145 frames) | code; emulator |
| `$24` | `$00B1E8` | the left-facing twin of `$23`; nothing sets it directly (only `$23` is written, `$00CBBE`) | code |
| `$2D`/`$2E` | `$00B386` | position computed from `RoundScratch` (y = `$D0` − depth, x clamped to ≥ `$28`): the player carried by something; setter not traced | code, partial |

## How these were measured

```sh
tools/trace_analyser/frame_trace.py --frames 3000 \
    --input "400:START:6,706:START:6,1012:START:6,1140:START:6" \
    --watch GameState:w,DC10:ls,DC18:ls,DC1C:ls --changes
```
(`DC10`… are raw addresses; frame numbers depend on the core and its
version: the integration test reaches gameplay by waiting for state `$0E`
and type 1 in `$FFDC00` instead of using fixed frames.)
