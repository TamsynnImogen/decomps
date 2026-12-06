# Input

## Reading the pad — confirmed

`ReadController` (`$00AE4E`) runs once per serviced VBlank, from the
VBlank handler (call at `$00D44A`, right after `Random`). It holds the Z80
bus, reads port 1 (`$A10003`) with TH low (Start, A) and TH high (C, B,
Right, Left, Down, Up), and stores:

| Address | Name | Contents |
|---|---|---|
| `$FFF308` | `JoyHeld` | buttons held, active high: bit 7 Start, 6 A, 5 C, 4 B, 3 Right, 2 Left, 1 Down, 0 Up |
| `$FFF309` | `JoyPressed` | `JoyHeld & ~previous JoyHeld` (went down this frame) |

Only port 1 and a 3-button pad are read; there is no 6-button support.
Because the read happens in the VBlank handler, **input is not sampled on
lag frames** (consistent with the frame-sync behaviour in
docs/hardware/boot-and-interrupts.md). The layout was confirmed button by
button in Genesis Plus GX (`test_controller_bits`). The Rust `Buttons`
type (`native/engine/src/input.rs`) uses the same bit order.

## Player input — confirmed

`ReadPlayerInput` (`$00CE3C`), called first by `PlayerHandler`, reads the
`JoyHeld:JoyPressed` word and writes `PlayerInput` (`$FFF310`, same
held/pressed byte pairing):

1. **Direction swap.** If `InputSwapFlags` (`$FFF441`) bit 0 is set, Up and
   Down are exchanged; bit 1 exchanges Left and Right. The flags are
   toggled by object type 8 (`ObjInputSwapToggle`, `$00076A`) when the
   player touches it. Where that object appears has not been observed yet.
2. **Button mapping** (skipped when `$FFF40A` is nonzero; meaning unknown).
   A, B and C are removed and replaced by two action bits, chosen by
   `ControlConfig` (`$FFFF0E`) through a small rotate table at `$00CF30`:

   | ControlConfig | Options screen text | Jump/attack (bit 5) | Shot (bit 4) |
   |---|---|---|---|
   | 0 (default) | A-SHOT, B-SHOT, C-JUMP·ATTACK | C | A, B |
   | 1 | A-JUMP·ATTACK, B-SHOT, C-SHOT | A | B, C |
   | 2 | A-SHOT, B-JUMP·ATTACK, C-SHOT | B | A, C |

**Quirk to preserve.** On the swap paths the original clears the wrong
bit: when Down is not newly pressed it clears *held* Up (`bclr #8` at
`$00CE66`) where *pressed* Up (`#0`) was meant, and likewise for
Right/Left (`bclr #$A` at `$00CEAE`). The held bits are rewritten by the
next steps, so they come out correct, but pressed-Up and pressed-Left are
never cleared. With swapping on, the frame Up is pressed reports **both**
pressed Up and pressed Down (`$0101` → `$0203`), and the frame Left is
pressed reports both Left and Right (`$0404` → `$080C`). Pressing Down or
Right swaps cleanly. The
reference model (`tools/reference/player_input.py`) reproduces this and is
verified against the ROM routine for ~6,000 inputs across all flag and
setting combinations.

Index `ControlConfig` ≥ 3 would read past the table into the following
data; the options screen only produces 0–2.

## Options screen (`GameState $0A`) — confirmed

| Address | Name | Values |
|---|---|---|
| `$FFF41E` | `OptionsCursor` | 0 difficulty, 1 sound test, 2 control (Up/Down) |
| `$FFFF0D` | `Difficulty` | 0 Normal, 1 Hard, 2 Practice |
| `$FFF41F` | `SoundTestIndex` | 0–24, shown as SOUND 01–25 |
| `$FFFF0E` | `ControlConfig` | 0–2, see above |

B decreases and C increases the selected value, wrapping (code
`$004350`–`$0043E6`). Each change plays a short animation of the value
box; presses during it are ignored. Start leaves the screen.

## For the native engine

* Sample input once per simulated frame, never on frames the original
  would have lagged (when reproducing original timing).
* Keep `ControlConfig` and the swap behaviour, including the quirk, in
  classic mode; an enhanced mode may offer free rebinding on top.
