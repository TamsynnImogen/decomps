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

## M7 — Native gameplay 🟡
Game state as the original work RAM image, routines hand-translated from
the disassembly and checked call for call against the ROM routines
(docs/native-engine-architecture.md, "Game state"), then regression vs
the M5 reference runs, classic presentation. Depends on M3, M4, M5, M6.

| Item | State |
|---|---|
| Game state (RAM image, ROM tables), per-call ROM comparison (`make routine-cases`, recorded + fuzzed cases, coverage report) | ✅ |
| Player object (PlayerHandler $00AEA2 and everything it calls, without the camera) | ✅ translated; 67,477 cases identical; 93% of its statically reachable instructions executed by the cases. Not yet exercised: type-4 slope continuation, slide-to-fall, end of a scripted route, floor type 3, ceiling type 7, wall types 3/4/5/7 |
| Camera and scrolling ($00F6E4: clamps, dead zone, plane scroll, parallax, per-round scroll routines) | ⬜ |
| Object runner and object types (enemies, items, platforms, bosses) | ⬜ |
| Round flow (game states, spawning, round start/end, HUD, score) | ⬜ |
| End-to-end: reproduce the reference runs from their start RAM (`reference_diff.py`) | ⬜ |
| Classic presentation (sprites, planes, palettes from the RAM image) and audio | ⬜ |

## M8 — Modern enhancements ⬜
Widescreen (design in docs/native-engine-architecture.md), HD
replacements, audio replacements, modding tools, custom levels, Lua
scripting, packaging for Linux/Windows/macOS/Steam Deck.
