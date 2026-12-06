# CLAUDE.md

Follow AGENTS.md (shared rules). This file adds Claude Code specifics.

## Orientation

* Status and next steps: PROGRESS.md, then ROADMAP.md.
* The generated disassembly (`disassembly/m68k/generated/coi.s`) is large
  (~60k lines). Search it with grep for a label or `| 00ABCD` address
  comment rather than reading it whole.
* `build/disasm_report.json` lists coverage, unresolved indirect jumps and
  analysis problems from the last `make disasm`.

## Environment on this machine

* No root. GNU binutils for m68k are unpacked in `build/toolchain/` by
  `tools/build/setup_toolchain.sh`; Python tools run from `build/venv`.
* RetroArch's Genesis Plus GX core is at `~/RetroArch/cores/`.
  `tools/trace_analyser/libretro_host.py` / `frame_trace.py` drive it
  headlessly (per-frame RAM, input, screenshots, save states; ~thousands
  of frames/s). Single routines: `routine_runner.py` (Unicorn).
  Instruction-level traces: `insn_trace.py` with the hooked core from
  `tools/build/setup_gpgx_trace.sh` (docs/build-and-verify.md).
* To look at a screen, save a PNG under build/ and Read it; never commit.
* SDL3 is built locally into build/sdl3 by `tools/build/setup_sdl3.sh`
  (no root); `make native-test-all` needs it.

## Habits that matter here

* Before claiming a finding, cite the instruction addresses. Use the
  confidence vocabulary from docs/methodology.md exactly.
* After editing `analysis/symbols.toml`, rerun `make disasm`; a typo in a
  table bound shows up as an analysis problem or a non-identical build.
* GNU as quietly re-encodes some forms (moveq for move.l #small, (An) for
  (0,An), PC-relative for jsr label). The emitter avoids them; if a new
  pattern appears, the build reports it as a raw fallback: fix the
  renderer rather than accepting raw words.
