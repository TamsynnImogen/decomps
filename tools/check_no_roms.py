#!/usr/bin/env python3
"""Fail if any tracked (or staged) file looks like game data.

Checks every file git would commit:
  * ROM/disc/BIOS image extensions for 8- and 16-bit era systems;
  * known cartridge headers (Sega "SEGA" at $100, iNES/NES 2.0, Game Boy
    Nintendo logo, Atari Lynx, SNES internal header heuristics);
  * any binary (non-UTF-8) file over 64 KiB, which in this repository is
    almost certainly not hand-written source.

Mega Drive ROMs often use the ".md" extension, which collides with
Markdown, so ".md" files are checked by content, not by name.

Usage: check_no_roms.py [--staged]   (default: all tracked + staged files)
Exit 1 if anything is flagged.
"""

import subprocess
import sys
from pathlib import Path

ROM_EXTENSIONS = {
    ".gen", ".smd", ".32x", ".sms", ".gg", ".sg", ".nes", ".fds", ".unf",
    ".sfc", ".smc", ".fig", ".swc", ".gb", ".gbc", ".gba", ".pce", ".sgx",
    ".a26", ".a52", ".a78", ".lnx", ".ws", ".wsc", ".ngp", ".ngc", ".col",
    ".int", ".vb", ".n64", ".z64", ".v64", ".iso", ".cue", ".chd", ".cdi",
    ".rom", ".sav", ".srm", ".state",
}
BINARY_LIMIT = 64 * 1024
GB_LOGO = bytes.fromhex("ceed6666cc0d000b03730083000c000d0008111f8889000e")


def tracked_files(staged_only: bool):
    root = Path(subprocess.check_output(
        ["git", "rev-parse", "--show-toplevel"], text=True).strip())
    if staged_only:
        out = subprocess.check_output(
            ["git", "diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"], cwd=root)
    else:
        out = subprocess.check_output(["git", "ls-files", "-z"], cwd=root)
        out += subprocess.check_output(
            ["git", "diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"], cwd=root)
    names = sorted({n for n in out.decode().split("\0") if n})
    return root, names


def looks_like_rom(data: bytes) -> str | None:
    if len(data) >= 0x110 and data[0x100:0x104] == b"SEGA":
        return "Sega cartridge header"
    if data[:4] == b"NES\x1a":
        return "iNES header"
    if len(data) >= 0x134 and data[0x104:0x11c] == GB_LOGO:
        return "Game Boy header"
    if data[:4] == b"LYNX":
        return "Atari Lynx header"
    for base in (0x7FC0, 0xFFC0):           # SNES LoROM / HiROM
        if len(data) >= base + 0x40:
            csum = int.from_bytes(data[base + 0x1E:base + 0x20], "little")
            comp = int.from_bytes(data[base + 0x1C:base + 0x1E], "little")
            if csum ^ comp == 0xFFFF and csum not in (0, 0xFFFF):
                return "SNES internal header"
    return None


def is_binary(data: bytes) -> bool:
    if b"\0" in data[:8192]:
        return True
    try:
        data.decode("utf-8")
        return False
    except UnicodeDecodeError:
        return True


def main(argv):
    root, names = tracked_files("--staged" in argv)
    problems = []
    for name in names:
        p = root / name
        if not p.is_file():
            continue
        if p.suffix.lower() in ROM_EXTENSIONS:
            problems.append((name, f"ROM/image extension {p.suffix}"))
            continue
        data = p.read_bytes()
        why = looks_like_rom(data)
        if why:
            problems.append((name, why))
        elif is_binary(data) and len(data) > BINARY_LIMIT:
            problems.append((name, f"binary file of {len(data)} bytes"))
    for name, why in problems:
        print(f"BLOCKED  {name}: {why}")
    print(f"checked {len(names)} files, {len(problems)} flagged")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
