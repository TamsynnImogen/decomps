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

## M3 — Gameplay analysis 🔶
Player slot, gravity, friction, jump and walk speeds done (docs/player.md).
Level/round structure, block maps, collision-type lookup, stages and a
static round renderer checked against the emulator (docs/levels.md).
Camera dead zone and bounds: reference model exact on every frame
(tools/reference/camera.py).
Player movement/physics, collision, camera, enemies, bosses, levels.
Depends on M2 objects + input; strongly helped by M5 traces.

## M4 — Asset pipeline 🔶
Done: compression formats (Nemesis, Enigma) and palettes verified against
the ROM; inventory with evidence; deterministic extraction of tiles,
tilemaps, palettes (docs/assets.md). Sprite mappings and animation
format done (docs/sprites.md). Audio: chip register logs (VGM) recorded
from the game for all sound-test entries; a data-driven sequencer model
predicts all 24,171 FM key-ons and 205,356 PSG tone writes in them exactly (docs/sound.md). Levels: every round exported (maps, block definitions, collision,
objects, art and palette loads = tileset↔palette association), checked
against the game in all 28 stages (export_levels.py). Text: all 35 pages
and 19 message records decoded, font read from VRAM (docs/text.md).
Next: audio.
Tiles → sprites/mappings → animations → tilemaps/levels → collision →
palettes → audio → text. Depends on compression analysis (verify each
decompressor by executing the ROM routine, as for the RNG). Output formats
per the project brief (PNG/JSON/JSON5/WAV-FLAC-OGG), with ROM offsets,
compression and ids recorded; deterministic, cache in `extracted/`.

## M5 — Verification infrastructure 🔶
| Item | State |
|---|---|
| Binary comparison | ✅ |
| Routine verification (isolated CPU) | ✅ runner + first tests |
| Emulator traces | ✅ per-frame (libretro host on Genesis Plus GX); ✅ instruction-level (hooked Genesis Plus GX build, `insn_trace.py`; checked identical to the reference core) |
| Regression fixtures (per-frame reference states) | 🔶 first scenarios in tests/integration |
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

## M7 — Native gameplay ⬜
Behavioural specs from M3, independent implementation, regression vs M5
reference traces, classic presentation. Depends on M3, M4, M5, M6.

## M8 — Modern enhancements ⬜
Widescreen (design in docs/native-engine-architecture.md), HD
replacements, audio replacements, modding tools, custom levels, Lua
scripting, packaging for Linux/Windows/macOS/Steam Deck.
