"""Nemesis/Enigma decompressors vs the ROM's own routines, on every block
the inventory finds (tools/assets/inventory.py)."""

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]


@pytest.fixture(scope="module")
def inventory(rom):
    pytest.importorskip("unicorn")
    if not (ROOT / "build" / "coi.map.json").exists():
        pytest.skip("needs build/coi.map.json (make disasm)")
    from assets.inventory import build
    return build(rom.data)


@pytest.fixture(scope="module")
def runner(rom):
    from routine_runner import RoutineRunner
    return RoutineRunner(rom.data)


def test_inventory_has_no_overlaps(inventory):
    assert inventory.overlaps() == []
    fmts = [b["format"] for b in inventory.blocks.values()]
    assert fmts.count("nemesis") >= 150 and fmts.count("enigma") >= 70


def test_every_block_matches_rom_routine(inventory, runner, rom):
    from assets.compression import nemesis_decompress, enigma_decompress
    d = rom.data
    for b in inventory.blocks.values():
        a = b["addr"]
        if b["format"] == "nemesis":
            out, _ = nemesis_decompress(d, a)
            runner.ram_write(0xFF0000, bytes(len(out) + 4))
            runner.call(0x07FBC0, a={0: a, 4: 0xFF0000}, max_instructions=20_000_000)
            assert runner.ram_read(0xFF0000, len(out) + 4) == out + bytes(4), hex(a)
        elif b["format"] == "enigma":
            out, used = enigma_decompress(d, a)
            runner.ram_write(0xFF0000, bytes(len(out) + 2))
            res = runner.call(0x07FCEE, a={0: a, 1: 0xFF0000}, d={0: 0})
            assert runner.ram_read(0xFF0000, len(out) + 2) == out + bytes(2), hex(a)
            assert res.a[0] - a == used, hex(a)


def test_enigma_base_is_added(runner, rom):
    """d0 (base) is added to incrementing, common and inline values."""
    from assets.compression import enigma_decompress
    a = 0x07CB6A
    for base in (0x0001, 0x2000, 0x6123, 0xE000):
        out, _ = enigma_decompress(rom.data, a, base)
        runner.ram_write(0xFF0000, bytes(len(out)))
        runner.call(0x07FCEE, a={0: a, 1: 0xFF0000}, d={0: base})
        assert runner.ram_read(0xFF0000, len(out)) == out, hex(base)


def test_palettes_match_rom_routine(inventory, runner, rom):
    """LoadPalette $00CF3E: written entries and only those."""
    from assets.palette import decode_sparse
    pals = [b for b in inventory.blocks.values() if b["format"] == "palette"]
    assert len(pals) >= 30
    for b in pals:
        cols, _ = decode_sparse(rom.data, b["addr"])
        runner.ram_write(0xFFF780, b"\xff\xff" * 64)
        runner.call(0x00CF3E, a={1: b["addr"]})
        got = runner.ram_read(0xFFF780, 128)
        for i in range(64):
            w = got[2 * i] << 8 | got[2 * i + 1]
            assert w == cols.get(i, 0xFFFF), (hex(b["addr"]), i)
