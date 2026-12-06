"""Full-system checks in a real Mega Drive emulator core (libretro, e.g.
Genesis Plus GX), driven headlessly by tools/trace_analyser/libretro_host.py.

Skips when no core is installed. Every scenario starts from power-on with
scripted input, so it is deterministic. Each libretro core can only be
loaded once per process, so one module-scoped host is shared and the
scenarios use save states to return to known points.
"""

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "trace_analyser"))

from reference.rng import next_seed  # noqa: E402
from reference.player_physics import apply_gravity, ground_friction  # noqa: E402

PLAYER = 0xFFDC00


@pytest.fixture(scope="module")
def emu(rom):
    import libretro_host
    try:
        libretro_host.find_core()
    except FileNotFoundError as e:
        pytest.skip(str(e))
    h = libretro_host.LibretroHost(rom.path, workdir=ROOT / "build" / "emu")
    h.calibrate_ram_order()
    h.boot_state = h.save_state()
    return h


def _vars(h):
    return dict(gs=h.u16(0xF300), fc=h.u16(0xF306), lag=h.u16(0xF370),
                seed=h.u32(0xFF00))


def test_cold_boot_variables(emu):
    emu.load_state(emu.boot_state)
    assert emu.u32(0xFF04) == 50000                 # cold-boot path ran
    assert (emu.u16(0xFF08), emu.u16(0xFF0A)) == (0x8134, 0x8174)   # NTSC
    assert emu.ram()[0xFF60:0xFF66] == bytes.fromhex("4ef90000187c")


def test_rng_steps_once_per_serviced_vblank(emu):
    """Static claim: VBlankHandler advances Random once per serviced frame
    and not at all on lag frames. Observed over the boot + intro."""
    emu.load_state(emu.boot_state)
    prev = _vars(emu)
    serviced = 0
    states = [prev["gs"]]
    for _ in range(600):
        emu.run(1)
        cur = _vars(emu)
        steps, s = 0, prev["seed"]
        while s != cur["seed"] and steps < 8:
            s, steps = next_seed(s), steps + 1
        assert s == cur["seed"], "seed changed by something other than Random"
        dfc = (cur["fc"] - prev["fc"]) & 0xFFFF
        dlag = (cur["lag"] - prev["lag"]) & 0xFFFF
        if dfc == 1:
            serviced += 1
            assert dlag == 0 and steps == 1
        elif dlag == 1:
            assert dfc == 0 and steps == 0
        else:
            assert dfc == 0 and steps == 0      # no VBlank serviced
        if cur["gs"] != states[-1]:
            states.append(cur["gs"])
        prev = cur
    assert serviced > 500
    assert states[:4] == [0x00, 0x02, 0x04, 0x06]


def _reach_gameplay(h):
    """From boot: wait for the intro, Start -> options, Start -> opening
    scene, then Start until the player object exists."""
    h.load_state(h.boot_state)
    h.run(400)
    h.run(6, {"START"}); h.run(300)
    h.run(6, {"START"}); h.run(300)
    for _ in range(20):
        h.run(6, {"START"}); h.run(120)
        if h.u16(0xF300) == 0x0E and h.u16(PLAYER) == 1:
            h.run(30)
            return
    pytest.fail("did not reach gameplay")


def _s32(b):
    return int.from_bytes(b, "big", signed=True)


def test_player_slot_and_physics(emu):
    _reach_gameplay(emu)
    assert emu.u16(PLAYER) == 1                     # type id 1 = player
    x0 = _s32(emu.ram()[0xDC10:0xDC14])
    vxs = []
    for _ in range(30):
        emu.run(1, {"RIGHT"})
        vxs.append(_s32(emu.ram()[0xDC18:0xDC1C]))
    assert _s32(emu.ram()[0xDC10:0xDC14]) > x0      # moved right
    assert max(vxs) == 0x16000                      # walk speed cap
    # Release: friction steps must follow the ROM model frame by frame,
    # except where other code also changes vx (see docs/player.md).
    prev = vxs[-1]
    matched = 0
    for _ in range(20):
        emu.run(1)
        vx = _s32(emu.ram()[0xDC18:0xDC1C])
        matched += vx == ground_friction(prev)
        prev = vx
    assert matched >= 18
    # Jump: tap C once; while airborne each vy follows the gravity model.
    emu.run(30)
    flag = bool(emu.ram()[0xF406] & 0x08)
    emu.run(1, {"C"})
    prev = _s32(emu.ram()[0xDC1C:0xDC20])
    assert prev < 0
    for _ in range(25):
        emu.run(1)
        vy = _s32(emu.ram()[0xDC1C:0xDC20])
        if vy == 0:                                 # landed
            break
        assert vy == apply_gravity(prev, flag)
        prev = vy
