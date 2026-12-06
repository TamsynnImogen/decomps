"""Byte coverage (tools/assets/coverage.py): undecoded bytes may not hide a
raw ROM pointer. The four pointer-like longs found are numeric data, read
by their code as words or numbers (PROGRESS.md, byte coverage)."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets"), str(ROOT / "tools" / "disassembler")]


def test_no_hidden_pointers(rom):
    import coverage
    a, cls, _ = coverage.classify(rom.data)
    assert coverage.pointer_like(rom.data, a, cls) == [
        (0x0010D6, 0x000A00),   # word list 0, $0A00, $1200, ...
        (0x0127A4, 0x00FFFE),   # signed offset pairs at $012788
        (0x06DC1E, 0x070000),   # words 7, 0 of the records at $06DC18
        (0x07BD58, 0x00F800),   # velocities $1800 ... $E800 at $07BD52
    ]
    undecoded = sum(1 for c in cls if c in (None, "ref_data?"))
    assert undecoded <= 900
