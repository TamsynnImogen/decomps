# Methodology and evidence levels

## Confidence vocabulary

Every name in `analysis/symbols.toml` and every claim in `docs/` uses one of:

| Level | Meaning | Typical evidence |
|---|---|---|
| **confirmed** | Behaviour established end to end. | Complete static read of the code path with all inputs accounted for; or execution of the routine (routine runner / emulator trace) matching a model. |
| **strong** | Strongly inferred; one link not yet checked. | Static read of the routine, but the meaning of an input or a caller is inferred. |
| **tentative** | Plausible working label. | Pattern or context only. |
| **unknown** | Exists; purpose not known. | Bytes reached by tracing only. |

A name says what the code was *observed* to do (e.g. `GameState10_RasterScene`),
not what it is assumed to be in the game ("TitleScreen") until that is seen.

## Code levels

Distinguish, in PROGRESS.md and in reports:

1. **Raw** – bytes preserved, classification unknown (`.byte` in the source).
2. **Disassembled** – reached by tracing; emitted as instructions.
3. **Annotated** – named, with a note in `symbols.toml`.
4. **Understood** – behaviour documented in `docs/`.
5. **Verified** – a test checks the behaviour (routine runner or trace).

A byte-identical rebuild proves only that levels 1–2 are lossless.

## Static analysis

* Code is found by recursive traversal from the vectors, symbols marked
  `code`, and jump tables. Linear sweeps are never used, so data is not
  mistaken for code; the cost is lower coverage until tables are found.
* Indirect flow is resolved only from evidence:
  * manually declared `[[jump_table]]`s, bounded by evidence (the next
    known code, the table size implied by a range check, etc.);
  * automatic patterns, each tagged `auto:<pattern>` in the output:
    `jmp (tbl,pc,Dn)` into a run of `bra.w`; `move.w (tbl,pc,Dn),Dm` +
    `jmp (tbl,pc,Dm)`; `lea tbl,a1` + call to a declared
    `[[dispatch_helper]]`. Auto tables end at the lowest target above the
    table, at known bytes, or at an implausible value.
* Table entries that are not code (unused ids) are listed in `skip` with a
  reason, not silently dropped.
* The analyser refuses overlapping instructions and reports them; a clean
  run has zero problems.

## Dynamic analysis

* `tools/trace_analyser/routine_runner.py` executes single routines on an
  emulated MC68000 (Unicorn) with ROM and aliased work RAM. Good for pure
  routines: RNG, maths, copies, decompression, table walks.
* `tools/trace_analyser/libretro_host.py` runs the whole game in a
  libretro core (Genesis Plus GX) from power-on with scripted input and
  reads work RAM every frame. Good for state over time: game states,
  object slots, physics, frame sync. A finding counts as **confirmed** when
  a static reading and a recorded run agree, and the run is a test.
* Instruction-level traces (who wrote a variable, exact interrupt timing)
  still need a debugger-equipped emulator.

## Relocatability (shift test)

A byte-identical rebuild proves the source reproduces the ROM, not that it
is *understood*: a pointer left as a plain number still assembles to the
right bytes. The shift test checks that every address the game uses is
symbolic.

* `tools/build/shift_test.py --at ADDR [--pad 4] [--stage N]` emits the
  source with `pad` zero bytes inserted before ADDR, assembles and links
  it, fixes the header's ROM-end and checksum (the boot code verifies them
  at `$00032A`), then runs the original and the padded ROM in the emulator
  with the same input and compares **video and sound** of every frame.
  Without `--stage` the scenario is power-on, attract (title, intro,
  three demos), then a new game played holding right with jumps and
  throws. With `--stage N` a new game is started with `Stage` forced and
  the player kept alive by RAM writes (writes depend only on RAM, never on
  ROM addresses, so both runs get identical treatment).
* Padding only tests pointers whose target lies after it, so the test is
  run at several places: `$0004FA` (just after the header and boot code),
  `$079EE0` (after the sound banks), and others.
* Padding must not be executed: a position right after `rts`/`bra`/`jmp`
  or in data. Executed zeros (`ori.b #0,d0`) change timing, not addresses.
* The boot checksum loop runs 2 more iterations per 4 bytes, so interrupts
  land a few cycles later; interrupted values on the stack differ while
  everything else matches. `shift_ramdiff.py` ignores the stack area.
* ROM size is behaviour: appending 4 bytes to the unmodified ROM changes
  the sound output. The end-of-ROM `$FF` padding is therefore emitted as
  `.balign 0x80000` and absorbs code growth.
* The sound banks are reached through the Z80 bank window (32 KiB
  granularity), so the filler before `$070000` and `$078000` is emitted as
  `.balign 0x8000`. `Z80MailboxInit`'s bank bytes cannot be computed from
  a label by GNU as; `shift_test.py` checks them after linking, as it does
  `lo16` table entries (low words of bank-`$07` addresses).

Tools for chasing a failure:

* `shift_bisect.py [--stage N] [--lo A --hi B] [--data]` bisects the
  padding position to bracket the target of a stray pointer (`--data` also
  tries object starts inside data).
* `shift_ramdiff.py SHIFTED.bin --at ADDR` reports the first frame where
  RAM differs other than by moved pointers, with both stacks: the stack
  shows which routine took a different path.
* `find_refs.py LO HI [--word]` lists every long (or word) in the ROM with
  a value in a range, marking code, jump tables and declared tables.
* `find_ptr_tables.py` proposes long-pointer tables from code that indexes
  them (`lea` + indexed `move.l`).

Declarations in `analysis/symbols.toml` that make data relocatable:
`[[data_table]]` (fields `u8 u16 u32 ptr32 ptr32_flag addr32 ptr16 off16
lo16`), `[[pointer_operand]]` (an instruction pattern whose immediate is a
pointer), `[[pointer_imm]]` (one instruction), `[[imm_difference]]` (an
immediate that is the distance between two labels, with an optional
`same_as` assertion) and `[[fill_align]]`.

## Decoder verification

The 68000 decoder (`tools/disassembler/m68k.py`) is checked three ways:
known encodings; a GNU as → decode → render → GNU as round trip covering
every instruction class; and agreement with capstone on every traced
instruction in the ROM (length and mnemonic).
