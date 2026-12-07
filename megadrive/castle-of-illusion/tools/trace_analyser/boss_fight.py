#!/usr/bin/env python3
"""Fight each boss in the emulator and record its health field
(docs/bosses.md).

    boss_fight.py [--hard] [STAGE ...]   default: all six boss stages

--hard writes Difficulty ($FFFF0D) = 1 on every frame until the round
is running, as the options screen would have set it.

The player is kept alive (POWER, tries and invincibility rewritten each
frame, as object_census.keep_alive does) and teleported above a live
object every 90 frames. It then jumps and holds Down, which bounces on
whatever is below. For the 4-3 boss (stage 26) the player waits instead
until the head ($C9) can be hit (head state 4, phase +$26 not 1 or 2).
It then drops onto the head and is moved 150 px away afterwards: the
body chooses its moves from the player's position ($01395E), and a player
left inside it holds it between two states.

Prints, per stage, the sequence of values the watched field took and how
the fight ended (game state left $0E, or the final boss's walk-off state);
"gone" marks the watched object leaving its slot. In 4-3 the player is
then teleported onto the gem ($4D) the round leaves behind; the other
fights reach their gem by the rotation through live objects.
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]

import object_census as oc  # noqa: E402

PLAYER = 0xDC00
# stage -> (watched slot type, field offset); see docs/bosses.md
WATCH = {4: (0xD9, 0x2A), 8: (0xD4, 0x2A), 12: (0xDB, 0x2A),
         22: (0xCB, 0x27), 26: (0xC8, 0x2A), 27: (0xE1, 0x29)}


def field_value(r, typ, off):
    for s in oc.SLOTS:
        if s != PLAYER and oc.u16(r, s) == typ:
            return r[s + off]
    return None


def reach(h, stage, difficulty=0):
    """object_census.reach_gameplay_at, with Difficulty forced."""
    h.load_state(h.boot_state)
    for i in range(6000):
        h.write(0xFF0D, bytes([difficulty]))
        if i < 400:
            h.run(1)
            continue
        if h.u16(0xF300) == 0x0E and h.u16(PLAYER) == 1 and h.u16(0xFF42) == stage:
            h.run(40)
            return True
        if h.u16(0xF300) != 0x0E:
            h.write(0xFF42, stage.to_bytes(2, "big"))
        h.run(1, {"START"} if (i // 8) % 2 else set())
    return False


class Driver:
    """The fight loop one frame at a time: step(h, i) makes this frame's
    RAM writes (keep-alive, teleports) and returns the buttons to hold.
    Also used by reference_runs.py, which logs the writes."""

    def __init__(self, stage):
        self.stage = stage
        self.typ, self.off = WATCH.get(stage, (None, None))
        self.seq, self.k, self.cooldown = [], 0, 0

    def done(self, h, i):
        if h.u16(0xF300) != 0x0E:
            return f"game state ${h.u16(0xF300):02X} at frame {i}"
        if h.u8(PLAYER + 3) >= 0x2C:
            return f"player state ${h.u8(PLAYER + 3):02X} (final walk) at frame {i}"
        return None

    def step(self, h, i):
        oc.keep_alive(h)
        r = h.ram()
        keys = set()
        if self.stage == 26 and self.seq and self.seq[-1] == "gone":
            gems = [s for s in oc.SLOTS if oc.u16(r, s) == 0x4D]
            if gems and i % 30 == 0:
                oc.teleport(h, oc.s32(r[gems[0] + 0x10:gems[0] + 0x12]), oc.s32(r[gems[0] + 0x14:gems[0] + 0x16]))
        elif self.stage == 26:
            if self.cooldown == 0 and oc.u16(r, 0xD440) == 0xC9 and r[0xD443] == 4 and r[0xD466] not in (1, 2):
                oc.teleport(h, oc.s32(r[0xD450:0xD452]), oc.s32(r[0xD454:0xD456]) - 40)
                self.cooldown = 60
            if self.cooldown:
                self.cooldown -= 1
                keys = {"C"} if self.cooldown > 57 else {"DOWN"}
                if self.cooldown == 0:
                    bx = oc.s32(h.ram()[0xD490:0xD492])
                    oc.teleport(h, bx + 150 if bx < 250 else bx - 150, 440)
        else:
            if i % 90 == 0:
                objs = [s for s in oc.SLOTS if s != PLAYER and oc.u16(r, s) and not r[s + 2] & 4]
                if objs:
                    s = objs[self.k % len(objs)]
                    self.k += 1
                    oc.teleport(h, max(16, oc.s32(r[s + 0x10:s + 0x12])), max(16, oc.s32(r[s + 0x14:s + 0x16]) - 72))
            j = i % 90
            keys = {"C"} if j < 2 else {"DOWN"} if j < 60 else set()
        return keys

    def observe(self, h):
        if self.typ is None:
            return
        v = field_value(h.ram(), self.typ, self.off)
        if v is None and self.seq and self.seq[-1] != "gone":
            self.seq.append("gone")
        elif v is not None and (not self.seq or self.seq[-1] != v):
            self.seq.append(v)


def fight(h, stage, frames=40000, difficulty=0):
    assert reach(h, stage, difficulty), stage
    drv, end = Driver(stage), None
    for i in range(frames):
        oc.keep_alive(h)
        end = drv.done(h, i)
        if end:
            break
        h.run(1, drv.step(h, i))
        drv.observe(h)
    return drv.seq, end


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    from libretro_host import LibretroHost
    from common.rom import find_rom
    h = LibretroHost(find_rom(), workdir=str(ROOT / "build" / "emu"))
    h.calibrate_ram_order()
    h.boot_state = h.save_state()
    hard = "--hard" in argv
    for stage in [int(a) for a in argv if a != "--hard"] or WATCH:
        seq, end = fight(h, stage, difficulty=int(hard))
        typ, off = WATCH[stage]
        print(f"stage {stage}: ${typ:02X} +${off:02X} {seq}; {end or 'still in the round'}", flush=True)


if __name__ == "__main__":
    main()
