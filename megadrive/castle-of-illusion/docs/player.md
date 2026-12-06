# Player (partial)

## Identity — confirmed

The player is the object in the dedicated slot `PlayerObject` (`$FFDC00`),
type id 1, handler `PlayerHandler` (`$00AEA2`). Confirmed in Genesis Plus GX
from scripted input: holding Right increases X (`+$10`), Left reverses
`+$18`, C makes `+$1C` negative and Y (`+$14`) decrease
(`tests/integration/test_emulator_frames.py`).

## Velocity rules

Units are 16.16 fixed point per frame (1.0 = `$10000` = one pixel/frame).

| Rule | Value | Source | Status |
|---|---|---|---|
| Walk acceleration | +`$1000`/frame | observed | observed; routine not yet located |
| Walk speed cap | `$16000` (1.375 px/f) | `ApplyGroundFriction` cap + observed | verified |
| Ground friction (no input) | −`$1000`/frame towards 0 | `ApplyGroundFriction` `$00B53A` | verified (ROM execution + recording) |
| Jump take-off | vy = −`$2F580` (≈ −2.96 px/f) | observed | observed; source not found (not a literal in ROM) |
| Variable jump | vy held at take-off value while C is held, at most 20 frames | observed | observed |
| Gravity, rising (vy < 0) | +`$2A80` | `ApplyGravity` `$00BB2A` | verified |
| Gravity, falling (vy ≥ 0) | +`$2800` (`$12C0`+`$1540`) | same | verified |
| Gravity, falling, `$FFF406` bit 3 | +`$1540` | same | verified (routine); when the bit is set is unknown |
| Fall speed cap | `$60000` (6 px/f) | same | verified (routine) |
| `$00BB60` | +`$1000`/frame up to `$14000` | static | another vertical rule, use unknown |

Observed quirks to preserve: while accelerating, vx went `$7000 → $9000`
(skipping `$8000`) once, and while slowing it stayed at `$8000` for two
frames. Some other routine adds to vx on those frames; not yet
identified.

"Verified" means a Python model (`tools/reference/player_physics.py`)
matches the ROM routine executed on an emulated 68000 for ~900 inputs
including overflow edges, *and* reproduces velocities recorded frame by
frame in the emulator. The Rust port is `native/gameplay/src/player_physics.rs`.

## How these were measured

```sh
tools/trace_analyser/frame_trace.py --frames 3000 \
    --input "400:START:6,706:START:6,1012:START:6,1140:START:6" \
    --watch GameState:w,DC10:ls,DC18:ls,DC1C:ls --changes
```
(`DC10`… are raw addresses; frame numbers depend on the core and its
version: the integration test reaches gameplay by waiting for state `$0E`
and type 1 in `$FFDC00` instead of using fixed frames.)
