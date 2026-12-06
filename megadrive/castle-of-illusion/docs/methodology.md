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

## Decoder verification

The 68000 decoder (`tools/disassembler/m68k.py`) is checked three ways:
known encodings; a GNU as → decode → render → GNU as round trip covering
every instruction class; and agreement with capstone on every traced
instruction in the ROM (length and mnemonic).
