# Sound: Z80 driver, 68000 interface and data formats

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
(`$002430` and `$00D948` set `$1C08`, read by sequence command `$FD`;
`$009786`–`$0097A8` write `$1C12`/`$1C13`, read by `$FC` and `sub_070F`).

Inside the driver, `ProcessCommands` (`$04DB`) dispatches by id:

| Id | Meaning | Table |
|---|---|---|
| `$81`–`$9F` | music | bank `$808D` (ROM `$07008D`), 31 entries; ids `$8D $8F $95 $97` are empty (0) |
| `$A0`–`$C6` | sound effect | Z80 `$0F00`, 39 entries |
| `$C7`–`$CF` | second effect class (uses another track set) | Z80 `$0F4E`; only `$C8` has a real entry (it points at the same data as `$B3`); others would read effect data as pointers |
| `$D0`–`$D3` | control commands | `CommandTableD0` (`$0509`): `$D0` `CmdFadeOutMusic`, `$D1` `StopAllSound` (also the fallback for ids < `$80`), `$D2` `SilencePSG`, `$D3` `CmdStopEffectsC8` |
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

## Data in the 68000 ROM — confirmed (sequences), strong (command effects)

Bank select (`$06FF`) writes a 9-bit bank number to the bank register
`$6000`. Two banks are used, both from the mailbox defaults
(`Z80MailboxInit`), which the 68000 never changes:

| Mailbox | Value | ROM window | Used for |
|---|---|---|---|
| `$1C00`/`$1C01` | `$07`,`$00` | `$070000`–`$077FFF` | tables, songs, sequences (default bank) |
| `$1C0D`/`$1C0E` | `$07`,`$80` | `$078000`–`$07FFFF` | music FM voices (`sub_044B`, TL writes `sub_0C63`); the driver switches back afterwards |

### Bank header

`rst $20` (`$0020`) reads the word at `$8000 + c`; the code uses
c = 0, 2, 4 and 6 only:

| Word | Value | Table |
|---|---|---|
| `$8000` | `$803E` | priority, one byte per id `$81`–`$CF` (`sub_087B`: a lower or equal priority replaces the current effect) |
| `$8002` | `$0F4E` | `$C8` effect table, one entry (Z80 RAM) |
| `$8004` | `$808D` | music table, 31 words for `$81`–`$9F`; `$8D $8F $95 $97` are 0 |
| `$8006` | `$0F00` | effect table, 39 words for `$A0`–`$C6` (Z80 RAM) |

The next 54 bytes (`$070008`–`$07003D`) look like further pointer words
and bytes but no code reads them (probably left from another game's
driver; unreferenced).

### Song header (`sub_0532`)

| Offset | Size | Meaning |
|---|---|---|
| +0 | word | voice table (Z80 address, voice bank); always `$8000` |
| +2 | byte | FM track count n, including the control track |
| +3 | byte | PSG track count |
| +4 | byte | tempo multiplier (durations are multiplied by it, `sub_02C5`) |
| +5 | byte | not read |
| +6 | 4 × n | FM entries: sequence word, transpose, volume |
| | 6 × PSG | PSG entries: sequence word, transpose, volume, modulation flag, envelope voice |

Track blocks are `$30` bytes. The first FM entry is a **control track**
(`$1C40`, `sub_0975`): it plays no notes; it reads only durations and
commands (typically `$EA` timer A changes). The others go to `$1C70`
onwards (channels from the table at `$05D3`). PSG tracks go to `$1D90`
and `$1DC0`.

### Effect header (`loc_05F0`)

| Offset | Size | Meaning |
|---|---|---|
| +0 | word | voice table (Z80 RAM, next to the effect) |
| +2 | byte | tempo multiplier |
| +3 | byte | track count |
| +4 | 6 × count | flags (always `$80`), channel (`$02` FM 3, `$C0` PSG 3), sequence word, transpose, volume |

An effect track borrows the channel from the music (`sub_0679` maps the
channel to the effect slot and the music track it mutes) and gives it
back when it stops (`TrkStop` reloads the music voice).

### Sequences (`sub_01EB`, `sub_097C`)

| Byte | Meaning |
|---|---|
| `$00`–`$7F` | duration only (ticks × tempo multiplier) |
| `$80` | rest |
| `$81`–`$DF` | note (semitone from the frequency table at `$08C1`, plus transpose) |
| `$E0`–`$FF` | command, then its parameters |

A note or rest uses the next byte as its duration when it is below
`$80`, otherwise the previous duration again. Flag bit 5 of a track would
add a detune byte before the duration, but no song or effect sets it.

Commands, with their parameter bytes (handlers named in
`analysis/z80_symbols.toml`, all strong unless marked):

| Cmd | Params | Name | Cmd | Params | Name |
|---|---|---|---|---|---|
| `$E0` | 1 | pan | `$F0` | 4 | modulation (read in place) |
| `$E1` | 1 | detune | `$F1` | 1 | volume |
| `$E2` | 1 | write `$1C19` (no reader; unused by all data) | `$F2` | 0 | stop track |
| `$E3` | 0 | silence and stop | `$F3` | 1 | PSG noise |
| `$E4` | 5 | PSG envelope | `$F4` | 1 | queue music |
| `$E5` | 1 FM / 2 PSG | tie + detune | `$F5` | 1 | timer A add |
| `$E6` | 1 | FM volume add | `$F6` | 2 | jump |
| `$E7` | 0 | tie | `$F7` | 4 | loop (slot, count, word) |
| `$E8` | 1 | note cut | `$F8` | 2 | call |
| `$E9` | 2 | LFO + AMS/FMS | `$F9` | 0 | return |
| `$EA` | 2 | timer A | `$FA` | 1 | transpose |
| `$EB` | 1 | queue sound command | `$FB` | 1 | transpose add |
| `$EC` | 1 | PSG volume add | `$FC` | 1 | pause control (confirmed: only in the pause effect `$C1`) |
| `$ED` | 1 | tie mode | `$FD` | 2 | jump unless `$1C08` set |
| `$EE` | 1 | divider | `$FE` | 4 | FM 3 special mode |
| `$EF` | 1 | voice / PSG envelope | `$FF` | 1 | volume base |

Words are little-endian Z80 addresses: `$8000`+ in the default bank, or
Z80 RAM (song `$92` and all effects live in the loaded RAM blocks).

### Voices (`sub_04B6`, `sub_0C63`)

25 bytes: `$B0` (feedback/algorithm), then 4 bytes each for `$30`
(DT/MUL), `$50` (RS/AR), `$60` (AM/D1R), `$70` (D2R), `$80` (SL/RR) in
operator order 1, 3, 2, 4 (register list at `$0499`), then 4 TL bytes
(`$40`; a TL byte with bit 7 set has the track volume added). PSG tracks
use the same voices: `$EF` turns bytes +5, +9, +13 and +17 into envelope
rates through the tables at `$0BC0`–`$0C3F`.

### Byte coverage — verified by parsing

`tools/assets/sound.py` follows every song and effect with these rules
(jumps, calls, loops and conditional jumps followed);
`tests/regression/test_sound_data.py` pins the result:

* Bank `$070000`–`$0784AF` (33,968 bytes): 33,752 parsed as tables,
  headers, sequences and voices. The 48 music voices (25 bytes each) fill
  `$078000`–`$0784AF` exactly; voices 19, 25 and 27 are never selected.
  The rest: 54 unread header bytes, 85 bytes of `$FF` fill at the bank end,
  and three unreferenced sequences (`$072393`, a second return;
  `$074036`–`$074056`; `$074438`–`$074462`, with an internal call).
  Each of the three parses as a sequence that ends exactly at the end of
  its gap.
* **Run-time check** (`tools/trace_analyser/sound_runtime_check.py`):
  each of the 27 songs (3,000 frames) and 40 effects (900 frames) was
  started from the quiet options screen through the Z80 mailbox. Every
  frame, every active track's read pointer was read from Z80 RAM. Over
  507,852 checks, every pointer was at an element start found by the
  parser. The only exception is song `$90`'s control track after its
  stray jump (below). This confirms the sequence format and the command
  parameter counts. What each command does is still read from the
  handlers.
* Z80 `$0F00` block: all but 7 bytes parsed: a 6-byte track entry after
  effect `$C1`'s header (count 1), and the block's last byte.
* Z80 `$1900` block: entirely song `$92`.
* Every jump/call/loop target lands on the start of an element, with one
  exception. Song `$90`'s control track ends with `$F6` to `$80F2`,
  inside song `$81`'s header, and its jump word shares its last byte with
  the first byte of `$90`'s next track. The parser reports this and does
  not follow it.
* **Song `$90` stray jump: confirmed in the emulator (2026-12-06).** The
  song was started through the game's sound test (options screen,
  `SoundTestIndex` 17). The Z80 RAM was read each frame from the
  libretro save state: Z80 RAM sits at offset `$10010`, found by
  matching the driver image. The control track (`$1C40`, read pointer
  `+3`):
  * frames 1–1,803: plays its data. Timer A (`$1C04`) changes between
    `$141` and `$178` (the song's speed changes);
  * frame 1,821: jumps to `$80F2` and reads song `$81`'s header as
    control data;
  * frame 3,410: `$F9` with an empty call stack returns into the driver's
    own code (Z80 `$0082` onwards), which it keeps reading as data.
  None of those bytes change timer A, which stays at `$16B`. The second
  time through, song `$90` therefore plays at one speed without its speed
  changes. At frame 6,942 an FM track of `$90` queues song `$92` (`$EB`),
  which replaces it and stops normally (frame 7,434). This is an original
  data bug with an audible effect. A port that wants the original
  behaviour must reproduce it (or knowingly fix it).

## Game events → sound ids — confirmed sites, strong/tentative meanings

The 68000 requests sounds in four ways: 115 constant writes to `SoundId`
followed by `PlaySound`; `StageMusic` (`$0096B0`, one music id per
Stage, at round start, `sub_009686`); the music-zone object `$94`
(`$0016EE`: `$86`, `$94` or `$85` by parameter); and the options sound test
(`SoundTestIds` `$009F1E`, 25 ids; leaving the screen sends `$D1`).
`sub_009770` writes the Z80 mailbox directly: on pause (`$FFF41D` set)
effect `$C1` and `$1C13` = 1, otherwise `$1C12` = `$80` and `$1C13` = 0
(resume, read by `sub_070F` and `$FC`). Observed: during a pause the
music tracks stay loaded but `sub_070F` skips their update (`$1C12` =
2), so the music freezes and continues from the same point on unpause.
Inside the sound data, song `$90`
queues `$92` (`$EB`) and song `$85` queues `$82` (`$F4`).

`build/sound_events.txt` (generated, not committed) lists every constant
site; the summary below gives the meaning only where the surrounding code
shows it. An object is credited with a site if its handler is the nearest
preceding entry point (within `$400` bytes). This is not traced, which is
why several meanings are only tentative.
Run-time evidence: the shift-test scenario (attract mode, then a new
game) with `SoundId` logged each frame alongside GameState and the
player state (`$FFDC02`+1). That showed `$A2` with the jump state
(`$07`), `$A3` with the hurt state (`$03`), `$A0` on throws, `$C0` on
pickups, `$C5` for broken blocks, and the rows marked observed.

| Id | Requested at | Meaning | Confidence |
|---|---|---|---|
| `$81` | `$009CD2` | title screen (observed: GameState `$06`, both times) | strong |
| `$82`–`$9A` | `StageMusic` | round music; `$9F` on stages 4, 8, 12, 22, 26 | strong |
| `$85` `$86` `$94` | object `$94` | music zones inside rounds | strong |
| `$8A` | `$00AF0A` | player loses a try (observed: player state `$1F`, then `$D0` and the round music again) | strong |
| `$90` | `$0089F4` | object `$78` (DMA then music); song `$90` queues `$92` | strong |
| `$93` | `$000844` | object `$09` key | strong |
| `$99` | bosses `$CB $D4 $D9 $DB`, `$0014AC` exit sign, `$013E3A` | round/boss cleared | strong |
| `$9B` | `$010890` | final boss (witch) | strong |
| `$89 $9C $9D $9E` | bank-`$07` scenes (`$07AA9C`, `$07B7A4`, `$07A5B0`, `$07AD34`), `$00A1BA` | scene music; `$9E` observed in GameState `$2A` between the title and the first round | tentative |
| `$A0` | `$00CC48` | throw (beside the thrown-item creation) | strong |
| `$A2` | `$00C848` | jump start (`PlayerJumpStart`) | strong |
| `$A3` | `$009308` (`DamagePlayer`), `$00BD5E` | player hurt | strong |
| `$A6` | `$00CA72` | fell into a pit (`PitContact`) | strong |
| `$A8` | 11 enemy handlers | enemy defeated (observed in demo 1, 4 frames after a throw) | strong |
| `$B2` | 12 object handlers | heavy impact / landing objects | tentative |
| `$C0` | `$000C58`, `$000C72` (object `$0C`) | item picked up | strong |
| `$C1` | `$00979C` (mailbox) | pause | strong |
| `$C2` | object `$08` | up/down arrow block (input swap) | strong |
| `$C4` | `$009C84` | extra try at each 50,000 points | strong |
| `$C5` | `$0005D8` | block broken by a thrown item | strong |
| `$D0` | `$0097C6` and 8 scene sites | fade music out | strong |
| `$D1` | `$009C94`, `$009D22`, 2 scene sites, sound test | stop all | strong |

Other effect ids (`$A1 $A5 $A7 $A9`–`$AE $B0 $B1 $B3`–`$BF $C3 $C8`) have
their sites in `build/sound_events.txt`; most are single boss or enemy
actions.

Never requested: effects `$A4` (same data as `$A5`), `$AF`, `$BA`, `$C6`.
None of the 68000's sound writes and none of the queue commands in the
sound data produce them. Every song is requested.

## Register logs from the game (VGM) — confirmed

`tools/trace_analyser/sound_log.py` starts sound-test entries in the
hooked trace core (docs/build-and-verify.md) and records every YM2612
port write and PSG write with its master-clock time, written out as VGM
1.50 (`build/sound/`, game content, never committed). All 25 sound-test
entries record. Check of the log against the emulator's own audio output
(entry 0, song `$81`, 20 s): rendering the VGM with libgme (ffmpeg) and
comparing loudness envelopes (RMS per 50 ms) gives correlation 0.968
once libgme's trim of the 2.0 s of leading silence is aligned. This is
the reference for a data-driven sequencer model.

## Sequencer model — confirmed (FM key-ons)

`tools/assets/sound_sequencer.py` plays a song's FM and PSG tracks from
the ROM data alone, following the driver: per-track duration counters, notes,
rests, bare durations (re-strike; nothing while no frequency is set,
`loc_03D2`), the tempo multiplier, ties (`$E7`, `$E5`, tie mode `$ED`),
jumps, loops, calls, transposes, detune with the octave renormalisation
of `sub_03F9` (F-number kept in `$283`–`$508`), the first modulation step
when it falls in the key-on update (`$F0` with wait = speed = 1), and the
divider `$EE` (on the control track, where every byte below `$E0` is a
duration) that sets how many timer-A ticks separate music updates. PSG
tracks write their tone (table `$08C1` + detune, then modulation,
`sub_0385`) on every update except the first update of a rest without the
envelope flag (`sub_0EB7`; PSG `$EF` sets ix+8 bit 7) and the update where
the note cut `$E8` expires (`loc_0ECE`).

`tools/trace_analyser/sound_compare.py` compares it with the register log:
the music clock is the timer-A reload (`$27` with bit 4), a key-on is a
`$28` write with operator bits. Result over all 25 sound-test entries,
60 s each: **all 24,171 FM key-ons** match in timer-A tick, channel and
frequency word, and **all 205,356 PSG tone writes** match in tick and
both bytes. (Song `$81` is the options-screen music, so selecting entry 0
does not restart it; its capture starts mid-song and the comparison drops
model writes from before the capture.) Song `$90`'s control track reaches its stray jump
(`$80F2`) at update 3,824 and then pops an empty call stack at `$8107`;
the model stops that track there (the driver reads the track block's RAM
instead), with no effect on the notes in that window. Integration test
`test_sequencer_model_matches_game`.

Not covered yet: volumes and envelopes, voices, pan, FM frequency writes
after the key-on, key-off timing, PSG noise, and sound effects.

## Not done yet

* Extend the sequencer model to the full register stream (volumes,
  envelopes, voices, key-off timing, effects), then an offline FM/PSG renderer for
  the native port.
* Name the remaining effect ids from their sites (most are boss
  actions); confirm the tentative meanings in the emulator.

## Audio export — confirmed (rendered by the game's driver)

`tools/assets/export_audio.py` (`make extract`) writes every song (27 ids)
and effect (40 ids) as 16-bit stereo 44,100 Hz WAV to
`extracted/audio/` (git-ignored), with a manifest (lengths, leading
silence trimmed, SHA-256). Each id is started from the quiet options
screen by writing it to the Z80 mailbox (songs `$1C0C`, effects `$1C0A`,
as `PlaySound` does) and the emulator's audio output is recorded: songs
for 60 s (`--song-seconds`) or until 3 s of silence (`$8A`, `$92`, `$99`
and `$9C` end by themselves), effects until 1 s of silence. Effects `$B3`
and `$C8` (same data) never fall silent and are cut at 15 s. Output is
byte-identical between runs. Loop points are not exported. VGM logs of
the same sounds: `tools/trace_analyser/sound_log.py` (needs the trace
core).
