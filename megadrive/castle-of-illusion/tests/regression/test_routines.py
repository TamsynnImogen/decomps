"""Execute ROM routines on an emulated 68000 and compare them with the
project's reference models. Needs the ROM and the `unicorn` package."""

import random
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "trace_analyser"))

from reference.rng import next_seed, SEED_ADDR  # noqa: E402


@pytest.fixture(scope="module")
def runner(rom):
    pytest.importorskip("unicorn")
    from routine_runner import RoutineRunner
    return RoutineRunner(rom.data)


def test_rng_matches_rom(runner):
    rnd = random.Random(1990)
    seeds = [0, 1, 0x2A6D3651, 0xFFFFFFFF, 0x8000, 0xFFFF, 0x10000]
    seeds += [rnd.getrandbits(32) for _ in range(1000)]
    for s in seeds:
        runner.write_u32(SEED_ADDR, s)
        res = runner.call(0x00D506)
        got = runner.read_u32(SEED_ADDR)
        assert got == next_seed(s), hex(s)
        assert res.d[0] == got and res.d[1] == got
        assert not res.io


def test_rng_vectors_file_matches(runner):
    """tests/fixtures/rng_vectors.txt is shared with the Rust tests."""
    lines = (ROOT / "tests/fixtures/rng_vectors.txt").read_text().split()
    s = 0
    for expected in lines:
        runner.write_u32(SEED_ADDR, s)
        runner.call(0x00D506)
        s = runner.read_u32(SEED_ADDR)
        assert f"{s:08X}" == expected


def test_clear_routines(runner):
    """$009486 / $0094A6 / $0094B6 store d1 to (a1)+ 32 / 16 / 8 times."""
    for entry, longs in ((0x9486, 32), (0x94A6, 16), (0x94B6, 8)):
        runner.ram_write(0xFF8000, b"\xAA" * 0x100)
        res = runner.call(entry, d={1: 0x12345678}, a={1: 0xFF8000})
        assert res.a[1] == 0xFF8000 + longs * 4
        assert runner.ram_read(0xFF8000, longs * 4) == \
            bytes.fromhex("12345678") * longs
        assert runner.ram_read(0xFF8000 + longs * 4, 4) == b"\xAA" * 4


def _signed_samples(rnd, n):
    edge = [0, 1, -1, 0x2A80, -0x2A80, -0x2A81, -0x2A7F, 0x5FFFF, 0x60000,
            0x7FFFFFFF, -0x80000000, 0x1000, -0x1000, 0x16000, -0x16000,
            0x17000, -0x17000, 0xFFF, 0x80000000 - 1]
    return edge + [rnd.randint(-0x80000, 0x80000) for _ in range(n)] + \
        [rnd.randint(-2**31, 2**31 - 1) for _ in range(n // 4)]


def test_gravity_matches_rom(runner):
    from reference.player_physics import apply_gravity
    rnd = random.Random(7)
    obj = 0xFFD800
    for flag in (False, True):
        runner.ram_write(0xFFF406, bytes([0x08 if flag else 0]))
        for vy in _signed_samples(rnd, 400):
            runner.write_u32(obj + 0x1C, vy)
            runner.call(0x00BB2A, a={0: obj})
            got = runner.read_u32(obj + 0x1C)
            assert got == apply_gravity(vy, flag) & 0xFFFFFFFF, (hex(vy), flag)


def test_ground_friction_matches_rom(runner):
    from reference.player_physics import ground_friction
    rnd = random.Random(8)
    obj = 0xFFD800
    for vx in _signed_samples(rnd, 400):
        runner.write_u32(obj + 0x18, vx)
        runner.call(0x00B53A, a={0: obj})
        assert runner.read_u32(obj + 0x18) == ground_friction(vx) & 0xFFFFFFFF, hex(vx)
