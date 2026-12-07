# Agent instructions (all coding agents)

Shared rules for any agent working in this repository (Claude Code, Codex,
local agents). Claude-specific notes are in CLAUDE.md. Read README.md,
PROGRESS.md and docs/methodology.md before substantial work.

## Hard rules

1. **Never modify the original ROM.** Tools open it read-only via
   `tools/common/rom.py`, which also checks its SHA-256.
2. **Never commit proprietary content**: the ROM, anything under
   `build/`, `extracted/`, `disassembly/*/generated/`, emulator traces of
   real runs, or any file that embeds ROM bytes. `.gitignore` covers the
   known paths; check `git status` before every commit.
3. **Never fabricate findings.** Every name or claim carries a confidence
   level (confirmed / strong / tentative / unknown, defined in
   docs/methodology.md) and, where possible, the address that shows it.
4. **Keep the rebuild byte-identical.** After any change to the analyser,
   emitter or `analysis/symbols.toml`, run `make disasm` and confirm
   `IDENTICAL`. Run `make test` and `make native-test`.
5. Bytes preserved by the rebuild are not "reverse engineered". Report code
   as understood only when its behaviour is documented, and as verified only
   when a test checks it (e.g. `tests/regression/test_routines.py`).
6. **Keep the faithful game separate from enhancements** (user decision,
   2026-12-07). Modern features (M8: widescreen, HD, audio replacements,
   scripting, custom levels) live under `enhanced/`, never in `native/`,
   `disassembly/`, `analysis/` or `tools/`. They build on the faithful
   crates as dependencies. A change to a faithful crate is allowed only to
   add an extension point that is off by default and leaves the faithful
   game unchanged (`make native-test-all`, including the frame-snapshot
   and sound tests, must pass unchanged). The tag `coi-m7` marks the clean
   faithful version.

## Where knowledge lives

| What | Where |
|---|---|
| Names, tables, RAM mirrors, dispatch helpers | `analysis/symbols.toml` (single source of truth) |
| Subsystem write-ups | `docs/` (hardware, memory map, objects, engine, modding) |
| Status, open problems, test results | `PROGRESS.md` |
| Milestones and dependencies | `ROADMAP.md` |
| Executable models of verified routines | `tools/reference/` |

Do not hard-code addresses in tools; add a symbol instead.

## Workflow

```sh
make setup        # once: local m68k binutils + venv (capstone, pytest, unicorn)
make disasm       # regenerate + rebuild + byte-compare
make test         # Python tests (ROM-dependent ones skip without the ROM)
make native-test  # Rust tests
```

Adding knowledge:
1. Read the generated source (`disassembly/m68k/generated/coi.s`).
2. Add or refine entries in `analysis/symbols.toml` with confidence + note.
3. For a jump table the tracer missed, add a `[[jump_table]]` (bounded by
   evidence, with `skip` for entries that are not code) or a
   `[[dispatch_helper]]` if a shared routine takes the table in a register.
4. `make disasm`: must stay IDENTICAL with no analysis problems.
5. If you can execute it, verify it: write a reference model in
   `tools/reference/` and a test that runs the ROM routine with
   `tools/trace_analyser/routine_runner.py`; for behaviour over time,
   record it in the emulator (`tools/trace_analyser/frame_trace.py`) and
   add a scenario to `tests/integration/`.
6. Update PROGRESS.md (verified vs unverified) and the relevant doc.

## Style

* Python: stdlib only in tools, except the optional verification packages
  `capstone` and `unicorn`. Tests use pytest and skip cleanly when the ROM or
  toolchain is absent.
* Rust: keep the engine core dependency-free; gameplay code must not know
  about Mega Drive hardware. Preserve original numeric behaviour (wrapping,
  fixed point) and cite the ROM address it comes from.
* Commit in coherent milestones with descriptive messages.
