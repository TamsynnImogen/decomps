# Roadmap

Status keys: ✅ done · 🔶 in progress · ⬜ not started · ⛔ blocked here (see note)

## M0 — Project foundation ✅
Repository, toolchain, ROM validation, documentation, verification tooling.

## M1 — Hardware and boot analysis ✅
Vectors, reset, hardware init, VBlank, HBlank, main loop. Cold boot and
frame-sync cadence confirmed in the emulator; the H-int raster scene
(state `$10`) is the room flip of level 1 round 2, reached in a run.

## M2 — Core systems ✅
| Item | State | Depends on |
|---|---|---|
| Object management | ✅ slot layout, dispatch and display queues documented; every type id resolved: 217 types in docs/objects.md (3 confirmed, 181 strong, 24 tentative names, 9 unused incl. 3 stale table entries; none unknown). Behaviour of individual enemies and bosses is M3 | — |
| Game states | ✅ all 24 identified on screen (docs/hardware/boot-and-interrupts.md) | — |
| Timing | ✅ frame sync, lag frames | — |
| Memory structures | ✅ every fixed buffer and structure named and sized (slots, palettes, sprite/scroll buffers, plane state, DMA queue, per-round area; per-round map buffers deliberately left unnamed); 282 of 428 locations, 82% of references (ram_usage.py; regression floor). Remaining: single-purpose flags in scene and player sub-state code, listed by `ram_usage.py --unnamed` | — |
| Input | ✅ pad read, player mapping, options (docs/input.md) | — |
| Graphics interface (DMA queue, VRAM layout) | ✅ both register sets, VRAM map (planes checked in the emulator), DMA paths (docs/memory-map.md) | — |
| Audio interface (68k → Z80 mailbox) | ✅ commands, tables, timing (docs/sound.md) | — |

## M3 — Gameplay analysis ✅
* Player: physics (walk, friction, jump, gravity) modelled and matched
  frame by frame; the 51-entry state table mapped to actions, mostly
  seen in the emulator (docs/player.md).
* Levels: stage/round structure, block maps, static renderer and export
  checked against the emulator (docs/levels.md). Camera dead zone and
  bounds exact on every frame (tools/reference/camera.py).
* Collision: all 18 types confirmed in the emulator or explained from the
  code, with per-round usage (docs/levels.md).
* Player/enemy interaction: hit boxes, bounce, thrown items, touch
  damage, defeat and points, emulator-tested (docs/combat.md).
* Enemies: 31 regular types with points, reachable hit checks and census
  speeds (docs/enemies.md).
* Bosses: health, hit weights (Normal and Hard) and end condition for
  all six, each beaten in the emulator. The 2-3 frog-kicking mechanism
  is traced. Patterns and timings observed (docs/bosses.md;
  boss_fight.py, boss_pattern.py).

Open: the code meaning of each boss state, and patterns while the
player moves; per-enemy movement descriptions; player states `$2D`/`$2E`
(setter not traced).

## M4 — Asset pipeline ✅
`make extract` produces, from the user's ROM, into the git-ignored
`extracted/` (deterministic, SHA-256 manifests):
* tiles, tilemaps, palettes (Nemesis/Enigma verified; docs/assets.md);
* levels: every round's maps, block definitions, collision, object
  placement, art and palette loads (tileset↔palette), plane PNGs, checked
  against the game in all 28 stages (export_levels.py);
* sprites: every animation frame of each round's enemies and start
  objects incl. the six bosses (715 frames), and the player's 40
  animations with streamed art (export_player.py; docs/sprites.md);
* text: all 35 pages, credits and 19 message records (docs/text.md);
* audio: all 27 songs and 40 effects as WAV rendered by the game's own
  driver (export_audio.py), VGM logs (sound_log.py), the song/effect data
  parsed, and a sequencer model that predicts every FM key-on and PSG tone
  write of 25 songs (docs/sound.md).
Open: loop points for the WAVs; volumes/envelopes/voices in the
sequencer model (needed for a native renderer, M7); 4 enemy animations
whose art is supplied by other code are not drawn.

## M5 — Verification infrastructure ✅
| Item | State |
|---|---|
| Binary comparison | ✅ |
| Routine verification (isolated CPU) | ✅ runner + first tests |
| Emulator traces | ✅ per-frame (libretro host on Genesis Plus GX); ✅ instruction-level (hooked Genesis Plus GX build, `insn_trace.py`; checked identical to the reference core) |
| Regression fixtures (per-frame reference states) | ✅ 33 reference runs (attract, forest play, moves, two bosses, every stage) recorded from the user's ROM, digests committed, `make reference-check`, `reference_diff.py` for the native engine (docs/build-and-verify.md) |
| Coverage reporting | ✅ build report; ✅ dynamic coverage (58% of code bytes executed over all stages, none outside the static analysis); ✅ per-function understanding levels (`function_levels` in build/disasm_report.json, tools/disassembler/function_levels.py) |
| Z80 matching build | ✅ per-block reassembly with GNU z80asm |

## M6 — Native engine foundation ✅
| Item | State |
|---|---|
| Fixed-step simulation, fixed point, RNG, replay | ✅ |
| Mod loading (manifests, order, overlay, profile) | ✅ directories and zip archives (own zip/DEFLATE reader, no new dependencies) |
| Asset management / ROM cache | ✅ `coi-assets`: ROM SHA-256 identification, Nemesis/Enigma/palette decoders (all 261 inventoried blocks match the verified Python tools), hash-validated cache keyed by ROM + format version |
| Window + renderer | ✅ `coi-platform` on SDL3 built locally (`tools/build/setup_sdl3.sh`, no root); framebuffer presentation with integer/letterbox scaling |
| Input devices, audio output | ✅ keyboard + gamepads → `Buttons`; audio stream (S16 stereo); headless test + real Wayland/PulseAudio probe |
| Frontend | ✅ `coi` round viewer: user's ROM → static round planes (matching the Python renderer for all 58 planes) in a window at the NTSC fixed step; headless screenshot test |

## M7 — Native gameplay ✅
The whole game running natively, checked frame by frame against the
original. Decision (2026-12-07, the user's choice of the hybrid
approach): every routine is translated to Rust from the user's ROM by
`make recomp` (generated, never committed); hand-written Rust replaces
generated routines over time, starting with the player; the original's
own sound driver runs on a Z80 interpreter
(docs/native-engine-architecture.md, "Translated code", "Sound"). Depends
on M3, M4, M5, M6.

| Item | State |
|---|---|
| Game state (RAM image, ROM tables), per-call ROM comparison (`make routine-cases`, recorded + fuzzed cases, coverage report) | ✅ |
| Player object (PlayerHandler $00AEA2 and everything it calls, without the camera) | ✅ hand-translated; 67,477 cases identical; 93% of its statically reachable instructions executed by the cases. Not yet exercised: type-4 slope continuation, slide-to-fall, end of a scripted route, floor type 3, ceiling type 7, wall types 3/4/5/7 |
| All other game code (camera, objects, round flow, HUD, menus, attract, ending) | ✅ translated from the ROM (1,680 routines, `tools/recomp/gen_rust.py`); hand translation of these is later work |
| End-to-end against the original (frame snapshots: registers, RAM, VRAM, CRAM, VSRAM, VDP registers at every WaitVBlank) | ✅ 33 recordings, 33,129 frames identical (also with the hand-translated player); attract from power-on: 6,196 frames |
| Classic presentation (planes, window, sprites, priorities, line interrupts) | ✅ 2,939 of 2,940 sampled pictures identical; the exception (attract frame 4879) is a tile updated mid-display |
| Sound (the game's Z80 driver on a Z80 interpreter, YM2612, PSG) | ✅ register writes 93.9% (YM2612) / 98.6% (PSG) matched in order, 100 of ~291,700 differ as sets; sound compared by measure with the reference core (not bit-exact) |
| Playable frontend (`coi`: window, pad, audio, WAV export, scripted headless runs) | ✅ same input from power-on gives identical pictures at frames 2,000 and 3,900 |

Open at the end of M7 (none blocks M8):

* Load durations are estimated from instruction counts (two of the four
  attract loads are 1-2 frames short), so LagFrameCount and dead stack
  bytes are not reproduced; they are excluded from the comparison.
* Line-interrupt (raster) scenes are drawn but no recording covers them.
* Sound commands reach the driver at an estimated point in the frame, so
  the driver's two timer paths sometimes interleave differently; the
  YM2612/PSG model is not bit-exact and the FM/PSG mix level is chosen.
  **Accepted variance (user decision, 2026-12-07):** acceptable for now;
  the audio is likely to change later. `recomp/tests/sound.rs` keeps the
  measured agreement as the floor.
* Coverage is that of the 33 recorded scenarios plus the scripted runs.

## M8 — Modern enhancements ⬜
All of it under `enhanced/`, separate from the faithful game in
`native/` (AGENTS.md rule 6; tag `coi-m7` is the clean faithful
version).
Widescreen (design in docs/native-engine-architecture.md), HD
replacements, audio replacements, modding tools, custom levels, Lua
scripting, packaging for Linux/Windows/macOS/Steam Deck.

Done so far (enhanced/features, docs in enhanced/features/docs): smooth
fades; texture packs for planes and HUD (tiles, blocks, sections) and
object sprites (frame keys, placed from the sprite table, exact against
all 33 recordings); Classic / Enhanced / HD / Hybrid with Original or
Enhanced fallback in the multithreaded CPU renderer; `coi-hd-play`
(stand-alone HD test player with a pad-only stage 0-0 bot, coverage and
benchmarks); the stage 0-0 HD test (hd-graphics.md section 7). Open: GPU
path and wiring into coi-enhanced (Codex's frontend), sprite exports in
the artwork kit with frame keys, saves, widescreen.
