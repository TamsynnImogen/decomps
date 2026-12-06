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


def test_player_input_matches_rom(runner):
    """$00CE3C over every single held/pressed byte pattern that matters,
    plus random words, for each swap mode, the F40A bypass and configs 0-2."""
    from reference.player_input import player_input
    rnd = random.Random(9)
    words = [b << 8 | p for b in (0, 0x01, 0x02, 0x03, 0x0C, 0x10, 0x20, 0x40, 0x70, 0xFF)
             for p in (0, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0xFF)]
    words += [rnd.randrange(0x10000) for _ in range(150)]
    for swap in range(4):
        for f40a in (0, 1):
            for config in range(3):
                runner.ram_write(0xFFF441, bytes([swap]))
                runner.ram_write(0xFFF40A, bytes([f40a]))
                runner.ram_write(0xFFFF0E, bytes([config]))
                for w in words:
                    runner.write_u16(0xFFF308, w)
                    runner.call(0x00CE3C)
                    got = runner.read_u16(0xFFF310)
                    assert got == player_input(w, swap, f40a, config), \
                        (hex(w), swap, f40a, config, hex(got))


def test_player_input_vector_file(runner):
    """tests/fixtures/player_input_vectors.txt (shared with Rust) matches
    the ROM routine."""
    lines = (ROOT / "tests/fixtures/player_input_vectors.txt").read_text().splitlines()
    for line in lines[1::7]:            # every 7th line: all fields vary
        w, swap, f40a, config, want = line.split()
        runner.ram_write(0xFFF441, bytes([int(swap)]))
        runner.ram_write(0xFFF40A, bytes([int(f40a)]))
        runner.ram_write(0xFFFF0E, bytes([int(config)]))
        runner.write_u16(0xFFF308, int(w, 16))
        runner.call(0x00CE3C)
        assert runner.read_u16(0xFFF310) == int(want, 16), line


def _player_setup(runner, p, held, pressed):
    obj = 0xFFDC00
    runner.write_u32(obj + 0x18, p.vx)
    runner.write_u32(obj + 0x1C, p.vy)
    runner.ram_write(obj + 3, bytes([p.state]))
    runner.ram_write(obj + 0xA, bytes([p.anim]))
    runner.write_u32(obj + 6, 0x021A56)            # the player's animation table
    runner.ram_write(0xFFF406, bytes([p.flags]))
    runner.ram_write(0xFFF405, bytes([p.counter]))
    runner.ram_write(0xFFF456, bytes([p.f456]))
    runner.write_u16(0xFFF310, held << 8 | pressed)
    return obj


def _player_read(runner, obj):
    s = lambda v: v - (1 << 32) if v & 0x80000000 else v
    return (s(runner.read_u32(obj + 0x18)), s(runner.read_u32(obj + 0x1C)),
            runner.ram_read(obj + 3, 1)[0], runner.ram_read(obj + 0xA, 1)[0],
            runner.ram_read(0xFFF406, 1)[0], runner.ram_read(0xFFF405, 1)[0])


def _player_cases(rnd, n):
    from reference.player_physics import Player
    vxs = [0, 0x800, 0x1000, 0x1800, 0x2000, 0x7000, 0x8000, 0x9000, 0x15000, 0x16000,
           0x17000, 0x18000, 0x19000, 0x1A000, 0x1B000, 0x30000, 0x40000, 0x50000]
    vxs += [-v for v in vxs]
    states = [1, 2, 3, 4, 5, 6, 7, 8, 0xF, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1D, 0x1E]
    anims = [0, 2, 4, 6, 8, 10, 16, 18, 0x14, 0x16, 24, 26]
    for _ in range(n):
        yield Player(vx=rnd.choice(vxs) + rnd.choice((0, 0, rnd.randint(-0x3000, 0x3000))),
                     vy=rnd.choice((0, -0x32000, -0x2F580, 0x20000, 0x60000, 0x80000)),
                     state=rnd.choice(states), anim=rnd.choice(anims),
                     flags=rnd.choice((0, 1, 4, 8, 7)), counter=rnd.choice((0, 5, 0x13, 0x14, 0x25, 0x26, 0x27)),
                     f456=rnd.choice((0, 0, 1))), rnd.randrange(0x40), rnd.choice((0, 0x20, rnd.randrange(0x40)))


def test_player_ground_move_matches_rom(runner):
    """$00C8E8 (walk, stop, crouch, turn) vs Player.ground_move: vx,
    state and animation for 3,000 random situations."""
    import copy
    rnd = random.Random(11)
    for p, held, pressed in _player_cases(rnd, 3000):
        obj = _player_setup(runner, p, held, pressed)
        runner.call(0x00C8E8, a={0: obj})
        want = copy.copy(p)
        want.ground_move(held)
        got = _player_read(runner, obj)
        assert got[:4] == want.as_tuple()[:4], (p.as_tuple(), p.f456, hex(held), got, want.as_tuple())


def test_player_air_move_matches_rom(runner):
    """Horizontal part of $00C718 vs Player.air_move (vx only: the routine
    goes on to jump/landing state handling)."""
    import copy
    rnd = random.Random(12)
    for p, held, pressed in _player_cases(rnd, 3000):
        obj = _player_setup(runner, p, held, 0)
        runner.call(0x00C718, a={0: obj})
        want = copy.copy(p)
        want.air_move(held)
        assert _player_read(runner, obj)[0] == want.vx, (p.as_tuple(), hex(held))


def test_player_jump_matches_rom(runner):
    """$00C834 (take-off) and $00C8A8 (hold) vs the model: vx, vy, state,
    animation, PlayerPhysicsFlags and the hold counter."""
    import copy
    rnd = random.Random(13)
    runner.stub(0x079F86)                          # PlaySound: waits on the Z80
    for p, held, pressed in _player_cases(rnd, 3000):
        for addr, step in ((0x00C834, lambda q: q.jump_start(pressed)),
                           (0x00C8A8, lambda q: q.jump_hold(held))):
            obj = _player_setup(runner, p, held, pressed)
            runner.call(addr, a={0: obj})
            want = copy.copy(p)
            step(want)
            assert _player_read(runner, obj) == want.as_tuple(), \
                (hex(addr), p.as_tuple(), hex(held), hex(pressed), _player_read(runner, obj), want.as_tuple())
