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


def test_controller_bits(emu):
    """ReadController: JoyHeld layout SACBRLDU, JoyPressed only on the
    first frame of a press."""
    emu.load_state(emu.boot_state)
    emu.run(100)
    for bit, name in enumerate(["UP", "DOWN", "LEFT", "RIGHT", "B", "C", "A", "START"]):
        emu.run(1, {name})
        assert (emu.u8(0xF308), emu.u8(0xF309)) == (1 << bit, 1 << bit), name
        emu.run(1, {name})
        assert (emu.u8(0xF308), emu.u8(0xF309)) == (1 << bit, 0), name
        emu.run(2)
        assert emu.u8(0xF308) == 0


def _wait_state(h, gs, limit=6000):
    for _ in range(limit):
        if h.u16(0xF300) == gs:
            return
        h.run(1)
    pytest.fail(f"GameState {gs:#x} not reached")


def _options_screen(h):
    h.load_state(h.boot_state)
    h.run(3900)                         # intro story finished: title screen
    assert h.u16(0xF300) == 0x06
    h.run(6, {"START"})
    _wait_state(h, 0x0A)
    h.run(60)


def test_options_settings(emu):
    """Options screen: cursor $FFF41E; C cycles Difficulty 0->1->2->0
    and ControlConfig 0->1->2; the settings drive ReadPlayerInput."""
    from reference.player_input import player_input
    _options_screen(emu)

    def press(b):
        emu.run(4, {b})
        emu.run(90)

    assert (emu.u8(0xF41E), emu.u8(0xFF0D), emu.u8(0xFF0E)) == (0, 0, 0)
    seen = []
    for _ in range(3):
        press("C")
        seen.append(emu.u8(0xFF0D))
    assert seen == [1, 2, 0]
    press("DOWN")
    press("DOWN")
    assert emu.u8(0xF41E) == 2
    press("C")
    assert emu.u8(0xFF0E) == 1
    # Setting 1: A is jump/attack (bit 5), B and C shoot (bit 4).
    assert player_input(0x4040, 0, 0, 1) == 0x2020
    assert player_input(0x2020, 0, 0, 1) == player_input(0x1010, 0, 0, 1) == 0x1010


def test_attract_mode_sequence(emu):
    """No input: intro/title ($06) for ~3,850 frames, then a demo
    ($1C, $1E, $0C, $0E), then back to $00."""
    emu.load_state(emu.boot_state)
    states = [emu.u16(0xF300)]
    for _ in range(6400):
        emu.run(1)
        gs = emu.u16(0xF300)
        if gs != states[-1]:
            states.append(gs)
    assert states[:9] == [0x00, 0x02, 0x04, 0x06, 0x1C, 0x1E, 0x0C, 0x0E, 0x00]


def test_level_art_in_vram(emu, rom):
    """In the first level (CurrentLevel 0, CurrentRound 0) every tile set of
    ArtLists group 0 entry 0 is in VRAM at the address the list gives,
    byte-identical to our Nemesis output. VRAM is read from the core's
    save state (stored word-swapped, as work RAM is)."""
    from assets.compression import nemesis_decompress
    from assets.inventory import Inventory
    _reach_gameplay(emu)
    assert (emu.u16(0xFF44), emu.u16(0xFF46)) == (0, 0)
    state = emu.save_state()
    inv = Inventory(rom.data)
    inv.from_art_lists()
    sets = [(b["addr"], e["vram"]) for b in inv.blocks.values() for e in b["evidence"]
            if e.get("table") == "art_lists" and e["group"] == 0 and e["entry"] == 0]
    assert len(sets) == 6

    def swap(x):
        return bytes(x[i ^ 1] for i in range(len(x)))

    base = None
    for addr, vram in sets:
        tiles, _ = nemesis_decompress(rom.data, addr)
        pos = state.find(swap(tiles))
        assert pos >= 0, f"{addr:06X} not in VRAM"
        if base is None:
            base = pos - vram
        assert pos - vram == base, f"{addr:06X} at the wrong VRAM address"


def test_forest_map_and_collision(emu, rom):
    """Forest round 0: the block map at LevelMapPtr is Nemesis block
    $022D0E, 240 blocks wide; CollisionTypes is the round header's table
    from Enigma block $00EF28."""
    from assets.compression import nemesis_decompress, enigma_decompress
    _reach_gameplay(emu)
    r = emu.ram()
    assert emu.u32(0xFA88) == 0xFF2000 and emu.u16(0xFA8E) == 240
    m, _ = nemesis_decompress(rom.data, 0x022D0E)
    assert len(m) == 240 * 16 and r[0x2000:0x2000 + len(m)] == m
    d = rom.data
    hdr_list = int.from_bytes(d[0xE8F2:0xE8F6], "big")
    hdr = int.from_bytes(d[hdr_list:hdr_list + 2], "big")
    table_no = int.from_bytes(d[hdr + 4:hdr + 6], "big")
    words, _ = enigma_decompress(d, 0x00EF28)
    off = int.from_bytes(words[2 * table_no:2 * table_no + 2], "big")
    assert r[0x1400:0x1500] == words[off:off + 256]


def _compare_round(emu, d, analysis, level, rnd):
    """Render both planes of (level, rnd) from the ROM alone and from the
    emulator's RAM/VRAM/palette, 80 frames into the round (after the
    fade-in). Run-time animation is the only thing allowed to differ:
    * tiles inside the round's animation slots, or that change in 64 frames;
    * palette entries that change (palette cycling, $00DAD2/$00DAFE) --
      ours must hold the same colours in some rotation;
    * map cells owned by map slots (drawn by us; by the game only once on
      screen) -- both values must be frames of that slot, or the
      emulator's the ROM map's value.
    Those are copied from the emulator, then the renders must be identical,
    and every other map byte and palette entry must match."""
    from assets.compression import nemesis_decompress
    from assets.render_round import (build_state, render_plane, round_header,
                                     u16, u32, ART_LISTS)
    emu.run(80)
    if emu.vram_state_offset is None:
        g = ART_LISTS + u16(d, ART_LISTS + 2 * level)
        e = g + u16(d, g + 4 * rnd + 2)
        cmd, ptr = u32(d, e), u32(d, e + 4)
        emu.calibrate_vram(nemesis_decompress(d, ptr)[0], (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14)
    r, v = emu.ram(), emu.vram()
    pal = [u16(r, 0xF780 + 2 * i) for i in range(64)]
    tiles, colours = set(), set()
    for _ in range(16):
        emu.run(4)
        v2, r2 = emu.vram(), emu.ram()
        tiles |= {t for t in range(0x800) if v2[32 * t:32 * t + 32] != v[32 * t:32 * t + 32]}
        colours |= {i for i in range(64) if u16(r2, 0xF780 + 2 * i) != pal[i]}
    ram, vram, cr, _ = build_state(d, analysis, level, rnd)
    rom_ram, _, _, _ = build_state(d, analysis, level, rnd, execute=False)
    hdr = round_header(d, level, rnd) + 14
    mptr, mrows, mw = u32(d, hdr + 8) & 0xFFFF, u16(d, hdr + 12), u16(d, hdr + 14)
    def rd(addr, n):
        addr &= 0xFFFFFF
        return ram[addr & 0xFFFF:(addr & 0xFFFF) + n] if addr >= 0xFF0000 else d[addr:addr + n]
    slot_cells = {}             # map offset -> values the slot can put there
    for i in range(32):
        s = 0x9400 + 0x20 * i
        if not ram[s]:
            continue
        if ram[s] & 1:
            x, y, w, h = (u16(ram, s + o) for o in (0x18, 0x1A, 0x1C, 0x1E))
            src = int.from_bytes(rd(u32(ram, s + 0xC) + 4 * u16(ram, s + 0x10), 4), "big")
            ks = set(rd(u32(ram, s + 8), ram[s + 0x13] + 1))
            for j in range(h):
                for k in range(w):
                    slot_cells[mptr + (y + j) * mw + x + k] = \
                        {rd(src + f * w * h + j * w + k, 1)[0] for f in ks}
        else:
            base, n = u16(ram, s + 0x14), u16(ram, s + 6)
            tiles |= set(range(base // 32, (base + 128 * n) // 32))
    assert len(tiles) < 160 and len(colours) <= 6
    for c, values in slot_cells.items():
        assert ram[c] in values and r[c] in values | {rom_ram[c]}, (level, rnd, hex(c))
        ram[c] = r[c]
    diff = [hex(mptr + i) for i in range(mrows * mw) if mptr + i not in slot_cells and r[mptr + i] != ram[mptr + i]]
    assert not diff, (level, rnd, diff[:8])
    assert sorted(cr[i] for i in colours) == sorted(pal[i] for i in colours)
    assert [cr[i] for i in range(64) if i not in colours] == [pal[i] for i in range(64) if i not in colours]
    for i in colours:
        cr[i] = pal[i]
    for t in tiles:
        vram[32 * t:32 * t + 32] = v[32 * t:32 * t + 32]
    for plane in "ab":
        assert render_plane(d, ram, vram, cr, level, rnd, plane) == \
            render_plane(d, r, v, pal, level, rnd, plane), (level, rnd, plane)
    return len(tiles), len(colours), len(slot_cells)


def test_round_render_matches_emulator(emu, rom):
    """Both planes of forest 0-0 and of the three attract-demo rounds (0-2,
    1-1, 4-2), rendered from the ROM alone (render_round.py: level-start
    loads replayed, round setup executed), are pixel-identical to the
    game's, apart from run-time animation (see _compare_round)."""
    import analyse
    d = rom.data
    a = analyse.Analyser(d, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    _reach_gameplay(emu)
    _compare_round(emu, d, a, 0, 0)
    emu.load_state(emu.boot_state)
    seen = set()
    for _ in range(30000):
        emu.run(1)
        if not (emu.u16(0xF300) == 0x0E and emu.u16(PLAYER) == 1):
            continue
        lr = (emu.u16(0xFF44), emu.u16(0xFF46))
        if lr not in seen:
            seen.add(lr)
            _compare_round(emu, d, a, *lr)
            if len(seen) == 3:
                break
    assert seen == {(0, 2), (1, 1), (4, 2)}


def _start_stage(h, stage):
    """New game with Stage ($FFFF42) forced to `stage` until the level
    loads (an experiment setup; the stage tables do the rest)."""
    h.load_state(h.boot_state)
    h.run(400)
    h.run(6, {"START"}); h.run(300)
    h.run(6, {"START"})
    for i in range(4000):
        if h.u16(0xF300) == 0x0E and h.u16(PLAYER) == 1:
            h.run(30)
            return
        if h.u16(0xF300) != 0x0E:
            h.write(0xFF42, stage.to_bytes(2, "big"))
        h.run(1, {"START"} if (i // 8) % 2 else set())
    pytest.fail("did not reach gameplay")


def _drop_player(h, bx, by, frames=90):
    """Teleport the player just above block (bx, by), at rest, and run."""
    h.write(PLAYER + 0x10, ((bx * 16 + 8) << 16).to_bytes(4, "big"))
    h.write(PLAYER + 0x14, ((by * 16 - 6) << 16).to_bytes(4, "big"))
    h.write(PLAYER + 0x18, bytes(8))
    out = []
    for _ in range(frames):
        h.run(1)
        r = h.ram()
        out.append(dict(state=r[0xDC03], y=_s32(r[0xDC14:0xDC18]) / 65536,
                        vy=_s32(r[0xDC1C:0xDC20]) / 65536, slope=r[0xF408],
                        power=int.from_bytes(r[0xF322:0xF324], "big"),
                        tries=int.from_bytes(r[0xF324:0xF326], "big"),
                        invuln=r[0xF446]))
    return out


def test_collision_types(emu):
    """Collision types in a real game (docs/levels.md): 2 platform,
    5 slide slope, 6 instant death (forest round 2, stage 2); 14 damage and
    bounce (stage 21)."""
    _start_stage(emu, 2)
    assert (emu.u16(0xFF44), emu.u16(0xFF46)) == (0, 2)
    base = emu.save_state()
    # type 6 at block (18,14): death state $21, POWER 0, one TRY lost
    log = _drop_player(emu, 18, 14)
    assert 0x21 in {s["state"] for s in log}
    assert (log[-1]["power"], log[-1]["tries"]) == (0, 2)
    # type 2 at (84,4): lands on the block top
    emu.load_state(base)
    log = _drop_player(emu, 84, 4)
    assert log[-1]["y"] == 64 and log[-1]["vy"] == 0
    # type 5 at (101,11): slide state $1D, SlopeContact 2, vy held at 3.5
    emu.load_state(base)
    log = _drop_player(emu, 101, 11)
    assert log[-1]["state"] == 0x1D and log[-1]["slope"] == 2 and log[-1]["vy"] == 3.5
    # type 14 at (4,28), stage 21: one POWER lost, 91 frames invincible,
    # bounced with vy = -7
    _start_stage(emu, 21)
    log = _drop_player(emu, 4, 28)
    assert log[-1]["power"] == 2 and log[-1]["tries"] == 3
    assert max(s["invuln"] for s in log) == 0x5B
    assert min(s["vy"] for s in log) == -7.0


def test_collision_types_more(emu):
    """More types on real maps (positions from export_levels.py): 4 slides
    (state $1E, stage 9), 7 sinks slowly (stage 6), 8 lands like solid
    (stage 5), 10 is water (swim state $27, stage 24)."""
    _start_stage(emu, 9)
    log = _drop_player(emu, 234, 4)
    assert 0x1E in {s["state"] for s in log}
    _start_stage(emu, 6)
    log = _drop_player(emu, 62, 24)
    assert 384 < log[-1]["y"] < 400 and 0 < log[-1]["vy"] < 0.1 and log[-1]["tries"] == 3
    _start_stage(emu, 5)
    log = _drop_player(emu, 24, 180)
    assert log[-1]["y"] == 2880 and log[-1]["vy"] == 0
    _start_stage(emu, 24)
    log = _drop_player(emu, 2, 18)
    assert 0x27 in {s["state"] for s in log}


def test_bounce_and_touch(emu):
    """docs/combat.md: in the forest (stage 0) a mushroom ($50, 200 points)
    is bounced on from above after pressing jump in the air: it becomes
    the score sparkle ($03), Score +200, and the player's vy is -3.125
    (-6.125 with jump held) plus one frame of gravity. Walking into it
    instead costs one POWER and starts 91 invincible frames."""
    def s32(v):
        return v - (1 << 32) if v & 0x80000000 else v

    def tele(x, y):
        emu.write(PLAYER + 0x10, (x << 16).to_bytes(4, "big"))
        emu.write(PLAYER + 0x14, (y << 16).to_bytes(4, "big"))
        emu.write(PLAYER + 0x18, bytes(8))
    _start_stage(emu, 0)
    tele(1400, 140)
    emu.run(60)
    mush = [0xD000 + 0x40 * k for k in range(48) if emu.u16(0xD000 + 0x40 * k) == 0x50]
    assert mush
    a = mush[0]
    base = emu.save_state()
    for hold, vy in ((False, -3.125), (True, -6.125)):
        emu.load_state(base)
        tele(emu.u16(a + 0x10), emu.u16(a + 0x14) - 70)
        sc0 = emu.u32(0xF22C)
        for f in range(40):
            emu.run(1, {"C"} if f == 2 or (hold and f > 2) else set())
            if emu.u16(a) == 3:
                break
        assert emu.u16(a) == 3 and emu.u32(0xF22C) - sc0 == 200
        assert s32(emu.u32(PLAYER + 0x1C)) / 65536 == pytest.approx(vy + 0.166, abs=0.01)
        assert emu.u16(0xF322) == 3
    emu.load_state(base)
    tele(emu.u16(a + 0x10) - 40, emu.u16(a + 0x14) - 2)
    emu.run(2)
    for _ in range(60):
        emu.run(1, {"RIGHT"})
    assert emu.u16(0xF322) == 2 and emu.u16(a) == 0x50
    assert 0 < emu.u8(0xF446) <= 0x5B
    # a thrown item (Shot, A) from 90 px away: one item used, same result
    emu.load_state(base)
    emu.write(0xF320, (5).to_bytes(2, "big"))
    tele(emu.u16(a + 0x10) - 90, emu.u16(a + 0x14) - 2)
    emu.run(20, {"RIGHT"})
    emu.run(1)
    sc0 = emu.u32(0xF22C)
    for f in range(60):
        emu.run(1, {"A"} if f < 3 else set())
    assert emu.u16(0xF320) == 4 and emu.u32(0xF22C) - sc0 == 200
    assert emu.u16(a) in (0, 3) and emu.u16(0xF322) == 3


def test_boss_health_forest(emu):
    """docs/bosses.md: the forest boss ($D9) starts at 10 health (Normal);
    each bounce takes 2 ($011FC0) and the round ends after its gem.
    boss_fight.py runs the same loop for all six bosses."""
    import boss_fight
    seq, end = boss_fight.fight(emu, 4, frames=8000)
    assert seq[:6] == [10, 8, 6, 4, 2, 0]
    assert end and end.startswith("game state $24")


def _start_game(h, difficulty=0):
    h.load_state(h.boot_state)
    h.run(400)
    h.run(6, {"START"}); h.run(300)
    h.run(6, {"START"})
    for i in range(4000):
        if h.u16(0xF300) == 0x0E and h.u16(PLAYER) == 1:
            return
        if h.u16(0xF300) != 0x0E:
            h.write(0xFF0F, bytes([difficulty]))      # option copied to Difficulty
        h.run(1, {"START"} if (i // 8) % 2 else set())
    pytest.fail("did not reach gameplay")


def _live_objects(r, groups=((0xD000, 48), (0xDC40, 15))):
    out = []
    for base, n in groups:
        for i in range(n):
            p = base + 0x40 * i
            t = int.from_bytes(r[p:p + 2], "big")
            if t:
                out.append(dict(slot=p, type=t, spawn=int.from_bytes(r[p + 0x24:p + 0x26], "big"),
                                x=_s32(r[p + 0x10:p + 0x14]) >> 16, y=_s32(r[p + 0x14:p + 0x18]) >> 16))
    return out


def test_object_placement(emu, rom):
    """Forest 0/0 on Normal: SpawnListRam equals our decoding of
    SpawnLists (spawned bits aside); start objects are the Normal records of
    StartObjects; every object spawned while walking right is the record
    its +$24 points at, at that record's position when it appears. On Hard
    the miscounted start list adds a type 4 object at x = $B009."""
    from assets.spawns import spawn_list_bytes, parse_spawn_list, start_objects
    d = rom.data
    _start_game(emu, 0)
    _, _, data = spawn_list_bytes(d, 0, 0)
    sp = parse_spawn_list(data)
    by_off = {rec["spawned_offset"]: rec for g in sp["groups"].values() for rec in g["records"]}
    r = emu.ram()
    flags = set(by_off)
    assert all(a == b for i, (a, b) in enumerate(zip(r[0xCA00:0xCA00 + len(data)], data))
               if i not in flags)
    _, st = start_objects(d, 0, 0)
    want = sorted((o["type"], o["x"], o["y"]) for o in st if "normal" in o["difficulties"])
    have = sorted((o["type"], o["x"], o["y"]) for o in _live_objects(r) if not o["spawn"])
    assert [w for w in want if w not in have] == []
    seen, checked = set(), 0
    for f in range(1200):
        emu.run(1, {"RIGHT"} | ({"C"} if f % 40 < 12 else set()))
        for o in _live_objects(emu.ram()):
            if not o["spawn"] or o["spawn"] in seen:
                continue
            seen.add(o["spawn"])
            rec = by_off[o["spawn"] - 0xCA00]
            assert o["type"] == rec["type"] and "normal" in rec["difficulties"]
            assert abs(o["x"] - rec["x"]) <= 8 and abs(o["y"] - rec["y"]) <= 8
            checked += 1
    assert checked >= 10
    _start_game(emu, 1)
    extra = [o for o in _live_objects(emu.ram()) if o["type"] == 4]
    assert [(o["x"], o["y"]) for o in extra] == [(0xB009 - 0x10000, 2)]


def test_sprite_mappings_match_sprite_table(emu, rom):
    """For 300 frames of forest play, every sprite piece predicted from an
    object's RAM fields (+$04 tile base, +$06 animation table, +$0A/+$0B
    animation and frame, position minus camera) with assets/sprites.py is
    present in the game's SpriteTableBuffer ($FFF500)."""
    from assets.sprites import frame_mapping, sprite_entries, round_enemies
    d = rom.data
    _start_game(emu, 0)
    u16 = lambda b, a: int.from_bytes(b[a:a + 2], "big")
    total = found = 0
    for f in range(300):
        emu.write(0xF322, (3).to_bytes(2, "big"))
        emu.run(1, {"RIGHT"} | ({"C"} if f % 40 < 12 else set()))
        r = emu.ram()
        sat = {(u16(r, e), r[e + 2], u16(r, e + 4), u16(r, e + 6))
               for e in range(0xF500, 0xF780, 8)}
        camx, camy = _s32(r[0xFA84:0xFA86]), _s32(r[0xFA80:0xFA82])
        for p in [0xD000 + 0x40 * i for i in range(48)] + [PLAYER]:
            if not u16(r, p) or r[p + 2] & 0x05:
                continue
            tab = int.from_bytes(r[p + 6:p + 10], "big") & 0xFFFFFF
            mir, _, pcs = frame_mapping(d, tab, r[p + 0xA], r[p + 0xB])
            x, y = _s32(r[p + 0x10:p + 0x12]), _s32(r[p + 0x14:p + 0x16])
            if not r[p + 2] & 8:
                x, y = x + 0x80 - camx, y + 0x80 - camy
            if not (0 <= x < 0x280 and 0 <= y < 0x280):
                continue
            for e in sprite_entries(pcs, mir, u16(r, p + 4), x, y):
                total += 1
                found += e in sat
    assert total > 100 and found == total
    # the per-round enemy table gives the tile bases the objects carry
    assert {t: v[0] for t, v in round_enemies(d, 0, 0).items() if t in (0x3C, 0x3D, 0x50)} == \
        {0x3C: 0x23DB, 0x3D: 0x240B, 0x50: 0x03C0}


def test_walk_matches_model(emu):
    """97 frames of walking right, coasting, turning left and back, replayed
    through Player.ground_move ($00C8E8): vx, state and animation match the
    game every frame, including the frames where an animation change skips
    friction ($7000 -> $9000)."""
    from reference.player_physics import Player, RIGHT, LEFT
    _reach_gameplay(emu)
    emu.run(30)

    def read():
        r = emu.ram()
        return Player(vx=_s32(r[0xDC18:0xDC1C]), state=r[0xDC03], anim=r[0xDC0A], f456=r[0xF456])
    script = [(RIGHT, {"RIGHT"})] * 40 + [(0, set())] * 25 + \
        [(LEFT, {"LEFT"})] * 20 + [(RIGHT, {"RIGHT"})] * 12
    p, seen = read(), []
    for held, keys in script:
        p.ground_move(held)
        emu.run(1, keys)
        e = read()
        assert (p.vx, p.state, p.anim) == (e.vx, e.state, e.anim)
        seen.append(e.vx)
    assert 0x7000 in seen and 0x9000 in seen and 0x8000 not in seen[:10]


def test_song_90_control_track_stray_jump(emu):
    """Song $90 started from the sound test (SoundTestIds index 17): its
    control track ($1C40, read pointer +3) plays its own data until frame
    ~1,820, then follows the $F6 jump to $80F2 inside song $81's header
    (docs/sound.md). Timer A stays at $16B afterwards."""
    _options_screen(emu)
    emu.run(4, {"DOWN"})
    emu.run(30)
    emu.write(0xF41F, bytes([17]))                 # SoundTestIndex
    emu.run(2)

    def ptr():
        z = emu.z80_ram()
        return z[0x1C43] | z[0x1C44] << 8, z[0x1C04] | z[0x1C05] << 8

    assert 0xC49F <= ptr()[0] < 0xC510
    emu.run(1790)
    assert 0xC49F <= ptr()[0] < 0xC510
    emu.run(60)
    p, timer_a = ptr()
    assert 0x80F2 <= p < 0x8108 and timer_a == 0x16B


def test_camera_follows_dead_zone_model(emu):
    """tools/reference/camera.py predicts plane A's camera every frame:
    walking both ways and jumping in the forest (0-0) and stage 9
    (level 2 round 0), where the dead zone and bounds differ."""
    from reference.camera import follow
    for stage in (0, 9):
        _start_stage(emu, stage)
        zone = [emu.u16(0x9820 + 2 * i) for i in range(4)]
        bounds = [emu.u16(0xFAA0 + 2 * i) for i in range(4)]
        for k in range(600):
            cam = (emu.u16(0xFA84), emu.u16(0xFA80))
            keys = {"RIGHT"} if (k // 300) % 2 == 0 else {"LEFT"}
            if k % 50 < 15:
                keys |= {"C"}
            emu.run(1, keys)
            want = follow(*cam, emu.u16(0xDC10), emu.u16(0xDC14), zone, bounds)
            assert want == (emu.u16(0xFA84), emu.u16(0xFA80)), (stage, k)


def test_plane_b_parallax_model(emu):
    """tools/reference/camera.py's plane B (parallax routine $FF9802 from
    the round header, then clamp or not by $FF9800 bit 0) matches every
    frame in stage 9 (routine 7, unclamped) and stage 25 (routine 11,
    clamped). A one-off run over all 27 stages (600 frames each, not kept
    as a test for time) matched every unshaken frame in 26; in stage 11
    its own $FF9808 routine moves plane B."""
    from reference.camera import follow_plane_b
    for stage in (9, 25):
        _start_stage(emu, stage)
        routine = emu.u16(0x9802)
        clamp = not emu.u8(0x9800) & 1
        for k in range(400):
            b = (emu.u16(0xFAC4), emu.u16(0xFAC0))
            step_y = emu.u16(0xFADC)
            keys = {"RIGHT"} if (k // 200) % 2 == 0 else {"LEFT"}
            if k % 50 < 15:
                keys |= {"C"}
            emu.run(1, keys)
            if emu.u16(0xF362) or emu.u16(0xF364):
                continue
            bounds = [emu.u16(0xFAE0 + 2 * i) for i in range(4)]
            want = follow_plane_b(*b, step_y, routine, emu.u16(0xFA84), emu.u16(0xFA80), bounds, clamp)
            assert want == (emu.u16(0xFAC4), emu.u16(0xFAC0)), (stage, k)


def test_level_export_matches_game(emu, rom):
    """tools/assets/export_levels.py against the game at the start of play
    (docs/assets.md, "Levels"): the collision table, the plane A map and
    every block definition the maps use equal work RAM in stages 0, 9, 21
    and 27 (the final round). (Plane B's map RAM is reused
    by the final boss, and some toy rounds change map blocks after the
    start, so those are not compared here.)"""
    import analyse
    sys.path.insert(0, str(ROOT / "tools" / "assets"))
    import export_levels
    import render_round as rr
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    for stage in (0, 9, 21, 27):
        _start_stage(emu, stage)
        lv, rd = emu.u16(0xFF44), emu.u16(0xFF46)
        ram, vram, cram, calls = rr.build_state(rom.data, a, lv, rd)
        hdr = rr.round_header(rom.data, lv, rd)
        r = emu.ram()
        col = export_levels.collision_table(rom.data, rr.u16(rom.data, hdr + 4))
        assert list(r[0x1400:0x1500]) == col, stage
        pa = export_levels.plane_header(rom.data, hdr + 14)
        m, n = pa["map_ram"] & 0xFFFF, pa["rows"] * pa["width"]
        assert r[m:m + n] == ram[m:m + n], stage
        used = set(ram[m:m + n])
        for b in used:
            assert r[8 * b:8 * b + 8] == ram[8 * b:8 * b + 8], (stage, b)
