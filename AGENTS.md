# Repository rules (all agents and contributors)

These apply to every project here. Each project's own `AGENTS.md` adds
project-specific rules and workflow; read it before working in a project.

1. **This repository is public. Never commit game data**: ROMs, BIOS
   images, extracted graphics/audio/levels/text, full disassembly listings
   (they embed ROM bytes), rebuilt binaries, save states, screenshots or
   emulator traces of real runs. Keep them in the project's git-ignored
   `build/` or `extracted/` folders.
2. Run `python3 tools/check_no_roms.py` before committing; CI runs it on
   every push and pull request.
3. Never modify a user's original ROM; tools read it and verify its hash.
4. Never fabricate findings. Use the confidence levels confirmed /
   strong / tentative / unknown and cite addresses as evidence.
5. Keep each project self-contained under `<platform>/<game>/`.
   Folder names: lowercase, hyphen-separated (`castle-of-illusion`).
6. A new project starts with: README.md, AGENTS.md, PROGRESS.md,
   ROADMAP.md, a `.gitignore` that excludes its ROM by name and its
   generated folders, and a row in the root README's project table.
