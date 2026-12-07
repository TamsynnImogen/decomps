# decomps

Reverse-engineering, preservation and source-port projects for 8- and
16-bit era games, one folder per platform and one per game.

No game data lives here. Every project works from the user's own legally
obtained copy and generates disassembly, rebuilt binaries and extracted
assets locally; all of that is git-ignored and blocked by CI
(`tools/check_no_roms.py`).

## Projects

| Platform | Project | Status |
|---|---|---|
| Sega Mega Drive / Genesis | [Castle of Illusion Starring Mickey Mouse](megadrive/castle-of-illusion/) | byte-matching 68000 rebuild, boot/interrupt analysis, emulator-verified gameplay analysis (physics, collision, enemies, bosses), asset pipeline from the user's ROM, Rust engine core |

## Layout

```text
<platform>/                 megadrive, snes, nes, gameboy, mastersystem, pcengine, ...
    README.md               platform notes shared by its projects
    <game>/                 self-contained project: own README, AGENTS.md,
                            PROGRESS.md, ROADMAP.md, tools, tests, docs
tools/                      repository-wide checks only
```

Each project is self-contained (its own tooling, tests and build), so
projects can use different toolchains. Code that becomes useful to several
projects can move to a shared `<platform>/common/` later; until then,
copying is preferred over premature coupling.

## Contributing / agents

Read [AGENTS.md](AGENTS.md) first, then the project's own AGENTS.md.
