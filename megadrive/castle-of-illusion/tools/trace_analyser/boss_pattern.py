#!/usr/bin/env python3
"""Record what each boss does when left alone (docs/bosses.md, "Patterns").

    boss_pattern.py [--frames 3000] [STAGE ...]

The round is started (boss_fight.reach) and the player stands at the
start, kept alive (POWER, tries and invincibility rewritten each frame),
with no input. For the boss slot (16, $FFD400) it prints each state
change of +$03 as (frame, state, x, y), the run lengths of each state,
and every object created in another slot (frame, type, position). A boss
that reacts to the player's position is only seen from where the player
stands.
"""

from __future__ import annotations

import argparse
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]

import boss_fight  # noqa: E402
import object_census as oc  # noqa: E402

BOSS = 0xD400


def record(h, stage, frames):
    assert boss_fight.reach(h, stage)
    r = h.ram()
    prev_types = {s: oc.u16(r, s) for s in oc.SLOTS}
    changes, spawns = [], []
    last = None
    for i in range(frames):
        oc.keep_alive(h)
        h.run(1)
        r = h.ram()
        st = r[BOSS + 3]
        if st != last:
            changes.append((i, st, oc.s32(r[BOSS + 0x10:BOSS + 0x12]), oc.s32(r[BOSS + 0x14:BOSS + 0x16])))
            last = st
        for s in oc.SLOTS:
            t = oc.u16(r, s)
            if t and t != prev_types[s] and s not in (BOSS, 0xDC00):
                spawns.append((i, t, oc.s32(r[s + 0x10:s + 0x12]), oc.s32(r[s + 0x14:s + 0x16])))
            prev_types[s] = t
    return oc.u16(h.ram(), BOSS), changes, spawns


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--frames", type=int, default=3000)
    ap.add_argument("stages", nargs="*", type=int)
    args = ap.parse_args(argv)
    from libretro_host import LibretroHost
    from common.rom import find_rom
    h = LibretroHost(find_rom(), workdir=str(ROOT / "build" / "emu"))
    h.calibrate_ram_order()
    h.boot_state = h.save_state()
    for stage in args.stages or list(boss_fight.WATCH):
        typ, changes, spawns = record(h, stage, args.frames)
        runs = Counter()
        for (f0, st, *_), (f1, *_r) in zip(changes, changes[1:] + [(args.frames,)]):
            runs[(st, f1 - f0)] += 1
        print(f"stage {stage}: boss slot type ${typ:02X}, {len(changes)} state changes")
        print("  first changes:", " ".join(f"{f}:{st}@({x},{y})" for f, st, x, y in changes[:40]))
        print("  state run lengths (state, frames) x count:",
              ", ".join(f"({st},{n})x{c}" for (st, n), c in sorted(runs.items())))
        kinds = Counter(t for _, t, _, _ in spawns)
        print("  spawned:", ", ".join(f"${t:02X} x{c}" for t, c in sorted(kinds.items())) or "nothing")
        print("  first spawns:", " ".join(f"{f}:${t:02X}@({x},{y})" for f, t, x, y in spawns[:20]))


if __name__ == "__main__":
    main()
