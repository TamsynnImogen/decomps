# Player (partial)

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

## How these were measured

```sh
tools/trace_analyser/frame_trace.py --frames 3000 \
    --input "400:START:6,706:START:6,1012:START:6,1140:START:6" \
    --watch GameState:w,DC10:ls,DC18:ls,DC1C:ls --changes
```
(`DC10`… are raw addresses; frame numbers depend on the core and its
version: the integration test reaches gameplay by waiting for state `$0E`
and type 1 in `$FFDC00` instead of using fixed frames.)
