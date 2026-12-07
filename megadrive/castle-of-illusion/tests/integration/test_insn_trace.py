"""Instruction-level traces (tools/trace_analyser/insn_trace.py) from the
hooked Genesis Plus GX core built by tools/build/setup_gpgx_trace.sh.
Skipped when that core has not been built."""

import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"),
                str(ROOT / "tools" / "disassembler"), str(ROOT / "tools" / "build")]

from insn_trace import TRACE_CORE, InsnTracer  # noqa: E402

pytestmark = pytest.mark.skipif(not TRACE_CORE.is_file(),
                                reason="trace core not built (tools/build/setup_gpgx_trace.sh)")

VBLANK_HANDLER = 0x00CF92


@pytest.fixture(scope="module")
def traced(rom):
    """Reference core and trace core side by side, forest stage, the
    tracer on from frame 1300: the end of the stage intro, the level load
    (GameState $0C) and the first gameplay frames."""
    import libretro_host
    import shift_test
    try:
        libretro_host.find_core()
    except FileNotFoundError as e:
        pytest.skip(str(e))
    ref = libretro_host.LibretroHost(rom.path, workdir=ROOT / "build" / "emu")
    tr = libretro_host.LibretroHost(rom.path, core=str(TRACE_CORE), workdir=ROOT / "build" / "emu2")
    t = InsnTracer(tr, memory=True)
    shift_test.STAGE = 0
    diff, per_frame = [], []
    try:
        for f in range(1500):
            k1, k2 = shift_test.drive(ref, f), shift_test.drive(tr, f)
            ref.run(1, k1)
            if f >= 1300:
                before = len(t.pcs)
                with t:
                    tr.run(1, k2)
                per_frame.append((tr.u16(0xFFF300), t.pcs[before:]))
            else:
                tr.run(1, k2)
            if ref.ram() != tr.ram():
                diff.append(f)
    finally:
        shift_test.STAGE = None
    return t, diff, per_frame, tr


def test_trace_core_matches_reference_core(traced):
    """The hook build runs the game exactly like the reference core: work
    RAM identical after every frame, traced or not."""
    _, diff, _, _ = traced
    assert diff == []


def test_traced_code_is_known_to_static_analysis(traced, rom):
    """Every executed ROM instruction is one the analyser traced (nothing
    the disassembly shows as data runs)."""
    import analyse
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    t, _, _, _ = traced
    rom_pcs = {p for p in t.pcs if p < len(rom.data)}
    assert rom_pcs and not sorted(p for p in rom_pcs if p not in a.instructions)


def test_vblank_handler_runs_once_per_frame(traced):
    """VBlankHandler ($00CF92) is entered exactly once in each emulated
    frame of gameplay (GameState $0E)."""
    _, _, per_frame, _ = traced
    play = [fr for gs, fr in per_frame if gs == 0x0E]
    assert len(play) > 50 and all(fr.count(VBLANK_HANDLER) == 1 for fr in play)


def test_no_vblank_while_level_loads(traced):
    """During the level load (GameState $0C, ~80 frames) VBlankHandler is
    never entered: LoadVDPRegisterTable writes register 1 = $14 (V-int
    off) at $00ACB6 and $00964A turns it back on ($8174) when play starts.
    The load's time is spent in the Nemesis decoder."""
    _, _, per_frame, _ = traced
    load = [fr for gs, fr in per_frame if gs == 0x0C]
    assert len(load) > 50
    # The first two $0C frames still have their VBlank: the $8114 write
    # comes after it in the second frame.
    assert all(VBLANK_HANDLER in fr for fr in load[:2])
    assert all(VBLANK_HANDLER not in fr for fr in load[2:])


def test_memory_accesses_recorded(traced):
    """With memory=True the tracer sees bus writes (width in bytes); the
    frame counter ($FFF306) is written by the VBlank epilogue, and the
    register-1 writes around the load appear on the VDP control port."""
    t, _, _, _ = traced
    writes = {addr for _, rw, _, addr, _ in t.accesses if rw == "w"}
    assert 0xFFF306 in writes or 0xFFF307 in writes
    reg1 = [v for _, rw, w, addr, v in t.accesses if rw == "w" and w == 2
            and addr == 0xC00004 and v >> 8 == 0x81]
    assert 0x8114 in reg1 and 0x8174 in reg1


def test_sound_log_vgm(rom):
    """Sound-test entry 0 (song $81) recorded as chip writes: YM2612 key
    on/off (register $28) and PSG writes appear, times are monotonic, and
    the VGM has a valid header and total length. (Opens its own host on
    the same core library, which resets the `traced` fixture's host:
    keep this test after the ones using that fixture.)"""
    import struct
    import sound_log
    w, _ = sound_log.capture(0, 180)
    times = [m for m, _, _, _ in w]
    assert times == sorted(times)
    fm_regs = [v for _, chip, port, v in w if chip == "fm" and port == 0]
    assert 0x28 in fm_regs and any(chip == "psg" for _, chip, _, _ in w)
    v = sound_log.to_vgm(w)
    assert v[:4] == b"Vgm " and struct.unpack_from("<I", v, 0x04)[0] == len(v) - 4
    assert abs(struct.unpack_from("<I", v, 0x18)[0] / 44100 - times[-1] / sound_log.MCLK) < 0.01


def test_sequencer_model_matches_game(rom):
    """tools/assets/sound_sequencer.py, from the song data alone, predicts
    every FM key-on (timer-A tick, channel, frequency word) and every PSG
    tone write (tick, both bytes) the game makes for four sound-test songs
    over 20 s: $81 (already playing: mid-song capture, divider changes,
    modulation), $89 (a duration before the first note), $93 and $87
    (PSG note cut). A one-off run over all 25 entries for 60 s each
    matched all 24,171 key-ons and 205,356 tone writes. (Same library
    caveat as test_sound_log_vgm.)"""
    import sound_log
    import sound_compare
    ids = rom.data[sound_log.SOUND_TEST_IDS:sound_log.SOUND_TEST_IDS + 25]
    host = None
    for index in (0, 15, 6, 5):
        w, host = sound_log.capture(index, 20 * 60, host)
        r = sound_compare.compare(w, ids[index], rom.data)
        assert r["log"] > 50 and r["diff"] is None and r["equal"] == r["log"] == r["model"], (index, r)
        assert r["psg_log"] > 1000 and r["psg_diff"] is None and r["psg_model"] == r["psg_log"], (index, r)
