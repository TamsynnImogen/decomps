# Sound: Z80 driver and 68000 interface (partial)

## Loading — confirmed

`LoadZ80Driver` (`$079EE0`) holds the Z80 in reset, copies four blocks,
then releases it:

| ROM | Z80 RAM | Size | Contents |
|---|---|---|---|
| `$0784B0` | `$0000` | `$EF0` | driver code + data |
| `$0793A0` | `$0F00` | `$880` | sound-effect tables and effect data |
| `$079C20` | `$1900` | `$2C0` | one song (music id `$92`) |
| `$079F76` | `$1C00` | 15 bytes | mailbox/variable defaults |

`tools/disassembler/z80_driver.py` rebuilds this RAM image, traces the
code and writes `disassembly/z80/generated/driver.asm` (generated, not
committed). **Matching build:** each block of that listing reassembles with
GNU z80asm to exactly the ROM bytes (`tests/regression/test_z80_driver.py`).
The Z80 decoder itself is checked by assembling every opcode
(`tests/unit/test_z80_decoder.py`). Current trace: 1,572 instructions,
3,241 of 6,719 loaded bytes; the rest is tables and sound data. Names
and notes live in `analysis/z80_symbols.toml`.

## 68000 → Z80 commands — strong

The 68000 puts a sound id in `$FFF40E` and calls `$079F86` (`PlaySound`),
which takes the Z80 bus and writes the id to Z80 `$1C0C` if it is below
`$A0`, otherwise to `$1C0A`. Other 68000 writes to `$1C08`–`$1C13` exist
(e.g. `$002430`, `$009786`) and are not yet classified.

Inside the driver, `ProcessCommands` (`$04DB`) dispatches by id:

| Id | Meaning | Table |
|---|---|---|
| `$81`–`$9F` | music | bank `$808D` (ROM `$07008D`), 31 entries; ids `$8D $8F $95 $97` are empty (0) |
| `$A0`–`$C6` | sound effect | Z80 `$0F00`, 39 entries |
| `$C7`–`$CF` | second effect class (uses another track set) | Z80 `$0F4E`; only `$C8` has a real entry (it points at the same data as `$B3`); others would read effect data as pointers |
| `$D0`–`$D3` | control commands | `CommandTableD0` (`$0509`); handlers `$0769`, `$07D5` (also used as "stop all"), `$0856`, `$0511`. Not yet named |
| `$D4`–`$D8` | — | pass the range check but index past the 4-entry table into code: never send |

## Timing — strong

The driver is not frame-locked. Its main loop (`$006F`) polls the YM2612
status register (`$4000`):

* **Timer B** (bit 1): reload it (`$00C7`, from `$1C06`), update sound
  effects (`$0100`: PSG, effect tracks), process commands.
* **Timer A** (bit 0): reload it (`$00AD`, from `$1C04`); every
  `$1C17`-th tick (counter `$1C16`) run the music update (`$00D9`).

The Z80 interrupt (V-int, `IM 1` at `$0038`) only counts down a start-up
delay at `$1FFF` (3 frames) and otherwise runs the music update when
`$1C07` is 0. The native engine must therefore schedule music from the two
timer rates, not per video frame.

## Data in the 68000 ROM — strong

Bank select (`$06FF`) writes the 9-bit bank from `$1C00`/`$1C01` to the
bank register `$6000`. The default `$07`,`$00` maps Z80 `$8000`–`$FFFF`
to ROM **`$070000`–`$077FFF`**: the sound data bank. Its first words:

| Bank address | Value | Used by |
|---|---|---|
| `$8000` | `$803E` | (probably FM instrument voices; `rst $20` with c = 0) |
| `$8002` | `$0F4E` | `$C8`… effect table |
| `$8004` | `$808D` | music table |
| `$8006` | `$0F00` | `$A0`… effect table |

A song header (pointed to by the music table) holds at least: +2 number
of FM tracks, +3 number of PSG tracks, +4 a tempo/timing byte, then
4-byte track entries from +6. Track state blocks are `$30` bytes: music at
`$1C70` (9), one at `$1C40`, effects at `$1D90`, `$1DC0`, `$1E20` (2),
`$1E80` (6). Byte `$E0`–`$FF` inside track data are commands dispatched
through `TrackCommandTable` (`$09AD`, 32 handlers, unnamed).

## Not done yet

* Name the `$D0`–`$D3` commands and the 32 track commands.
* Decode the track/note format and the instrument format, then write a
  converter (sound data → a documented intermediate format) and an
  offline renderer to compare against recordings from the emulator.
* Map which game event sends which id (the 68000 call sites of
  `PlaySound`).
