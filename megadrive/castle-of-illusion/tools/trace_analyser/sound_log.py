#!/usr/bin/env python3
"""Sound-chip register logs from the running game, as VGM.

Uses the hooked trace core (tools/build/setup_gpgx_trace.sh), which
reports every YM2612 and PSG write with its master-clock time. Songs and
effects are started through the options screen's sound test, as a player
would.

    sound_log.py --index 0 --seconds 60 --out build/sound/song.vgm
    sound_log.py --all --seconds 90 --outdir build/sound

The VGM files are recordings of the game's output: game content, kept
under build/ and never committed. They play in any VGM player and are the
reference the data-driven sequencer model (tools/assets/sound_sequencer.py)
is compared with.

Timing: the core's per-frame clock counters are not reset to exactly 0
each frame, so absolute time is reconstructed as a running sum: each
write's time is frame * 896,040 master clocks (NTSC, 262 lines x 3,420)
plus the in-frame clock, made monotonic.
"""

from __future__ import annotations

import argparse
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]

MCLK = 53_693_175            # NTSC master clock, Hz
FRAME_MCLK = 262 * 3420
YM_CLOCK = MCLK // 7         # 7,670,453
PSG_CLOCK = MCLK // 15       # 3,579,545
RATE = 44_100
SOUND_TEST_IDS = 0x009F1E    # 25 ids
SOUND_TEST_INDEX = 0xFFF41F


def capture(index: int, frames: int, host=None):
    """Start sound-test entry `index` and record `frames` frames of chip
    writes: [(mclk, chip, port, value)]."""
    from insn_trace import TRACE_CORE, InsnTracer
    from libretro_host import LibretroHost
    from common.rom import load_rom
    h = host
    if h is None:
        h = LibretroHost(str(load_rom().path), core=str(TRACE_CORE), workdir=str(ROOT / "build" / "emu2"))
        h.calibrate_ram_order()
        h.run(3900)
        h.run(6, {"START"})
        while h.u16(0xFFF300) != 0x0A:
            h.run(1)
        h.run(60)
        h.run(4, {"DOWN"})        # the sound test row
        h.run(30)
        h.options_state = h.save_state()
    else:
        h.load_state(h.options_state)
    t = InsnTracer(h, sound=True, cpu=False)
    h.write(SOUND_TEST_INDEX, bytes([index]))
    f0 = h.frame_number
    with t:
        h.run(frames)
    out, last = [], 0
    for frame, clk, chip, port, val in t.sound:
        m = max((frame - f0) * FRAME_MCLK + clk, last)
        last = m
        out.append((m, chip, port, val))
    return out, h


def to_vgm(writes) -> bytes:
    """VGM 1.50: YM2612 port writes paired into register writes, PSG
    bytes as is, waits in 44.1 kHz samples."""
    body = bytearray()
    latch = [0, 0]
    now = 0
    for m, chip, port, val in writes:
        s = m * RATE // MCLK
        while s > now:
            n = min(s - now, 0xFFFF)
            body += b"\x61" + struct.pack("<H", n)
            now += n
        if chip == "psg":
            body += bytes([0x50, val])
        elif port in (0, 2):
            latch[port >> 1] = val
        else:
            body += bytes([0x52 if port == 1 else 0x53, latch[port >> 1], val])
    body += b"\x66"
    hdr = bytearray(0x40)
    hdr[0:4] = b"Vgm "
    struct.pack_into("<I", hdr, 0x04, 0x40 + len(body) - 4)
    struct.pack_into("<I", hdr, 0x08, 0x150)
    struct.pack_into("<I", hdr, 0x0C, PSG_CLOCK)
    struct.pack_into("<I", hdr, 0x18, now)
    struct.pack_into("<I", hdr, 0x24, 60)
    struct.pack_into("<HB", hdr, 0x28, 0x0009, 16)
    struct.pack_into("<I", hdr, 0x2C, YM_CLOCK)
    struct.pack_into("<I", hdr, 0x34, 0x40 - 0x34)
    return bytes(hdr) + bytes(body)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--index", type=int, help="sound-test entry 0-24")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--seconds", type=float, default=60)
    ap.add_argument("--out")
    ap.add_argument("--outdir", default=str(ROOT / "build" / "sound"))
    args = ap.parse_args(argv)
    from common.rom import load_rom
    ids = load_rom().data[SOUND_TEST_IDS:SOUND_TEST_IDS + 25]
    frames = int(args.seconds * 60)
    todo = range(25) if args.all else [args.index]
    host = None
    for i in todo:
        w, host = capture(i, frames, host)
        path = Path(args.out) if args.out and not args.all else \
            Path(args.outdir) / f"soundtest_{i:02d}_id{ids[i]:02X}.vgm"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(to_vgm(w))
        fm = sum(1 for x in w if x[1] == "fm")
        print(f"{i:2d} id ${ids[i]:02X}: {len(w)} writes ({fm} FM ports, {len(w) - fm} PSG) -> {path}")


if __name__ == "__main__":
    main()
