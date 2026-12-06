"""Locating, loading and identifying the user-supplied Castle of Illusion ROM.

The ROM is never modified. Every tool goes through `load_rom()` so that the
same identity check runs everywhere.
"""

from __future__ import annotations

import hashlib
import os
import zlib
from dataclasses import dataclass
from pathlib import Path

PROJECT_ROOT = Path(__file__).resolve().parents[2]

DEFAULT_ROM_NAME = "Castle of Illusion Starring Mickey Mouse (USA, Europe).md"

# Revisions this project has been verified against. Add new entries only after
# running tools/rom_inspector against the image and recording the results.
KNOWN_REVISIONS = {
    "2d535ff7eda650a64a9093ba6fabf8d5ac87801b898a76b591db41a1c8e47c4f": {
        "id": "usa-europe-rev00",
        "name": "Castle of Illusion Starring Mickey Mouse (USA, Europe)",
        "size": 524288,
        "sha1": "4ac3687634a5acc55ac7f156c6de9749158713e4",
        "crc32": "ba4e9fd0",
        "md5": "24863151abd5baf28c9386d49ffe3c09",
    },
}


class RomError(Exception):
    pass


@dataclass(frozen=True)
class Rom:
    path: Path
    data: bytes
    sha256: str
    sha1: str
    md5: str
    crc32: str
    revision: dict | None

    def u8(self, addr: int) -> int:
        return self.data[addr]

    def u16(self, addr: int) -> int:
        return int.from_bytes(self.data[addr:addr + 2], "big")

    def u32(self, addr: int) -> int:
        return int.from_bytes(self.data[addr:addr + 4], "big")

    def s16(self, addr: int) -> int:
        v = self.u16(addr)
        return v - 0x10000 if v & 0x8000 else v


def find_rom(explicit: str | os.PathLike | None = None) -> Path:
    """Resolve the ROM path: argument, then $COI_ROM, then the project root."""
    candidates = []
    if explicit:
        candidates.append(Path(explicit))
    if os.environ.get("COI_ROM"):
        candidates.append(Path(os.environ["COI_ROM"]))
    candidates.append(PROJECT_ROOT / DEFAULT_ROM_NAME)
    candidates.append(PROJECT_ROOT / "rom" / "coi.md")
    for c in candidates:
        if c.is_file():
            return c
    raise RomError(
        "ROM not found. Pass --rom, set COI_ROM, or place the image at "
        f"'{PROJECT_ROOT / DEFAULT_ROM_NAME}'.")


def hashes(data: bytes) -> dict:
    return {
        "sha256": hashlib.sha256(data).hexdigest(),
        "sha1": hashlib.sha1(data).hexdigest(),
        "md5": hashlib.md5(data).hexdigest(),
        "crc32": f"{zlib.crc32(data) & 0xFFFFFFFF:08x}",
    }


def load_rom(explicit=None, require_known: bool = True) -> Rom:
    path = find_rom(explicit)
    data = path.read_bytes()
    h = hashes(data)
    rev = KNOWN_REVISIONS.get(h["sha256"])
    if require_known and rev is None:
        raise RomError(
            f"{path}: unrecognised image (sha256 {h['sha256']}). Only the "
            "revisions listed in tools/common/rom.py are supported.")
    return Rom(path=path, data=data, revision=rev, **h)


if __name__ == "__main__":
    print(find_rom())
