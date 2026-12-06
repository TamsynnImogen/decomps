"""Relocatability: the disassembly rebuilt with padding inserted must behave
like the original ROM (tools/build/shift_test.py).

Each check builds a padded ROM (needs the binutils toolchain) and runs both
ROMs in child processes (needs the libretro core), comparing video and
sound frame by frame. Short scenarios keep this to about a minute; the full
sweep (attract 30000 frames, every stage) is documented in
docs/methodology.md.
"""

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"),
                str(ROOT / "tools" / "build"), str(ROOT / "tools" / "trace_analyser")]


@pytest.fixture(scope="module")
def shift(rom):
    import libretro_host
    try:
        libretro_host.find_core()
    except FileNotFoundError as e:
        pytest.skip(str(e))
    if not (ROOT / "build" / "toolchain").exists():
        pytest.skip("m68k binutils not set up (tools/build/setup_toolchain.sh)")
    import shift_test
    return shift_test


@pytest.mark.parametrize("at,stage,frames", [
    (0x0004FA, None, 1500),   # boot, SEGA screen, title, intro and music start
    (0x0004FA, 3, 1500),      # forest round 3: per-round setup, palette cycling
    (0x079EE0, 6, 1500),      # pad after the sound banks: bank-$07 code and tables
])
def test_padded_build_behaves_identically(shift, rom, at, stage, frames):
    shift.STAGE = stage
    try:
        padded = shift.build_shifted(at, 4)
        ref = shift.run_child(rom.path, frames)
        got = shift.run_child(padded, frames)
    finally:
        shift.STAGE = None
    diff = next((i for i, (x, y) in enumerate(zip(ref, got)) if x != y), None)
    assert len(ref) == len(got) == frames
    assert diff is None, f"padding at ${at:06X} (stage {stage}) diverges at frame {diff}"
