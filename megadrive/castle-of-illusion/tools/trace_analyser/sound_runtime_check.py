#!/usr/bin/env python3
"""Check the sound parser (tools/assets/sound.py) against the running driver.

From the options screen (no sound playing, nothing sends commands), each
song and effect is started by writing its id to the Z80 mailbox in a save
state (songs $1C0C, effects $1C0A, as PlaySound does). Every frame the Z80
RAM is read from the save state (LibretroHost.z80_ram) and the read
pointer (+3) of every active track block must be an element start found by
the parser. Mismatches are listed per id.

    sound_runtime_check.py [--frames 3000] [--fx-frames 900]

Takes a few minutes; writes nothing.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"), str(ROOT / "tools" / "assets")]

MUSIC_BLOCKS = [0x1C40] + [0x1C70 + 0x30 * i for i in range(6)] + [0x1D90, 0x1DC0]
FX_BLOCKS = [0x1E20 + 0x30 * i for i in range(8)]


def options_screen(h):
    h.ram_swapped = True
    h.run(3900, set())
    h.run(6, {"START"})
    for _ in range(600):
        h.run(1, set())
        if h.u16(0xFFF300) == 0x0A:
            break
    h.run(120, set())


def check(h, base, mailbox, sid, frames, blocks, starts):
    from sound import z2rom
    st = bytearray(base)
    st[h.z80_state_offset + mailbox] = sid
    h.load_state(bytes(st))
    checked, bad = 0, []
    for f in range(frames):
        h.run(1, set())
        z = h.z80_ram()
        for blk in blocks:
            if not z[blk] & 0x80:
                continue
            p = z[blk + 3] | z[blk + 4] << 8
            checked += 1
            try:
                ok = z2rom(p) in starts
            except ValueError:
                ok = False
            if not ok:
                bad.append((f, blk, p))
    return checked, bad


def main(argv=None):
    from common.rom import load_rom
    from libretro_host import LibretroHost
    from sound import SoundBank
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--frames", type=int, default=3000)
    ap.add_argument("--fx-frames", type=int, default=900)
    args = ap.parse_args(argv)
    rom = load_rom()
    sb = SoundBank(rom.data)
    h = LibretroHost(str(rom.path), workdir=str(ROOT / "build" / "emu"))
    options_screen(h)
    h.z80_ram()
    base = h.save_state()
    total = failures = 0
    for kind, ids, mailbox, frames, blocks in (
            ("song", sorted(sb.songs), 0x1C0C, args.frames, MUSIC_BLOCKS),
            ("effect", sorted(sb.effects), 0x1C0A, args.fx_frames, FX_BLOCKS)):
        for sid in ids:
            checked, bad = check(h, base, mailbox, sid, frames, blocks, sb.starts)
            total += checked
            failures += bool(bad)
            first = "" if not bad else \
                f"  first: frame {bad[0][0]} block ${bad[0][1]:04X} pointer ${bad[0][2]:04X}"
            print(f"{kind} ${sid:02X}: {checked} pointers, {len(bad)} not at an element start{first}",
                  flush=True)
    print(f"total {total} pointer checks; ids with mismatches: {failures}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
