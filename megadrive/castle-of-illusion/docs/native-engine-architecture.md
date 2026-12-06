# Native engine architecture

Status: foundation in place (engine, assets, modding, platform, frontend).
The `coi` binary shows rounds rebuilt from the user's ROM; gameplay is M7.

## Principles

1. **Behaviour first, hardware never.** Gameplay code is a reimplementation
   of the original's *behaviour* (documented in docs/, verified by
   tests), not an emulation of the 68000, VDP or Z80. It must not know
   about VRAM, DMA or interrupts.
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

## Workspace (`native/`)

| Crate | State | Responsibility |
|---|---|---|
| `coi-engine` (`native/engine`) | **started** | fixed point, RNG, timestep, input, replay/divergence. No dependencies. |
| `coi-modding` (`native/modding`) | **started** | manifests, versions, dependency resolution, load order, asset overlay, profile |
| `coi-gameplay` | planned | player, objects, collision, camera, levels; depends only on `coi-engine` + definitions |
| `coi-assets` (`native/assets`) | **started** | ROM validation (SHA-256), format decoders, asset cache build/validate/rebuild |
| `coi-render` | planned | renderer abstraction + classic/enhanced/HD modes |
| `coi-audio` | planned | music/SFX playback: original-driver-faithful synthesis or replacement streams |
| `coi-platform` (`native/platform`) | **started** | window, framebuffer presentation, input devices, audio device (SDL3, hand-declared FFI) |
| `coi` (binary, `native/frontend`) | **started** | frontend: window, fixed-step loop, round viewer; later configuration and mod manager UI |

```
platform ──► render, audio ──► gameplay ──► engine
     │                              ▲
     └──────────► assets ◄── modding┘
```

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
Whether gameplay ever overruns in practice (and so whether lag frames
affect behaviour such as RNG) has to be measured with an emulator; the
simulation API keeps a `lag` input so it can be reproduced if needed.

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
