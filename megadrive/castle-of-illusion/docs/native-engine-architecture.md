# Native engine architecture

Status: the whole game runs natively. Its 68000 code is translated to
Rust from the user's ROM (below, "Translated code") and reproduces every
frame of the 33 recorded reference runs; the player object is also
hand-translated (coi-gameplay) and runs in place of the generated
routine with the same results ("Game state", "Verifying translated
routines").

## Principles

1. **Behaviour first, hardware never.** Gameplay code is a reimplementation
   of the original's *behaviour* (documented in docs/, verified by
   tests), not an emulation of the 68000, VDP or Z80. It must not know
   about VRAM, DMA or interrupts. Revised for M7 (user decision,
   2026-12-07): until a routine is hand-translated, the game runs on
   code translated mechanically from the ROM, which does see the VDP
   ports; `coi-recomp` holds that code and the small machine model it
   needs, and `coi-gameplay` stays free of hardware.
2. **Original numerics.** 16.16 fixed point, 68000 wrapping, original RNG
   and update order, so recorded inputs give the same results.
3. **Logical vs presentation.** Simulation works in original pixel units
   on a logical playfield; renderers map that to any resolution, aspect
   ratio and asset set. HD assets never change collision or positions.
4. **Deterministic fixed step.** One simulation step = one original
   serviced frame (NTSC ≈ 59.92 Hz, PAL ≈ 49.70 Hz); rendering is
   decoupled and may interpolate.
5. **Data-driven and moddable.** Game definitions, levels and assets load
   through the mod overlay; built-in content is the asset cache generated
   from the user's ROM.
6. **Faithful and enhanced kept apart** (user decision, 2026-12-07). The
   decomp and the faithful native game (`native/`: `coi`, verified
   against the original frame by frame) are never edited for an
   enhancement. Enhancements live in their own Cargo workspace,
   `enhanced/`, which depends on the faithful crates by path and builds
   its own binary; the faithful `coi` stays as it is, so there is always
   a clean version to go back to (git tag `coi-m7`). Where an enhancement
   needs to change behaviour, it uses an extension point in the faithful
   crates (an override table entry like `OVERRIDES`, a host hook like
   `rt::Event`, a render hook), added off by default and proven inert by
   the existing tests.

   ```
   enhanced/                 (planned, M8)
     Cargo.toml              workspace; path deps on ../native/*
     frontend/               binary `coi-enhanced`: settings, mods, enhancements
     widescreen/             wider presented view, camera override
     render/                 HD / filtered presentation
     audio/                  replacement music and effects
     scripting/              Lua
   ```

## Workspace (`native/`)

| Crate | State | Responsibility |
|---|---|---|
| `coi-engine` (`native/engine`) | **started** | fixed point, RNG, timestep, input, replay/divergence. No dependencies. |
| `coi-modding` (`native/modding`) | **started** | manifests, versions, dependency resolution, load order, asset overlay, profile |
| `coi-gameplay` (`native/gameplay`) | **started** | game state (work RAM image), player (translated), collision, camera, objects, levels; depends only on `coi-engine` (tests also use `coi-assets` to find the ROM) |
| `coi-recomp` (`native/recomp`) | **started** | the game's 68000 code translated from the user's ROM (generated into build/, never committed), the machine model it runs on (registers, bus, VDP ports and memories, joypad, interrupts at WaitVBlank), hand-written overrides, frame replay against the original |
| `coi-assets` (`native/assets`) | **started** | ROM validation (SHA-256), format decoders, asset cache build/validate/rebuild |
| `coi-render` | planned | renderer abstraction + classic/enhanced/HD modes |
| `coi-sound` (`native/sound`) | **started** | the game's own Z80 sound driver on a Z80 interpreter with T-state timing, its memory map (RAM, bank register, 68000 ROM window), YM2612 and PSG synthesis; see "Sound" |
| `coi-audio` | planned | replacement streams and mixing for mods (the original's sound is `coi-sound`) |
| `coi-platform` (`native/platform`) | **started** | window, framebuffer presentation, input devices, audio device (SDL3, hand-declared FFI) |
| `coi` (binary, `native/frontend`) | **started** | frontend: window, fixed-step loop, round viewer; later configuration and mod manager UI |

```
platform ──► render, audio ──► gameplay ──► engine
     │                              ▲
     └──────────► assets ◄── modding┘
```

## Game state

Decision (M7): the simulation state **is the original's 64 KiB work RAM
image** (`coi_gameplay::state::Ram`, $FF0000-$FFFFFF in 68000 byte
order) with named accessors (`state::addr`, `state::obj`), and gameplay
routines are **hand-translated from the disassembly** into ordinary Rust
functions, one per ROM routine, named after it. Tables (animations, hit
boxes, start positions, palettes) are read from the user's ROM at run
time, never copied into the repository.

Why: it keeps principle 2 exact by construction (every field has the
original's width, wrapping and layout), lets any recorded or saved RAM
state of the original be loaded and stepped, and makes every routine
testable byte for byte against the ROM (next section). It is still not
an emulator: there is no CPU, VDP, DMA or interrupt model, and the
translated code is structured Rust (loops, matches, named fields), not
an instruction interpreter.

Where the original's result depends on stale register contents the
translation models just that register. The only such place so far:
the player animation compares at $00C4D6 and $00C522 compare a word of
d1 after loading only a byte into it, so bits 8-15 are left over from
earlier code (usually a platform box coordinate from $0091A6).
`Game::d1` follows d1 through the routines that can run before those
compares in the same call; the fuzzed cases include states where it
matters (removing it makes 117 recorded cases differ).

Paths not translated yet call `Game::untranslated(name)`; the caller can
see that the call is incomplete.

## Verifying translated routines

`make routine-cases` (tools/trace_analyser/routine_cases.py) builds test
cases for a routine:

* **Recorded**: every reference scenario is replayed in the emulator; for
  each in-round frame, the RAM after the previous frame (with that
  frame's joypad bytes) is an input state.
* **Fuzzed**: recorded inputs with the fields the routine reads
  perturbed (state, animation, velocities, input, flags), the player put
  on map blocks of the rarer collision types and on platform objects.

The expected output of each case is the RAM the **ROM routine** leaves
when executed on that input in Unicorn (routine_runner.py; PlaySound
and, for `player_body`, the camera are stubbed). `native/gameplay/tests/
routine_cases.rs` runs the translation on every case and requires
identical RAM. The generator also writes `build/m7/ROUTINE.coverage.json`:
which statically reachable ROM instructions the cases executed, so the
paths that are *not* yet compared are known.

Unicorn decodes memory-form ASL/ASR/LSL/LSR wrongly (arithmetic vs
logical taken from the addressing-mode bits); routine_runner executes the
one such instruction in the ROM, $00BD7A, itself (tests/unit/
test_routine_runner.py). It was found because the fuzzed cases disagreed
with the translation there.

Status (2026-12-07), routine `player_body` (PlayerHandler $00AEA2 without
the camera $00F6E4): see PROGRESS.md for the current counts.

## Translated code

Decision (M7, chosen by the user over hand-translating all ~19,500
instructions first): `make recomp` (tools/recomp/gen_rust.py) translates
every routine the analyser knows into Rust, from the user's ROM, into
build/recomp/coi_recomp.rs. Like the disassembly listing it is derived
from the ROM, so it is git-ignored and never distributed; `coi-recomp`
compiles it in when it exists (build.rs) and builds without it otherwise.

The translation is static: each instruction becomes Rust statements on
the registers and condition codes in `rt::M`; a routine is a function
looping over its basic blocks. `jsr`/`bsr` push the return address into
the 68000 stack in work RAM, so RAM stays byte-identical to the
original, and call the target; a callee that returns somewhere else
(dropped or replaced return addresses) makes its callers return that
address up to the top-level loop, which dispatches it. Computed jumps,
jump tables and the RAM vector stubs at $FFFF60 go through `dispatch`.

There is no instruction decoder and no cycle timing. Time is counted in
frames: a frame ends when the game waits for VBlank (WaitVBlank,
$0095B8, which also reports the end of a frame's logic to the host) or
after `rt::STEPS_PER_FRAME` (14,360) translated instructions, whichever
comes first (`M::end_frame`). The rate is measured from the original's
two long loads in the attract recording (1,264,063 steps in 88 frames,
1,234,520 in 86). At a frame's end the VBlank interrupt becomes pending;
it is taken at the next loop back edge where the 68000's mask allows it,
so frames pass during loads while the game masks VBlank, as on the
console. With this the native loads last 88, 10, 86 and 5 frames where
the original's last 88, 11, 86 and 7 (attract recording). The VDP model
(`vdp.rs`) implements the ports, memories, registers and DMA (68000
transfer, fill, copy) without timing. Sound: see "Sound" below.

Hand-written code replaces generated routines through `OVERRIDES` in
gen_rust.py: WaitVBlank (the frame hook) and PlayerHandler ($00AEA2),
which runs coi_gameplay::player when `M::native_player` is set and the
generated routine otherwise. Replacing more routines this way is how the
generated code shrinks over time.

### Verification: frame snapshots

`make frame-snapshots` (tools/trace_analyser/frame_snapshots.py) replays
the 33 reference scenarios in a Genesis Plus GX core with a breakpoint
hook (tools/build/setup_gpgx_trace.sh) and stores, at every WaitVBlank
entry, the 68000 registers, work RAM, VRAM, CRAM, VSRAM, VDP registers
and Z80 RAM (build/m7/frames, git-ignored). WaitVBlank is used rather
than the libretro frame boundary because a libretro frame ends while the
game is part-way through its next frame's logic; at WaitVBlank a frame's
logic is complete, which the translated code reproduces exactly.

native/recomp/tests/frames.rs (and the `coi-replay` tool) start the
translated game from the first snapshot of each recording, feed the
recorded joypad, and require every later snapshot to match: registers,
RAM, VRAM, CRAM, VSRAM and VDP registers. Two things are left out and
counted separately: Z80 RAM (the replays start from a snapshot, which
does not hold the Z80's registers, so the Z80 is not run in them) and
timing-only RAM: LagFrameCount ($FFF370) and the dead stack below the
stack pointer. Both depend on how many 68000 cycles a long load takes
(the original runs some loads across several frames without WaitVBlank;
the VBlanks that arrive meanwhile only count lag frames and push return
addresses), which the frame-rate estimate above approximates but does
not reproduce exactly.

Result (2026-12-07): all 33,129 compared frames of the 33 recordings are
identical, with the generated player and with the hand-translated one
(the latter without comparing registers: it does not reproduce the
values PlayerHandler leaves in them, and nothing in the recordings reads
them).

## Frame model

```
loop:
    frames = timestep.advance(host_elapsed)     # integer-exact
    repeat frames:
        input = platform.poll()  (or replay.next())
        gameplay.step(input)                    # == one MainLoop pass + VBlank work
        rng/timers follow VBlankHandler epilogue order
    render(previous_state, current_state, timestep.alpha())
```

Lag frames: the original drops VBlank work when the main loop overruns.
Measured over the 33 recordings (frame_snapshots.py): every frame of
play has its WaitVBlank; frames without one occur only during loads
(level start, level complete, game-state changes in the attract
sequence), where the VBlanks only increment LagFrameCount. The
translated game therefore reproduces gameplay without cycle timing; load
durations are estimated (see "Translated code") and LagFrameCount is not
reproduced exactly.

## Sound

The original's sound comes from its own Z80 driver (docs/sound.md), so
the native game runs that driver: `coi-sound` interprets Z80 instructions
with their documented T-state counts, because the driver's timing is
part of its behaviour (it polls the YM2612's timers A and B rather than
following the video frame). Around it: 8 KiB Z80 RAM, the YM2612 ports,
the bank register at $6000 and the 68000 ROM window at $8000, the PSG at
$7F11, and the Z80 interrupt for about one scan line at each VBlank. The
YM2612 (`ym2612.rs`) and PSG (`psg.rs`) are written for this project
after the chips' documented operation, with the chip constants published
with MAME's fm.c; SSG-EG is not modelled (the driver writes only 0 to
$90-$9E in every recording). Time is in master clocks: the Z80 at
master/15, one YM2612 sample per 1,008 (about 53,267 Hz), the PSG divider
every 240.

The 68000 side is not cycle-timed, so the Z80 is run lazily: when the
68000 touches the Z80 (its RAM, bus request, reset), the Z80 and chips
are brought up to the 68000's estimated time, the last frame's start plus
the instructions executed since times `rt::MCLK_PER_STEP` (63, one frame
of master clocks over `STEPS_PER_FRAME`); at each frame's end they run to
the frame boundary. A sound command therefore reaches the driver at an
estimated point within its frame.

Verification:

* Register writes (native/recomp/tests/sound.rs, `coi-sound-check`):
  frame_snapshots.py also records every YM2612 and PSG write the original
  makes (NAME.sound, from the hooked core's Z80 write callback). The
  attract recording (power-on, title, intro, demo play; 6,196 frames) is
  run from reset with the sound system on, and the register writes
  (timer reloads excepted) are aligned in order: 2026-12-07, YM2612
  58,856 of 62,668 original writes matched in order (93.9%), PSG 57,992
  of 58,828 (98.6%), matched writes within 4 frames of the original's;
  as unordered sets the native and original writes differ by 100 of
  about 291,700. The unmatched ones are reorderings: the driver's timer
  A (music) and timer B (effects, commands) paths interleave differently
  when a command arrives at a slightly different point in the frame.
  Only the attract recording starts at power-on; the others start from
  a snapshot without the Z80's registers and are not compared.
* Pictures and sound end to end
  (tools/trace_analyser/native_vs_reference.py): the same scripted input
  from power-on (title, intro, menus, then 1,400 frames of play in the
  first stage; 4,000 frames) on the native game and the reference core.
  The pictures at frames 2,000 and 3,900 are identical. The sound is
  compared by measure, the YM2612 model not being bit-exact: loudness
  envelope correlation 0.977 (50 ms windows), log-spectrum correlation
  median 0.873 (0.5 s windows; 10th percentile 0.766), native level 0.92
  of the reference's (0.93, 0.92 and 1.01 in the bands below 1 kHz,
  1-4 kHz and 4-11 kHz).

Open: the YM2612 and PSG output is not compared sample by sample with a
known-accurate model, and the FM/PSG mixing level is chosen, not measured.
The user accepted this variance (write order and synthesis not
bit-exact) as acceptable for now, 2026-12-07; improving it later means
replacing `ym2612.rs`/`psg.rs` or calibrating when sound commands arrive,
measured with the tools above.

## Platform evaluation: SDL3 and wgpu

| Need | SDL3 | wgpu |
|---|---|---|
| Window, events, gamepads (incl. Steam Deck), audio device | yes, one C library, mature controller DB | no (windowing via winit or SDL) |
| 2D GPU rendering | SDL_GPU (Vulkan/Metal/D3D12) or SDL_Renderer | yes: Vulkan/Metal/D3D12/GL, WGSL shaders |
| Shader effects (CRT, lighting, palette tricks) | SDL_GPU with precompiled shaders per backend | single WGSL source, naga translates |
| Rust integration | `sdl3` crate (bindings; needs SDL3 library) | native Rust |

Recommendation: **SDL3 for platform (window, input, audio) + wgpu for
rendering**, via a raw-window-handle bridge. SDL3 has the best controller
and Steam Deck support; wgpu gives one shader language on every target.
A fallback renderer on SDL_Renderer (no custom shaders) keeps the classic
mode working on weak GPUs.

Limitation on the current machine: SDL3 development packages are in the
distro repositories but not installed, and installing them needs root.
SDL3 is built from source into `build/sdl3` by `tools/build/setup_sdl3.sh`
(no root; ALSA/PulseAudio headers from the distribution's -devel packages
unpacked locally). The first renderer presents a software-composed
framebuffer through SDL_Renderer; wgpu stays the plan for shader modes.

## Rendering modes

All modes consume the same per-frame **render list** produced by
gameplay: sprites (logical position, sprite id, frame, flip, priority,
palette), tile layers (map + scroll per line), palette, and raster tables.

* **Classic**: original tiles and palettes, 320×224 (or 320×240 PAL V30),
  sprite priority and per-line scroll reproduced, including the
  one-line-delayed per-line V-scroll of the raster scene (docs/hardware).
  Integer scaling optional. Sprite-per-line limits and flicker: optional
  toggle, default as original.
* **Enhanced**: same assets at higher output resolution; widescreen
  (below); interpolated rendering at display refresh; optional filters.
* **HD remaster**: replacement sprites/backgrounds/fonts via the mod
  overlay. Replacement art declares its logical size and anchor in
  original pixels, so a 4× sprite maps to the original hitbox.

Logical dimensions and asset resolution are distinct types in the
renderer API to stop accidental mixing.

## Widescreen

Widescreen widens the *view*, not necessarily the *simulation*:

* `logical_view` (what the simulation thinks the screen is) stays 320 px
  wide by default, so enemy activation, despawn, camera limits and
  scripted triggers keep their original timing.
* `presented_view` may be wider (16:9 ≈ 398 px, 21:9 ≈ 523 px at 224
  lines); the extra columns show level content beyond the logical edges.
* Per-level/per-scene overrides (data-driven) handle cases needing care:
  boss arenas (clamp to arena or mask), single-screen scenes (pillarbox),
  backgrounds that do not cover the extra width (extend from assets or
  pillarbox), objects that should not be visible before activation
  (optional fade or mask band).
* An optional "wide simulation" mode moves activation boundaries out to
  the presented view; it is flagged `gameplay_affecting` and recorded in
  replays.

## Replays and regression

`coi-engine::replay` stores inputs (run-length encoded) plus ROM hash and
region; `first_divergence` reports the earliest frame and field at which
two runs differ. Reference runs will come from an instrumented emulator
(player position/velocity, camera, RNG seed, object table, score, lives,
health per frame). The native build must reproduce them until a mod or
enhancement flagged `gameplay_affecting` is active.
