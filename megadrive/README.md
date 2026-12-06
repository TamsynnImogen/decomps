# Sega Mega Drive / Genesis

| Project | Folder | Notes |
|---|---|---|
| Castle of Illusion Starring Mickey Mouse (1990) | [castle-of-illusion](castle-of-illusion/) | USA/Europe rev 00 |

## Platform notes shared by projects here

* CPUs: Motorola 68000 (main, 7.67 MHz NTSC) and Zilog Z80 (sound,
  3.58 MHz) with the YM2612 FM and SN76489 PSG chips.
* The Castle of Illusion project's tooling is a reasonable template for
  other Mega Drive games: an own 68000 decoder, a tracing analyser driven
  by a TOML symbol database, GNU as matching rebuilds, Unicorn routine
  execution and a headless libretro host (Genesis Plus GX) for per-frame
  traces. See its `docs/build-and-verify.md`.
* Mega Drive ROMs commonly use the `.md` extension, which git and editors
  treat as Markdown: projects ignore their ROM by exact filename, and the
  repository's `tools/check_no_roms.py` detects ROMs by header content.

## Starting another Mega Drive game

Most of the Castle of Illusion tooling is game-independent. Copy the
project skeleton, then replace only the game-specific parts:

| Reusable as-is | Game-specific (replace) |
|---|---|
| 68000 decoder and capstone cross-check (`tools/disassembler/m68k.py`) | `analysis/symbols.toml`: vectors are generic, everything else is per game |
| tracing analyser, jump-table / dispatch-helper detection (`analyse.py`) | `KNOWN_REVISIONS` in `tools/common/rom.py` (ROM hashes) |
| GNU as emitter + matching build loop (`emit_gas.py`, `build.py`) | `MAINLOOP_RETURNS` in `libretro_host.py` (a known stack return address used to detect RAM byte order) |
| binary compare, ROM inspector, Unicorn routine runner | reference models and their tests |
| headless libretro host, `frame_trace.py` | Rust gameplay crate |
| Rust engine core (fixed point, timestep, replay) and modding crates | |

Expect the first hours of a new game to go into the symbol file: start
from the reset vector, let the tracer find what it can, then add jump
tables and dispatch helpers the build report lists as unresolved. When a
tool has been copied into a second project unchanged, move it to
`megadrive/common/` instead of keeping two copies.
