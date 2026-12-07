#!/usr/bin/env python3
"""Regular enemies: what each one is, where it appears, what it is worth
and how it can be hit (docs/enemies.md).

    enemy_report.py [--census build/census/census.json]

For every type in EnemyGfxTable ($0589FC, all non-boss rounds) it lists:

* rounds and points (object +$2E; doubled on Hard), from the table;
* the hit checks its handler can reach. The walk starts at the handler
  and follows branches, calls (shared handler code included) and the
  state tables its instructions refer to, but not into the check
  routines themselves. Static, so a listed check may sit on a path the
  game never takes;
* speed ranges and lifetimes from the object census (emulator), when a
  census file is given.

The names come from docs/objects.md.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"), str(ROOT / "tools" / "assets")]

CHECKS = {"CheckBounced": "bounce", "CheckThrownItemHit": "item", "TouchDamagePlayer": "touch",
          "sub_0092B2": "touch'", "DefeatEnemy": "defeat", "DamagePlayer": "damage"}
LIMIT = 4000


def reach(a, start, handlers, check_addrs):
    """Instructions reachable from start; returns (checks found, insn count,
    truncated)."""
    tables_by_ref = {}
    for t in a.tables.values():
        for src in a.data_refs.get(t.addr, ()):
            tables_by_ref.setdefault(src, []).append(t)
    seen, todo, found = set(), [start], set()
    while todo and len(seen) < LIMIT:
        pc = todo.pop()
        while pc not in seen:
            ins = a.instructions.get(pc)
            if ins is None:
                break
            seen.add(pc)
            for t in tables_by_ref.get(pc, ()):
                for i in range(t.count):
                    p = t.addr + i * t.stride
                    if t.fmt == "word_abs":
                        todo.append(int.from_bytes(a.rom[p:p + 2], "big"))
                    elif t.fmt == "word_rel_u":
                        todo.append(t.addr + int.from_bytes(a.rom[p:p + 2], "big"))
                    elif t.fmt == "word_rel":
                        todo.append(t.addr + int.from_bytes(a.rom[p:p + 2], "big", signed=True))
                    elif t.fmt == "long_abs":
                        todo.append(int.from_bytes(a.rom[p:p + 4], "big") & 0xFFFFFF)
            tgt = ins.target
            if tgt is not None and ins.flow in ("jump", "cond", "call"):
                if tgt in check_addrs:
                    found.add(check_addrs[tgt])
                else:
                    todo.append(tgt)
            if ins.flow in ("jump", "return", "ijump", "halt"):
                break
            pc = ins.end
    return found, len(seen), bool(todo) and len(seen) >= LIMIT


def object_names():
    names = {}
    for line in (ROOT / "docs" / "objects.md").read_text().splitlines():
        m = re.match(r"\| `\$([0-9A-F]{2})` \| `\$[0-9A-F]{6}` \| ([^|]+) \|", line)
        if m:
            names[int(m.group(1), 16)] = m.group(2).strip()
    return names


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--census", default=str(ROOT / "build" / "census" / "census.json"))
    args = ap.parse_args(argv)
    import analyse
    import sprites
    from common.rom import load_rom
    rom = load_rom()
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    by_name = {s.name: addr for addr, s in a.symbols.items()}
    check_addrs = {by_name[n]: tag for n, tag in CHECKS.items() if n in by_name}
    d = rom.data
    # TypeHandlerTableW ($001D40, word addresses, types $00-$C7) and
    # TypeHandlerTableL ($001ED0, long addresses, types $C8-$ED)
    handler = {t: int.from_bytes(d[0x001D40 + 2 * t:0x001D42 + 2 * t], "big") for t in range(0xC8)}
    handler.update({t: int.from_bytes(d[0x001ED0 + 4 * (t - 0xC8):0x001ED4 + 4 * (t - 0xC8)], "big") & 0xFFFFFF
                    for t in range(0xC8, 0xEE)})
    handlers = set(handler.values())
    rounds_of, points_of = {}, {}
    for level, n in ((0, 6), (1, 4), (2, 4), (3, 10), (4, 4), (5, 1)):
        for rnd in range(n):
            for t, (_, pts) in sprites.round_enemies(rom.data, level, rnd).items():
                rounds_of.setdefault(t, []).append(f"{level}-{rnd}")
                points_of.setdefault(t, set()).add(pts)
    census = {}
    p = Path(args.census)
    if p.exists():
        census = json.loads(p.read_text())
    names = object_names()
    print("| Type | Name (docs/objects.md) | Rounds | Points | Hit checks reached | vx range (px/frame) | vy range | Census objects |")
    print("|---|---|---|---|---|---|---|---|")
    for t in sorted(rounds_of):
        found, n, trunc = reach(a, handler[t], handlers, check_addrs) if t in handler else (set(), 0, False)
        order = [v for v in CHECKS.values() if v in found]
        c = census.get(f"{t:02X}", {})
        vx = c.get("vx")
        vy = c.get("vy")
        print(f"| `${t:02X}` | {names.get(t, '?')} | {' '.join(rounds_of[t])} | "
              f"{'/'.join(str(x) for x in sorted(points_of[t]))} | {', '.join(order) or '—'}{' (walk truncated)' if trunc else ''} | "
              f"{f'{vx[0]:g} … {vx[1]:g}' if vx else '—'} | {f'{vy[0]:g} … {vy[1]:g}' if vy else '—'} | {c.get('objects', '—')} |")


if __name__ == "__main__":
    main()
