# Legal position, capabilities and limitations

Not legal advice. This records the project's working rules.

## Content rules

* The original ROM, and anything derived from it that reproduces its
  content (graphics, audio, levels, text, full disassembly listings, rebuilt
  binaries), are proprietary. They are generated locally from the user's
  own ROM and excluded from version control (`.gitignore`).
* The repository contains original work only: tools, tests, documentation,
  and analysis metadata (addresses, sizes, names, behavioural
  descriptions, algorithm descriptions). Small verification vectors that
  are outputs of an algorithm (e.g. `tests/fixtures/rng_vectors.txt`) are
  included; they reproduce no game content.
* Distribution: the native engine must run only with user-supplied ROM
  content (it validates the ROM hash and builds its asset cache locally).
  Mods must not contain original assets.
* Names: the game's title and characters are trademarks of their owners.
  Project materials should use them only descriptively.

## Third-party tools and licences

| Tool | Licence | Use |
|---|---|---|
| GNU binutils (m68k) | GPL-3.0 | assembling/linking the rebuild; not linked into project code |
| capstone | BSD-3-Clause | test-time cross-check |
| unicorn | GPL-2.0 | test-time routine execution; not linked into the engine |
| Genesis Plus GX (libretro core, user-installed) | non-commercial licence | loaded at test/analysis time only; never bundled or linked into the engine |
| pytest | MIT | tests |
| serde, serde_json | MIT/Apache-2.0 | engine mod manifests |

## Deliverable assessment

| Deliverable | Feasible here? | Notes |
|---|---|---|
| ROM validation, hashes, header | done | |
| Human-readable 68000 disassembly | in progress | 14% of ROM traced; naming ongoing |
| Byte-matching rebuild | done | GNU as; verified each build |
| Z80 driver disassembly + matching build | feasible, not started | needs a Z80 decoder (to write) and a Z80 assembler (none installed; options: `sjasmplus`/`z80asm` built locally, or emit as data with commented disassembly) |
| Dynamic analysis (traces) | per-frame: done; instruction-level: not yet | headless libretro host on Genesis Plus GX gives per-frame RAM, input scripting, screenshots, save states; no CPU trace/breakpoints through libretro |
| Asset extraction | feasible, not started | formats must first be reverse engineered (graphics appear compressed; a decompressor-like routine sits near `$07FC00`) |
| Native engine core | started | fixed point, RNG, timestep, replay, modding |
| Windowing/rendering/audio | blocked locally | SDL3 dev packages not installed (needs root); design done |
| Cross-platform packaging | later | Windows/macOS builds need CI or those machines |
| Faithful gameplay reimplementation | long-term | needs most of milestone 3 analysis plus reference traces |

## Known technical limitations

* Code reached only through computed jumps that are not yet recognised
  remains as data; coverage grows as tables and dispatch helpers are
  identified (see `unresolved_indirect_flow` in the build report).
* Automatically detected jump tables are bounded heuristically; a wrong
  bound would show as an analysis problem or a decoding conflict, and none
  are reported now, but auto tables are not proof.
* The routine runner does not model the 24-bit address bus beyond
  aliasing work RAM, and has no VDP/Z80/timing.
