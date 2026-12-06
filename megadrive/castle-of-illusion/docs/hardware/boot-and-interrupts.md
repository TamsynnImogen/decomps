# Boot, main loop and interrupts

Milestone 1 analysis. Addresses are ROM offsets (= 68000 addresses for
ROM) or 24-bit bus addresses. Confidence levels per docs/methodology.md.
All of this was read from the generated disassembly; items marked
*verified* are also checked by tests.

This document supersedes the earlier `ROM-analysis.txt` (kept unchanged at
the project root). Every claim in that file was re-checked; see
"Differences from ROM-analysis.txt" at the end.

## Vectors — confirmed (tests/regression/test_rom_identity.py)

| Vector | Value | Meaning |
|---|---|---|
| 0 SSP | `$00FFFF00` | Stack grows down from `$FFFF00` |
| 1 Reset | `$000200` | `Reset` |
| 28 Level 4 | `$00D4C6` | `HBlankHandler` |
| 30 Level 6 | `$00CF92` | `VBlankHandler` |
| all other 60 | `$000200` | every exception restarts the game |

## Reset sequence

```
Reset ($000200)                                         confirmed
  if (ctrl ports $A10008.l or $A1000C.w nonzero) -> soft reset, skip to $000300
  hardware init $000212-$00029A (standard Sega start-up block):
     TMSS write if hardware version != 0
     24 VDP registers from $0002BC
     40-byte Z80 bootstrap from $0002D4 to Z80 RAM, Z80 reset pulse
     clear 64 KiB work RAM, CRAM, VSRAM; PSG silence ($9F/$BF/$DF/$FF)
     registers cleared, sr = $2700
$000300
  IO_VERSION -> ($FFFF0C).b; TMSS write if version & $0F
  if ($A1000D) bit 6 set -> $00038A           ; warm boot (see below)
  checksum ($000200..rom_end) == header word $18E ? else -> $0004CE
  cold-boot RAM: clear $FFFF00-$FFFFFF; ($FFFF04).l = 50000;
     ($FFFF08/$FFFF0A) = VDP reg 1 values $8134/$8174 (NTSC)
     or $813C/$817C (PAL: version bit 6 -> V30, 240-line mode)
$00038A (both paths)
  clear $FF0000-$FFFAFF and $FFFF40-$FFFFFF
     ($FFFB00-$FFFF3F survives a warm boot, including RandomSeed and $FFFF04)
  InstallRamVectors ($000438): 21 jmp stubs from $00044C -> RAM $FFFF60
  $00AC50: VRAM cleared by DMA fill; controller port control regs = $40;
     19 VDP registers from table $00ACC6
  LoadZ80Driver ($079EE0)
  MainLoop ($0003C2)
```

The warm-boot detection is **confirmed** statically: `$00AC50` writes `$40`
to `$A1000D` (TH as output), and `$00031A` tests bit 6 of the same register.
After the console's reset button the bit is still set, so the checksum and
the clearing of `$FFFF00-$FFFF3F` are skipped. The checksum failure path
at `$0004CE` re-initialises the VDP and fills CRAM (a coloured error
screen); its exact display is not yet documented.

`$FFFF04` (initialised to 50000, compared and updated at `$009858`) is
**tentatively** a top score that survives soft resets.

## Main loop — confirmed

```
MainLoop ($0003C2):
    d0 = GameState (word at $FFF300, a byte offset: 0, 2, 4, ...)
    jsr GameStateTable[d0]    ; 24 entries at $0003D8
    jsr WaitVBlank            ; $0095B8
    loop
```

Entries 12–19 of `GameStateTable` point at six-byte `jmp` trampolines
(`$000408`–`$00043E`) into the `$07A000` code bank.

Observed screens (Genesis Plus GX, power-on, scripted input; frame numbers
from that core):

| GameState | Seen at (no input) | Screen |
|---|---|---|
| `$00` | frames 58–64 | boot, black (after ~57 frames of ROM checksum) |
| `$02` | 64–274 | SEGA logo |
| `$04` | 274–340 | fade |
| `$06` | 340–4192 | intro story ("Once upon a mouse…", Vera City, Mizrabel), then the title screen ("Press Start Button") |
| `$08` | ~29 frames | fade after Start on the title |
| `$0A` | | options screen (difficulty, sound test, control); docs/input.md |
| `$12` | | copyright screen ("© 1990 The Walt Disney Company / Source codes © 1990 Sega") |
| `$1C` → `$1E` | 4192–4387 | setup before the demo; `$1C` also appears for one frame on the way from `$12` to the options |
| `$0C` → `$0E` | 4387–6166 | demo gameplay (a castle stage); also real play. `$0C` is the level load: V-interrupts off for ~80 frames (see below) |
| `$28` → `$2A` | | opening castle scene with story text, after Start on the options screen |
| `$20` → `$22` | | level loading |
| `$10` | 56 frames | room flip in level 1 round 2 (stage 7): touching object type 8 (`ObjInputSwapToggle`, `$00076A`) sets `$FFF442` and `InputSwapFlags` bit 0; `$00D6FA` then sets `$10`, the H-interrupt raster scene; afterwards the room is upside down and Up/Down are swapped (screenshots) |
| `$14` → `$16` | ~12,100 frames | ending (scene script 1), after `$2E`; then boot |
| `$18` → `$1A` | | game over: "GAME OVER / You must be brave and smart to save Minnie. Try again." (`CheckGameOver` `$009834`); then boot |
| `$24` → `$26` | | level complete: "LEVEL n COMPLETED", hi-score, score, clear/technical/secret bonus tally (`CheckLevelComplete` `$00981C`); then `$20` |
| `$2C` → `$2E` | | witch defeated: set at `$010ECA` by the final-room code after the stage-27 boss; then `$14` |

Transitions observed (`tests/integration/test_emulator_frames.py` covers
the no-input cycle):

* no input: `$00 $02 $04 $06` → demo `$1C $1E $0C $0E` → back to `$00`
  after ~1,630 frames of demo;
* Start in the first ~60 frames of `$06`: ignored;
* Start during the story: `$12` copyright screen; then either the demo
  (no input) or, on Start, `$1C` for one frame → `$08` → `$0A`;
* Start on the title: `$08` → `$0A` options;
* Start on the options: `$28` → `$2A` opening scene → `$20 $22` → `$0C $0E`.

All 24 states have now been reached and identified (`$10`, `$14`-`$1A`,
`$24`-`$2E` with tools/build/shift_test.py's `--chain`, `--ending`,
`--gameover`, `--clear` scenarios and a stage-7 teleport onto object 8,
2026-12-06).

## Frame synchronisation — confirmed

`WaitVBlank` sets `VBlankPending` (`$FFF400`) to 1, sets `sr = $2300`
(accepting levels 4 and 6) and spins until the flag is cleared.
`VBlankHandler` does its frame work only when `VBlankPending` is set,
then clears it. If the main loop has not finished (flag clear), the
handler only increments `LagFrameCount` (`$FFF370`) and returns.

Consequence for the native engine: one simulation step = one main-loop
pass = one serviced VBlank. On a lag frame, nothing in the VBlank work
list happens, including the RNG step and timers.

**Observed** over 3,600 frames from power-on (boot + intro): 3,505 frames
had exactly one serviced VBlank with exactly one RNG step; 3 were lag
frames (LagFrameCount +1, no RNG step); 90 frames had no serviced VBlank
at all (loading); no other code called `Random` in that period. This is
now a regression test (`tests/integration/test_emulator_frames.py`).

## VBlankHandler ($00CF92)

Order of operations on a serviced frame (all **confirmed**):

1. Save d0–d7/a0–a6; clear `VBlankPending`; read VDP status.
2. VSRAM[0..1] = `PlaneA_VScroll` (`$FFFA80`), `PlaneB_VScroll` (`$FFFAC0`).
3. VRAM `$AC00` (H-scroll table, line 0) = −`PlaneA_CameraX` (`$FFFA84`),
   −`PlaneB_CameraX` (`$FFFAC4`).
4. If `PaletteDirty` (`$FFF403`) bit 0: DMA 64 words `PaletteBuffer`
   (`$FFF780`) → CRAM 0, with the Z80 bus held.
5. If `$FF982C` bit 0: call `$00F1F0` (not yet analysed).
6. Branch on `VBlankMode` (`$FFF302`, 0–6) through the `bra.w` table at
   `$00D036`. The modes perform different DMA sets:

| Mode | DMA transfers (Z80 bus held around each) | Extra calls |
|---|---|---|
| 0 | sprites `$FFF500`→VRAM `$A800` ($280 bytes) | |
| 1 | same as 0 | `$00FA9A`, `$00D486` |
| 2 | sprites →`$B800`; H-scroll `$FFEC00`→`$BC00` ($400 bytes) | |
| 3 | as 2 while `$FFF40D` < 7; then a 9-way word-relative table at `$00D1D8` indexed by `$FFF40D` (which is reset to 0) | |
| 4 | sprites →`$A800`; then H-scroll `$FFEC00`→`$AC00` ($300 bytes) | `$00FA9A`, `$00D486` |
| 5 | `$00D486`, then as mode 0 | |
| 6 | none | |

7. Epilogue (`$00D446`): `Random` (`$00D506`); `$00AE4E` (not yet
   analysed); decrement `VBlankTimer` (`$FFF304`) if nonzero; increment
   `FrameCounter` (`$FFF306`); restore registers.
8. If `GameState == $10` and `RasterSceneActive` (`$FF981C`) ≠ 0: VDP
   register 0 = `$14` (enable H-interrupts). Then `rte`.

`LoadPlayerArt` (`$00D486`, **strong**): if `$FFF404` bit 0, copy 1 KiB
(32 tiles) of art for `PlayerObject` (`$FFDC00`; frame index at +`$30`,
pointer table `$016B80`) to VRAM `$0800`. That `$FFDC00` is the player is
**confirmed** in the emulator (docs/player.md).

## HBlankHandler ($00D4C6) — confirmed (static)

Used only by game state `$10` (`GameState10_RasterScene`, `$00FC50`). That
state's first frame sets `a3 = $FF9812`, `a4 = VDP_CTRL`, `a5 = VDP_DATA`,
fills per-line tables at `$FF9000` (plane A) and `$FF9180` (plane B), and
sets `VBlankMode = 6`.

```
HBlankHandler:
    VSRAM write @0
    VSRAM[0..1] = staged pair (a3)          ; values prepared on the previous line
    cursor = HBlankCursor ($FF9816)
    staged.B = (cursor + $180).w ; staged.A = (cursor).w ; cursor += 2
    if ++HBlankLine ($FF9810) > $C0:       ; unsigned
        VDP reg 0 = $04 (H-int off); HBlankLine = 0; cursor = $FF9000
    rte
```

So the effect is **per-line vertical scroll** (VSRAM), with a one-line
delay between a value being read and it reaching the VDP. The handler
saves only `a0` and relies on `a3`–`a5` staying loaded while H-interrupts
are enabled. That implies the state-`$10` code never changes those three
registers; this is **strongly inferred** and not yet verified by a trace.

Native renderer requirement: the classic renderer must accept a per-line
(V-scroll A, V-scroll B) table in original line coordinates, including the
one-line delay and the stop after `$C0` lines, rather than one scroll value
per frame.

## Z80 driver loading — confirmed

`LoadZ80Driver` (`$079EE0`), with the Z80 bus requested:

| ROM source | Z80 address | Size |
|---|---|---|
| `$0784B0` | `$0000` | `$EF0` |
| `$0793A0` | `$0F00` | `$880` |
| `$079C20` | `$1900` | `$2C0` |
| `$079F76` | `$1C00` | 15 |

then pulses Z80 reset and releases the bus. The 68000 writes sound
commands to Z80 RAM `$1C08`–`$1C13` (e.g. `$002430`, `$009786`,
`$079FB2`). The Z80 driver is disassembled and documented in
docs/sound.md.

## RNG — confirmed and verified

`Random` (`$00D506`): seed long at `$FFFF00`, zero replaced by `$2A6D3651`;
see `tools/reference/rng.py` and `native/engine/src/rng.rs`. Verified by
executing the ROM routine on an emulated 68000 for more than 2000 seeds
(`tests/regression/test_routines.py`). It is advanced once per serviced
VBlank and by game code.

## Emulator notes

Genesis Plus GX (libretro) stores work RAM with the bytes of each word
swapped; `libretro_host.py` detects this from the stack contents and
converts. The ROM checksum loop takes about 57 frames after power-on.

## Differences from ROM-analysis.txt

* All addresses, the checksum procedure, the main dispatch loop and the
  HBlank read order in `ROM-analysis.txt` were confirmed.
* Its description of the reset test ("initialize if both are zero") is
  right, but the purpose (warm-boot detection via the port-control
  registers, which `$00AC50` later sets) was not recorded.
* "Region field US": the field actually contains the two characters `U`
  and `S`; `S` is not a standard region code. The serial field reads
  `Gk 00001015-00` (not the usual `GM`).
* It called the HBlank feature a "pair of scroll values"; they are
  **vertical** scroll values (VSRAM), not horizontal ones. The horizontal
  per-line table is a separate DMA (`$FFEC00` → VRAM `$BC00`/`$AC00`)
  used by VBlank modes 2–4.
* The VBlank frame-work dispatcher was described as "a table of relative
  branches"; it is 7 `bra.w` entries at `$00D036` selected by
  `VBlankMode`, documented above with each mode's DMA set.

## Level load without VBlank — confirmed (instruction trace)

Traced in the forest (`tests/integration/test_insn_trace.py`): in the
second frame of GameState `$0C`, `$0095D2` writes register 1 = `$8134`
(display off) and `LoadVDPRegisterTable` (`$00ACB6`) then writes `$8114`
from its table (display and V-interrupt off). For the next ~80 frames
VBlankHandler is never entered although the CPU's interrupt mask is 3;
the time is spent in the Nemesis decoder (`$07FC30` loop). `$00964A`
writes `$8174` (display and V-interrupt on) when play starts (`$0E`).
So `FrameCounter`, `VBlankTimer` and `Random` do not advance during a
level load.
