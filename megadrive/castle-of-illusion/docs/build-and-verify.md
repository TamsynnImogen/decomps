# Build and verification procedures

## Environment

Linux, Python ≥ 3.11 (tomllib), Rust ≥ 1.75, GNU make.

```sh
make setup
```

`tools/build/setup_toolchain.sh` provides, without root:

| Tool | Purpose | Source |
|---|---|---|
| `m68k-linux-gnu-as/ld/objcopy` 2.46 | rebuild the ROM from source | Fedora `binutils-m68k-linux-gnu` RPM unpacked into `build/toolchain/` (Debian/Ubuntu: `apt install binutils-m68k-linux-gnu`) |
| capstone 5 | independent 68000 decoder for cross-checking | pip, in `build/venv` |
| unicorn 2 | execute single ROM routines | pip |
| pytest | tests | pip |

Override the assembler location with `COI_BINUTILS_PREFIX`, e.g.
`COI_BINUTILS_PREFIX=/opt/cross/bin/m68k-elf-`.

The ROM is found via `--rom`, `$COI_ROM`, or the default filename at the
project root, and must match a SHA-256 listed in `tools/common/rom.py`.

## Matching rebuild (`make disasm`)

1. Trace the ROM using `analysis/symbols.toml`.
2. Probe build: each instruction is followed by an assembly-time size
   assertion, so any instruction GNU as would assemble to a different
   length is found in one pass.
3. Final build → link at 0 → flat binary `build/coi.bin`.
4. Byte comparison with the ROM. Instructions inside any differing region
   are demoted to raw `.short` words and the build repeats.

The report gives the instruction count, how many needed raw fallbacks (now
0), coverage, tables, unresolved indirect jumps and analysis problems; it
is also written to `build/disasm_report.json`.

GNU as behaviours the emitter works around (all verified by experiment):

| Source form | GNU as would emit | Emitter writes |
|---|---|---|
| `(0,An)` | `(An)`, 2 bytes shorter | `(0.w,An)` |
| `move.l #small,Dn` | `moveq` | no workaround needed so far: no such instruction exists in the traced code. If one appears, the probe build catches it and emits raw words (counted in the report) |
| `jsr label` | PC-relative | `jsr (label).l` / `(label).w` / `(label,pc)` as encoded |
| `add.w #1,d0` | `addq` | `addi.w` (explicit) |
| bare number in `(x,pc)` | displacement, not target | always a label or `rom_start+0x…` |
| `link a6,#$FFF0` | error | signed `#-16` |
| `dbcc` | relaxable fragment | size check skipped in the probe; final comparison still covers it |

## Comparing images (`make verify`)

```sh
tools/binary_compare/compare.py REFERENCE CANDIDATE --map build/coi.map.json
```

Prints sizes, SHA-256, `IDENTICAL` or the number of differing bytes, the
match percentage, the first differing offset and each differing region
with the labelled ROM regions it overlaps. `--json` for machine use. Exit
status 0 = identical.

## Routine verification

`tools/trace_analyser/routine_runner.py` runs one ROM routine on an
emulated MC68000:

```python
r = RoutineRunner(rom.data)
r.write_u32(0xFFFF00, seed)
res = r.call(0x00D506)          # returns registers, instruction count, I/O
```

Work RAM is aliased at `$00FF0000` and `$FFFF0000`; VDP/Z80/IO ranges are
mapped and every access is logged (`res.io`). There is no VDP, Z80 or
timing model. Tests: `tests/regression/test_routines.py`.

## Tests

| Suite | Needs | Checks |
|---|---|---|
| `tests/unit` | nothing (GNU as for the round trip) | decoder encodings and rejects, gas round trip of every instruction class, comparison tool, checksum |
| `tests/regression/test_rom_identity.py` | ROM | hashes, header, checksum, vectors |
| `tests/regression/test_matching_build.py` | ROM + binutils | byte-identical rebuild, no analysis problems; capstone agreement on all traced instructions |
| `tests/regression/test_routines.py` | ROM + unicorn | RNG model vs ROM (1000+ seeds), shared RNG vector file, fill routines |
| `tests/integration/test_emulator_frames.py` | ROM + libretro core | cold boot, RNG once per serviced VBlank, game-state order, player slot, gravity/friction vs recorded frames |
| `native` (`make native-test`) | Rust | fixed point, RNG vs the same vectors, timestep, input, replay, mods, player physics vs recorded frames |

## Full-system traces (libretro core)

`tools/trace_analyser/libretro_host.py` loads a Mega Drive libretro core
directly (ctypes, no RetroArch GUI) and gives deterministic power-on
runs with scripted input, per-frame work RAM (converted to 68000 byte
order), PNG frame capture and save states. Core lookup: `--core`,
`$COI_LIBRETRO_CORE`, then `~/RetroArch/cores/genesis_plus_gx_libretro.so`
(RetroArch's download folder). Tested with Genesis Plus GX.

```sh
tools/trace_analyser/frame_trace.py --frames 600 \
    --watch GameState:w,FrameCounter:w,RandomSeed:l --changes
```

Limits: per-frame granularity only (libretro has no CPU trace or
breakpoint API), and frame numbers are specific to the core.
Screenshots and traces are game content: they go to `build/` and are
never committed.

Tests: `tests/integration/test_emulator_frames.py` (skips without a core).

### Instruction-level traces

`tools/build/setup_gpgx_trace.sh` builds Genesis Plus GX (pinned
revision) with its `HOOK_CPU` option and two local changes (export
`set_cpu_hook`/`m68k_get_reg`; declare `cpu_hook` extern so it links) into
`build/cores/gpgx_trace_libretro.so`. `tools/trace_analyser/insn_trace.py`
installs a hook on a `LibretroHost` running that core: every executed PC,
optionally the registers before each instruction and every 68000 bus
read/write (width in bytes), while enabled; full speed otherwise
(~11,000 instructions per gameplay frame; ~0.1 s per traced frame).

The hooked core is checked against the reference core: identical work
RAM after every frame for 1,500 frames, traced or not
(`tests/integration/test_insn_trace.py`, skipped if the core is absent).

```sh
tools/trace_analyser/insn_trace.py coverage --all-stages --frames 3000 \
    --out build/insn_coverage.json
tools/disassembler/function_levels.py      # adds executed counts
```

Result (scenario + stages 0–27, 3,000 frames each): 12,096 of the 20,121
statically traced instructions (58% of code bytes, 957 of 1,613
functions) executed; **no** executed ROM instruction is missing from the
static analysis.

## Reference runs

Recordings of the original game for the native engine to be compared
against (M7), frame by frame.

* **Scenarios** (`tests/fixtures/reference_scenarios.json`, committed):
  - the attract mode from power-on (6,400 frames);
  - a forest run, walking and jumping right until the player dies
    (2,400 frames);
  - a forest move set: walk, turn, crouch, throws, jumps, the bounce
    stance (900 frames);
  - the forest boss fought by the `boss_fight.py` driver up to the round
    end (4,000 frames);
  - the final boss with the player standing still (3,000 frames);
  - every stage's first 600 frames with no input (28 runs).

  A scenario gives its start (power-on, or a stage started the way
  `boss_fight.reach` does) and its input, as runs of frames and buttons.
  It can also ask for keep-alive writes or a driver.
* **Recordings** (`make reference` → `build/reference/NAME.jsonl.gz`,
  never committed). One JSON line per frame with:
  - the buttons held and the RAM writes made before the frame (driver
    teleports and keep-alive values, so a replay needs no driver);
  - the game state, stage, frame counter, RNG seed and camera;
  - score, POWER, tries, items and the invincibility timer;
  - the player slot and every live object slot (type, flags, state,
    animation, 16.16 position and velocity).

  The format is described in `reference_runs.py`.
* **Digests** (`tests/fixtures/reference_hashes.json`, committed): the
  SHA-256 of each recording. They depend on the ROM and on the reference
  core. `make reference-check` re-records everything (about 20 s) and
  compares. `tests/integration/test_reference_runs.py` re-records three
  scenarios and tests the comparison tool. Recording twice in fresh
  processes gave identical digests for all 33 runs.
* **Comparing** (`tools/trace_analyser/reference_diff.py REF OTHER`): for
  each field, the first frame where another run (e.g. the native engine
  replaying the same input and writes) differs, and how many frames
  differ.

Limits: the recordings sample RAM once per frame, after the frame. They
hold no VDP state (VRAM, sprites, scroll tables) and no audio; those are
compared with the existing frame and sound tools. A different emulator
core or core version can change the digests even when the game is the
same.
