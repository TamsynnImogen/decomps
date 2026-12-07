#!/usr/bin/env python3
"""Whole-machine snapshots of the original at the end of each frame's game
logic: the moment the 68000 enters WaitVBlank ($0095B8).

    frame_snapshots.py [--out build/m7/frames] [--frames N] [NAME ...]

For each reference scenario (tests/fixtures/reference_scenarios.json,
driven exactly as reference_runs.py drives it) the hooked core
(tools/build/setup_gpgx_trace.sh) stops at every WaitVBlank entry and
records the 68000 registers, work RAM, VRAM, CRAM, VSRAM, the VDP
registers and Z80 RAM. The native engine starts from the first snapshot
and must reproduce every later one (native/gameplay/tests/frames.rs).

Why this point and not the frame boundary of reference_runs: a libretro
frame ends at the last scan line, while the game is half-way through the
next frame's logic. At WaitVBlank the logic of a frame is complete and the
VBlank handler has not run yet, a point a native engine without cycle
timing can reproduce.

File NAME.snap (git-ignored, derived from the user's ROM):
    "COIS" u32 version 2, u32 header length, JSON header,
    u32 frame count, per frame the pad byte (JoyHeld layout: up, down,
    left, right, B, C, A, start from bit 0),
    u32 poke count, per poke u32 frame, u16 address, u16 length, bytes,
    then per snapshot: u32 retro frame, u32 compressed length, zlib of
    (record XOR previous record), a record being
      18 x u32 registers (d0-d7, a0-a7, pc, sr), 64 KiB RAM, 64 KiB VRAM,
      64 x u16 CRAM, 40 x u16 VSRAM, 32 VDP registers, 8 KiB Z80 RAM
    all in 68000 (big-endian) byte order; CRAM as the 68000 writes it
    (----BBB-GGG-RRR-).
The JSON header holds the scenario and per snapshot the keys of the frame
and the RAM writes (pokes) the scenario made before the frame.

With --video N, NAME.video holds the core's picture of every Nth
libretro frame: per frame i32 frame, u16 width, u16 height, u32 length,
zlib of the RGB565 pixels (little-endian, no padding). The native
renderer must draw the same picture from the snapshot taken in the frame
before (native/recomp/tests/video.rs).
"""

from __future__ import annotations

import argparse
import ctypes as C
import json
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]

import boss_fight  # noqa: E402
import object_census as oc  # noqa: E402
import reference_runs as rr  # noqa: E402
from insn_trace import TRACE_CORE  # noqa: E402

WAIT_VBLANK = 0x0095B8
RECORD = 18 * 4 + 0x10000 + 0x10000 + 128 + 80 + 32 + 0x2000
BREAK_CB = C.CFUNCTYPE(None)
SOUND_CB = C.CFUNCTYPE(None, C.c_int, C.c_uint, C.c_uint)


def swap16(b: bytes) -> bytes:
    x = bytearray(b)
    x[0::2], x[1::2] = b[1::2], b[0::2]
    return bytes(x)


class Snapshotter:
    def __init__(self, h):
        self.h, lib = h, h.lib
        lib.m68k_get_reg.restype = C.c_uint
        lib.m68k_get_reg.argtypes = [C.c_int]
        self.vram = (C.c_uint8 * 0x10000).in_dll(lib, "vram")
        self.cram = (C.c_uint16 * 0x40).in_dll(lib, "cram")
        self.vsram = (C.c_uint16 * 0x40).in_dll(lib, "vsram")
        self.reg = (C.c_uint8 * 0x20).in_dll(lib, "reg")
        self.zram = (C.c_uint8 * 0x2000).in_dll(lib, "zram")
        self.pc = C.c_uint.in_dll(lib, "coi_break_pc")
        self.cbp = C.c_void_p.in_dll(lib, "coi_break_cb")
        self.scb = C.c_void_p.in_dll(lib, "coi_sound_cb")
        self._cb = BREAK_CB(self._hit)
        self._scb = SOUND_CB(self._sound)
        self.records = []      # (retro frame, bytes)
        self.sound = []        # (retro frame, port, clock, value)

    def _sound(self, port, clock, value):
        self.sound.append((self.h.frame_number, port, clock, value & 0xFF))

    def _hit(self):
        self.records.append((self.h.frame_number, self.snapshot()))

    def snapshot(self) -> bytes:
        lib = self.h.lib
        regs = b"".join(struct.pack(">I", lib.m68k_get_reg(i) & 0xFFFFFFFF) for i in range(18))
        cram = b"".join(struct.pack(">H", ((c & 0x1C0) << 3) | ((c & 0x38) << 2) | ((c & 7) << 1))
                        for c in self.cram)
        vsram = b"".join(struct.pack(">H", v & 0x7FF) for v in self.vsram[:40])
        rec = (regs + self.h.ram() + swap16(bytes(self.vram)) + cram + vsram
               + bytes(self.reg) + bytes(self.zram))
        assert len(rec) == RECORD
        return rec

    def enable(self):
        self.pc.value = WAIT_VBLANK
        self.cbp.value = C.cast(self._cb, C.c_void_p).value
        self.scb.value = C.cast(self._scb, C.c_void_p).value
        self.h.lib.set_cpu_hook(C.cast(self.h.lib.coi_break_hook, C.c_void_p))

    def disable(self):
        self.h.lib.set_cpu_hook(None)


def host():
    from libretro_host import LibretroHost
    from common.rom import find_rom
    h = LibretroHost(find_rom(), core=str(TRACE_CORE), workdir=str(ROOT / "build" / "emu"))
    h.lib.set_cpu_hook.argtypes = [C.c_void_p]
    h.calibrate_ram_order()
    h.boot_state = h.save_state()
    return h


def record(h, sc, frames=None, video_every=0):
    """Drives the scenario like reference_runs.record; returns (header,
    records, video frames)."""
    start = sc["start"]
    if start == "power_on":
        h.load_state(h.boot_state)
    else:
        assert boss_fight.reach(h, int(start[6:])), start
    n = min(sc["frames"], frames or sc["frames"])
    keys = rr.keys_per_frame(sc) if "input" in sc else None
    driver = boss_fight.Driver(int(start[6:])) if sc.get("driver") == "boss_fight" else None
    lh = rr.LoggingHost(h)
    s = Snapshotter(h)
    s.enable()
    driver_end = None
    frame_log = []
    video = []
    first = h.frame_number
    try:
        for f in range(n):
            lh.log = []
            if driver:
                if driver_end is None:
                    driver_end = driver.done(h, f)
                pressed = driver.step(lh, f) if driver_end is None else set()
                k = "+".join(sorted(pressed))
            else:
                if sc.get("keep_alive"):
                    oc.keep_alive(lh)
                k = keys[f]
                pressed = {b for b in k.split("+") if b}
            frame_log.append({"keys": k, "pokes": lh.log})
            h.run(1, pressed)
            if video_every and f % video_every == 0 and h.frame:
                data, w, ht, pitch = h.frame
                assert h.pixel_format != 1, "expects RGB565/XRGB1555 frames"
                px = b"".join(data[y * pitch:y * pitch + w * 2] for y in range(ht))
                video.append((f, w, ht, px))
            if driver:
                driver.observe(h)
    finally:
        s.disable()
    # retro frame numbers relative to the scenario's first frame
    # (the callback runs inside retro_run, before frame_number advances)
    recs = [(fn - first, r) for fn, r in s.records]
    header = {"scenario": sc, "frames": frame_log, "wait_vblank": WAIT_VBLANK}
    record.sound = [(fn - first, p, c, v) for fn, p, c, v in s.sound]
    return header, recs, video


def write_sound(path, writes):
    """NAME.sound: "COIW", then per sound-chip write i32 libretro frame,
    u16 port ($100 | YM2612 port 0-3, $200 PSG), u32 master clock within
    the core's frame (see sound_log.py on its offset), u8 value."""
    with open(path, "wb") as f:
        f.write(b"COIW")
        for fn, p, c, v in writes:
            f.write(struct.pack(">iHIB", fn, p, c, v))


def write_video(path, video):
    with open(path, "wb") as f:
        for fn, w, ht, px in video:
            z = zlib.compress(px, 1)
            f.write(struct.pack(">iHHI", fn, w, ht, len(z)) + z)


PAD_BITS = {"UP": 0, "DOWN": 1, "LEFT": 2, "RIGHT": 3, "B": 4, "C": 5, "A": 6, "START": 7}


def pad_byte(keys):
    return sum(1 << PAD_BITS[k] for k in keys.split("+") if k)


def write(path, header, recs):
    hb = json.dumps(header, separators=(",", ":")).encode()
    frames = header["frames"]
    pokes = [(f, a, bytes.fromhex(d)) for f, fr in enumerate(frames) for a, d in fr["pokes"]]
    with open(path, "wb") as f:
        f.write(b"COIS" + struct.pack(">II", 2, len(hb)) + hb)
        f.write(struct.pack(">I", len(frames)) + bytes(pad_byte(fr["keys"]) for fr in frames))
        f.write(struct.pack(">I", len(pokes)))
        for fn, a, d in pokes:
            f.write(struct.pack(">IHH", fn, a, len(d)) + d)
        prev = bytes(RECORD)
        for fn, r in recs:
            x = (int.from_bytes(r, "little") ^ int.from_bytes(prev, "little")).to_bytes(RECORD, "little")
            z = zlib.compress(x, 1)
            f.write(struct.pack(">iI", fn, len(z)) + z)
            prev = r


def read(path):
    """(header, [(retro frame, record bytes)])."""
    data = Path(path).read_bytes()
    assert data[:4] == b"COIS"
    ver, hl = struct.unpack(">II", data[4:12])
    assert ver == 2
    header = json.loads(data[12:12 + hl])
    pos = 12 + hl
    nf, = struct.unpack(">I", data[pos:pos + 4])
    pos += 4 + nf
    npk, = struct.unpack(">I", data[pos:pos + 4])
    pos += 4
    for _ in range(npk):
        pos += 8 + struct.unpack(">IHH", data[pos:pos + 8])[2]
    prev, out = bytes(RECORD), []
    while pos < len(data):
        fn, zl = struct.unpack(">iI", data[pos:pos + 8])
        x = zlib.decompress(data[pos + 8:pos + 8 + zl])
        r = (int.from_bytes(x, "little") ^ int.from_bytes(prev, "little")).to_bytes(RECORD, "little")
        out.append((fn, r))
        prev, pos = r, pos + 8 + zl
    return header, out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("names", nargs="*")
    ap.add_argument("--out", default=str(ROOT / "build" / "m7" / "frames"))
    ap.add_argument("--frames", type=int, help="record at most N frames per scenario")
    ap.add_argument("--video", type=int, default=0, metavar="N",
                    help="also store the core's picture of every Nth frame (NAME.video)")
    args = ap.parse_args(argv)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    h = host()
    for sc in rr.scenarios():
        if args.names and sc["name"] not in args.names:
            continue
        header, recs, video = record(h, sc, args.frames, args.video)
        write(out / f"{sc['name']}.snap", header, recs)
        if args.video:
            write_video(out / f"{sc['name']}.video", video)
        write_sound(out / f"{sc['name']}.sound", record.sound)
        frames = [fn for fn, _ in recs]
        lag = sum(1 for a, b in zip(frames, frames[1:]) if b - a > 1)
        multi = len(frames) - len(set(frames))
        print(f"{sc['name']:16s} {len(header['frames']):6d} frames {len(recs):6d} snapshots "
              f"(frames without one: {lag}, frames with two: {multi})", flush=True)


if __name__ == "__main__":
    main()
