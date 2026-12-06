"""Byte coverage (tools/assets/coverage.py): undecoded bytes may not hide a
raw ROM pointer. The pointer-like longs found are numeric data, read
by their code as words or numbers (PROGRESS.md, byte coverage)."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets"), str(ROOT / "tools" / "disassembler")]


def test_no_hidden_pointers(rom):
    import coverage
    a, cls, _ = coverage.classify(rom.data)
    assert coverage.pointer_like(rom.data, a, cls) == [
        (0x06DC1E, 0x070000),   # words 7, 0 of the records at $06DC18
    ]
    undecoded = sum(1 for c in cls if c in (None, "ref_data?"))
    assert undecoded <= 150
