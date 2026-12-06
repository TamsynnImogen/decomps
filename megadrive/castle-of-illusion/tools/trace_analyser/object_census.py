#!/usr/bin/env python3
"""Object census: play every stage in the emulator and record every object
that comes alive, with its sprite drawn exactly as the game draws it.

    object_census.py [--stages 0-27] [--frames 90] [--out build/census]

For each stage: start a new game with Stage ($FFFF42) forced, then teleport
the player (at rest, just left of and above each placed object, in order of
x) and run `--frames` frames there with POWER, tries and invincibility
refilled. Every frame, every live slot ($FFD000 48 slots, $FFDC40 15 slots)
is read: type, state, flags, param (+$29), position, velocity, animation
table (+$06), animation (+$0A), frame (+$0B), tile base (+$04).

Each new (type, animation table, animation, frame) seen while the object is
displayed is drawn from the emulator's VRAM and palette with the verified
mapping decoder (tools/assets/sprites.py) and kept as a PNG under
OUT/sprites/. OUT/census.json summarises every type: stages, how many
objects, states, params, animation ids, velocity ranges, how far each
object moved, lifetimes, and the types alive when it first appeared
(candidate parents).

Teleporting is an experiment setup, not play: objects see the player
arrive from nowhere, and anything gated on the player's route may differ.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"),
                str(ROOT / "tools" / "disassembler")]

from common.rom import load_rom  # noqa: E402
from libretro_host import LibretroHost  # noqa: E402
from montage import write_png  # noqa: E402
from assets.sprites import frame_mapping, render_frame  # noqa: E402
from assets.spawns import round_objects  # noqa: E402
from assets.compression import nemesis_decompress  # noqa: E402

PLAYER = 0xDC00
SLOTS = [0xD000 + 0x40 * i for i in range(48)] + [PLAYER] + \
    [0xDC40 + 0x40 * i for i in range(15)]
STAGE_LEVEL, STAGE_ROUND = 0x00A008, 0x00A024
ART_LISTS = 0x003D1C


def s32(b):
    return int.from_bytes(b, "big", signed=True)


def u16(b, a):
    return b[a] << 8 | b[a + 1]


def u32(b, a):
    return u16(b, a) << 16 | u16(b, a + 2)


def reach_gameplay_at(h, stage):
    """New game with Stage forced until the round is running."""
    h.load_state(h.boot_state)
    h.run(400)
    h.run(6, {"START"})
    h.run(300)
    h.run(6, {"START"})
    for i in range(5000):
        if h.u16(0xF300) == 0x0E and h.u16(PLAYER) == 1 and h.u16(0xFF42) == stage:
            h.run(40)
            return True
        if h.u16(0xF300) != 0x0E:
            h.write(0xFF42, stage.to_bytes(2, "big"))
        h.run(1, {"START"} if (i // 8) % 2 else set())
    return False


def keep_alive(h):
    h.write(0xF322, (3).to_bytes(2, "big"))      # POWER
    h.write(0xF324, (3).to_bytes(2, "big"))      # tries
    h.write(0xF446, bytes([0x5B]))               # invincibility
    h.write(0xF320, (9).to_bytes(2, "big"))      # throwable items


def action_keys(i):
    """Per-frame input at a point: throw, then jump and hold Down (bounce
    attack), throw again."""
    if 10 <= i < 13 or 70 <= i < 73:
        return {"A", "B"}
    if 30 <= i < 32:
        return {"C"}
    if 32 <= i < 68:
        return {"DOWN"}
    return set()


def teleport(h, x, y):
    h.write(PLAYER + 0x10, ((x & 0xFFFF) << 16).to_bytes(4, "big"))
    h.write(PLAYER + 0x14, ((y & 0xFFFF) << 16).to_bytes(4, "big"))
    h.write(PLAYER + 0x18, bytes(8))


class Census:
    def __init__(self, rom, out):
        self.rom, self.d, self.out = rom, rom.data, Path(out)
        (self.out / "sprites").mkdir(parents=True, exist_ok=True)
        self.types = {}
        self.drawn = set()
        self.live = {}          # slot -> (type, first frame, x0, y0, stage, distance)
        self.ident = {}         # slot -> ((type, +$24), frame first seen)
        self.frame = 0
        self.game_states = {}
        self.fight_frames = 6000
        self.after_frames = 600

    def entry(self, t):
        return self.types.setdefault(t, {
            "stages": set(), "objects": 0, "states": set(), "params": set(),
            "anims": set(), "flags": set(), "vx": [0, 0], "vy": [0, 0],
            "moved": 0, "lifetimes": [], "parents": {}, "sprites": [],
            "max_pieces": 0})

    def step(self, h, keys, stage, alive=True):
        if alive:
            keep_alive(h)
        h.run(1, keys)
        self.frame += 1
        gs = h.u16(0xF300)
        self.game_states[gs] = self.game_states.get(gs, 0) + 1
        self.observe(h, stage)

    def observe(self, h, stage):
        r = h.ram()
        cur = {}
        for s in SLOTS:
            t = u16(r, s)
            if t:
                cur[s] = t
                self.ident[s] = self.ident.get(s) if self.ident.get(s, (None,))[0] == (t, u16(r, s + 0x24)) else ((t, u16(r, s + 0x24)), self.frame)
        # deaths / slot reuse
        for s, (t, f0, x0, y0, st, far) in list(self.live.items()):
            if cur.get(s) != t or self.ident.get(s, (None, -1))[1] > f0:
                self.entry(t)["lifetimes"].append(self.frame - f0)
                self.entry(t)["moved"] = max(self.entry(t)["moved"], far)
                del self.live[s]
        alive_types = sorted({t for t in cur.values()})
        vram = cram = None
        camx, camy = s32(r[0xFA84:0xFA86]), s32(r[0xFA80:0xFA82])
        for s, t in cur.items():
            e = self.entry(t)
            x, y = s32(r[s + 0x10:s + 0x14]) / 65536, s32(r[s + 0x14:s + 0x18]) / 65536
            if s not in self.live:
                e["objects"] += 1
                e["stages"].add(stage)
                for p in alive_types:
                    if p != t:
                        e["parents"][p] = e["parents"].get(p, 0) + 1
                self.live[s] = (t, self.frame, x, y, stage, 0)
            else:
                t0, f0, x0, y0, st, far = self.live[s]
                self.live[s] = (t0, f0, x0, y0, st, max(far, abs(x - x0) + abs(y - y0)))
            vx, vy = s32(r[s + 0x18:s + 0x1C]) / 65536, s32(r[s + 0x1C:s + 0x20]) / 65536
            e["vx"] = [min(e["vx"][0], vx), max(e["vx"][1], vx)]
            e["vy"] = [min(e["vy"][0], vy), max(e["vy"][1], vy)]
            e["states"].add(r[s + 3])
            e["params"].add(r[s + 0x29])
            e["flags"].add(r[s + 2])
            tab = u32(r, s + 6) & 0xFFFFFF
            anim, fr, base = r[s + 0xA], r[s + 0xB], u16(r, s + 4)
            if not (0x200 <= tab < len(self.d)):
                continue
            e["anims"].add((tab, anim))
            key = (t, tab, anim, fr)
            if key in self.drawn or r[s + 2] & 0x04:
                continue
            sx, sy = x - camx, y - camy
            if not (-32 <= sx < 352 and -32 <= sy < 256):
                continue
            try:
                mir, _, pcs = frame_mapping(self.d, tab, anim, fr)
            except (IndexError, ValueError):
                continue
            if not pcs or len(pcs) > 40:
                continue
            if vram is None:
                vram = h.vram()
                # live palette (PaletteBuffer); a line that is all black
                # (mid fade) is taken from the fade target at $FFF800
                cram = [u16(r, 0xF780 + 2 * i) for i in range(64)]
                for ln in range(4):
                    if not any(cram[16 * ln + 1:16 * ln + 16]):
                        cram[16 * ln:16 * ln + 16] = [u16(r, 0xF800 + 32 * ln + 2 * i) for i in range(16)]
            w, hh, rows, _ = render_frame(pcs, mir, base, vram, cram)
            if not w or w > 400 or hh > 400:
                continue
            self.drawn.add(key)
            name = f"{t:02X}_{stage:02d}_{tab:06X}_{anim:02X}_{fr:02X}.png"
            write_png(self.out / "sprites" / name, w, hh, rows)
            e["sprites"].append(name)
            e["max_pieces"] = max(e["max_pieces"], len(pcs))

    def run_stage(self, h, stage, frames):
        if not reach_gameplay_at(h, stage):
            print(f"stage {stage}: did not start", flush=True)
            return
        lv, rd = self.d[STAGE_LEVEL + stage], self.d[STAGE_ROUND + stage]
        objs = round_objects(self.d, lv, rd)
        recs = [r for g in objs["spawn_list"]["groups"].values() for r in g["records"]
                if "normal" in r["difficulties"]]
        recs += [r for r in objs["start_objects"]["records"] if "normal" in r["difficulties"]]
        points = sorted({(r["x"], r["y"]) for r in recs if r["x"] < 0x8000})
        self.live.clear()
        self.ident.clear()
        for i in range(frames):                       # as the round starts
            self.step(h, set(), stage)
        boss = len(points) <= 3
        last = None
        for x, y in points:
            if last and abs(x - last[0]) < 48 and abs(y - last[1]) < 48:
                continue
            last = (x, y)
            if not self._back(h, stage):
                break
            teleport(h, max(16, x - 72), max(16, y - 24))
            for i in range(frames):
                self.step(h, action_keys(i), stage)
        if boss:
            self.fight(h, stage, self.fight_frames)
        # round clear: stand on the last objects of the round
        for x, y in sorted(points, key=lambda p: -p[0])[:3]:
            if not self._back(h, stage):
                break
            teleport(h, max(16, x - 8), max(16, y - 16))
            for i in range(900):
                self.step(h, {"RIGHT"} if i % 60 < 30 else set(), stage)
        print(f"stage {stage} ({lv}-{rd}): {len(points)} points, "
              f"{len(self.types)} types so far, states {sorted(self.game_states)}", flush=True)

    def _back(self, h, stage):
        if h.u16(0xF300) != 0x0E or h.u16(0xFF42) != stage:
            return reach_gameplay_at(h, stage)
        return True

    def fight(self, h, stage, frames):
        """Bounce on live objects repeatedly (boss rounds). Stops when the
        game leaves the round (boss beaten), after running on for a while
        to record what follows."""
        k = 0
        hands_off = False
        for i in range(frames):
            if h.u16(0xF300) not in (0x0C, 0x0E):
                print(f"  stage {stage}: left gameplay at fight frame {i}, state {h.u16(0xF300):#x}", flush=True)
                for _ in range(self.after_frames):
                    self.step(h, {"START"} if _ > 3000 and _ % 400 == 399 else set(), stage)
                return
            if hands_off or h.u8(PLAYER + 3) >= 0x2C:
                # Final boss beaten: the player walks to the centre by
                # himself (state $2F, $00B404); teleports would stop it.
                hands_off = True
                self.step(h, set(), stage)
                continue
            if i % 100 == 0:
                r = h.ram()
                objs = [s for s in SLOTS if s != PLAYER and u16(r, s) and not r[s + 2] & 4]
                if objs:
                    s = objs[k % len(objs)]
                    k += 1
                    teleport(h, max(16, s32(r[s + 0x10:s + 0x12])), max(16, s32(r[s + 0x14:s + 0x16]) - 72))
            j = i % 100
            keys = {"C"} if j < 2 else {"DOWN"} if j < 60 else {"A", "B"} if 80 <= j < 83 else set()
            self.step(h, keys, stage)

    def game_over(self, h, stage=2):
        """Lose the last try in the stage 2 pit (block 18,14: collision type
        6, instant death; see test_collision_types), then follow the game
        over / continue screens, pressing Start now and then."""
        if not reach_gameplay_at(h, stage):
            return
        for attempt in range(4):
            h.write(0xF324, (1).to_bytes(2, "big"))   # last try (tries include this life)
            teleport(h, 18 * 16 + 8, 14 * 16 - 6)
            for i in range(600):
                self.step(h, set(), stage, alive=False)
                if h.u16(0xF300) not in (0x0C, 0x0E):
                    break
            if h.u16(0xF300) not in (0x0C, 0x0E):
                break
        for i in range(self.after_frames):
            self.step(h, {"START"} if i % 500 == 499 else set(), stage, alive=False)

    def summary(self):
        out = {}
        for t, e in sorted(self.types.items()):
            lt = e["lifetimes"]
            out[f"{t:02X}"] = {
                "stages": sorted(e["stages"]), "objects": e["objects"],
                "states": sorted(e["states"]), "params": sorted(e["params"]),
                "flags": sorted(e["flags"]),
                "anim_tables": sorted({f"{a:06X}" for a, _ in e["anims"]}),
                "anims": sorted({f"{a:06X}:{n:02X}" for a, n in e["anims"]}),
                "vx": e["vx"], "vy": e["vy"], "moved_px": round(e["moved"], 1),
                "lifetime_min": min(lt) if lt else None,
                "lifetime_max": max(lt) if lt else None,
                "alive_at_spawn": {f"{p:02X}": n for p, n in sorted(e["parents"].items())},
                "sprites": e["sprites"]}
        out["_game_states"] = {f"{k:02X}": v for k, v in sorted(self.game_states.items())}
        return out


def parse_range(s):
    out = []
    for part in s.split(","):
        a, _, b = part.partition("-")
        out += list(range(int(a), int(b or a) + 1))
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--stages", default="0-27")
    ap.add_argument("--frames", type=int, default=90)
    ap.add_argument("--out", default=str(ROOT / "build" / "census"))
    ap.add_argument("--fight-frames", type=int, default=6000)
    ap.add_argument("--after-frames", type=int, default=600,
                    help="frames recorded after a boss round ends")
    ap.add_argument("--no-game-over", action="store_true")
    ap.add_argument("--only-game-over", action="store_true")
    ap.add_argument("--rom")
    args = ap.parse_args(argv)
    rom = load_rom(args.rom)
    h = LibretroHost(rom.path, workdir=ROOT / "build" / "emu")
    h.calibrate_ram_order()
    h.boot_state = h.save_state()
    d = rom.data
    # VRAM calibration from the forest's first ArtList entry
    assert reach_gameplay_at(h, 0)
    g = ART_LISTS + u16(d, ART_LISTS)
    e = g + u16(d, g + 2)
    cmd, ptr = u32(d, e), u32(d, e + 4)
    h.calibrate_vram(nemesis_decompress(d, ptr)[0], (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14)
    c = Census(rom, args.out)
    c.fight_frames, c.after_frames = args.fight_frames, args.after_frames
    for st in [] if args.only_game_over else parse_range(args.stages):
        c.run_stage(h, st, args.frames)
        (Path(args.out) / "census.json").write_text(json.dumps(c.summary(), indent=1))
    if not args.no_game_over:
        c.game_over(h)
    print("after game over: states", sorted(c.game_states), flush=True)
    (Path(args.out) / "census.json").write_text(json.dumps(c.summary(), indent=1))
    print("types seen:", len(c.types))


if __name__ == "__main__":
    main()
