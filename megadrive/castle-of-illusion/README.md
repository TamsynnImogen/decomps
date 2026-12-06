# Castle of Illusion — reverse engineering and native PC port

Preservation, reverse-engineering, interoperability and modding project for
the 1990 Sega Mega Drive release of *Castle of Illusion Starring Mickey
Mouse* (USA/Europe, revision 00).

The original cartridge image is the reference implementation. It is **never
modified, never committed and never distributed**: every tool reads the
user's own copy and generates everything else locally.

## Status (see PROGRESS.md for detail)

| Area | State |
|---|---|
| ROM identification, header, checksum, vectors | Done, tested |
| 68000 disassembly that rebuilds the ROM byte-for-byte | Done, tested |
| Code discovered by tracing | 19,950 instructions, 15.4% of the ROM (plus ~58% identified as compressed assets); all indirect jumps resolved |
| Boot, VBlank, HBlank, main loop, frame sync | Analysed; see docs/hardware |
| Object system, RNG | Partly analysed; RNG verified by execution and in emulator |
| Dynamic analysis | Headless libretro host (Genesis Plus GX): per-frame RAM, input, screenshots |
| Player physics | Gravity/friction verified; walk/jump measured |
| Z80 sound driver | Disassembled, reassembles byte-identical; commands, timing and data layout documented |
| Asset formats | Compression (Nemesis/Enigma) and palettes decoded and verified; 261 blocks inventoried; extraction to PNG/JSON |
| Native engine (Rust) | engine core, gameplay (player physics), modding crates |

## Quick start (Linux)

```sh
# 1. Put your own ROM at the project root (or set COI_ROM=/path/to/rom):
#    "Castle of Illusion Starring Mickey Mouse (USA, Europe).md"
#    sha256 2d535ff7eda650a64a9093ba6fabf8d5ac87801b898a76b591db41a1c8e47c4f
make setup     # GNU binutils for m68k + Python venv, no root needed
make inspect   # hashes, header, checksum, vectors
make disasm    # regenerate disassembly, rebuild, verify byte-for-byte
make test      # Python tests (skip cleanly without ROM/toolchain)
make native-test
```

`make disasm` writes `disassembly/m68k/generated/coi.s` and `build/coi.bin`
and prints the comparison result. Both are git-ignored because they contain
ROM content.

## Layout

```text
analysis/symbols.toml    names, jump tables, RAM mirrors: the curated knowledge base
analysis/                notes by subsystem (functions, hardware, memory, formats)
disassembly/             generated sources (ignored) + hand-written includes
docs/                    architecture, methodology, maps, procedures
tools/rom_inspector/     hashes, header, checksum, vectors
tools/disassembler/      68000 decoder, tracing analyser, GNU as emitter
tools/build/             toolchain setup, regenerate + rebuild + verify
tools/binary_compare/    byte comparison with region attribution
tools/trace_analyser/    single ROM routines (Unicorn); whole game per frame (libretro core)
tools/reference/         executable reference models of verified routines
native/                  Rust workspace for the native engine
tests/                   unit, regression and integration tests
mods/                    example mod packages (no original content)
extracted/               local asset cache (ignored)
```

## Legal

This repository contains only original tooling, documentation and analysis
(addresses, names, behavioural descriptions). It must not contain the ROM,
extracted graphics/audio/levels, or generated disassembly listings, which
embed ROM bytes. See docs/legal-and-limitations.md.
