#!/usr/bin/env python3
"""Record reference runs of the original game (docs/verification.md,
"Reference runs").

    reference_runs.py record [--out build/reference] [NAME ...]
    reference_runs.py check  [NAME ...]     re-record, compare with the hashes
    reference_runs.py hashes                write tests/fixtures/reference_hashes.json

Scenarios are defined in tests/fixtures/reference_scenarios.json. A
recording is gzip-compressed JSON lines, one per frame after the frame
has run:

    {"f": frame, "keys": "C+RIGHT", "pokes": [[addr, "hex"], ...],
     "gs": GameState, "stage": Stage, "fc": FrameCounter, "seed": RandomSeed,
     "cam": [CameraX, camera Y], "score": .., "power": .., "tries": ..,
     "items": .., "inv": InvincibilityTimer,
     "player": [type, flags, state, anim, x, y, vx, vy],
     "objs": [[slot, type, flags, state, anim, x, y, vx, vy], ...]}

x and y are 16.16 fixed point as signed integers (the slot's long at
+$10/+$14), vx/vy likewise (+$18/+$1C). "pokes" are the RAM writes made
before the frame ran: keep-alive and driver teleports (none for pure
input runs). The first line is a header with the scenario and the start
state's description.

The SHA-256 of the uncompressed JSON lines identifies a recording; the
digests depend on the ROM and on the emulator core (the reference core:
Genesis Plus GX as found by libretro_host.find_core). Recordings are
derived from the user's ROM and stay in build/ (git-ignored).

Beside each recording: NAME.ram0, the 64 KiB work RAM ($FF0000-$FFFFFF,
68000 byte order) before the first frame, which the native engine loads
its start state from; with --ram-log, NAME.ram.gz holds the RAM after
every frame. Neither is part of the digest.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser")]

import boss_fight  # noqa: E402
import object_census as oc  # noqa: E402

SCENARIOS = ROOT / "tests" / "fixtures" / "reference_scenarios.json"
HASHES = ROOT / "tests" / "fixtures" / "reference_hashes.json"
PLAYER = 0xDC00
STAGES = 28


def scenarios():
    out = []
    for sc in json.loads(SCENARIOS.read_text())["scenarios"]:
        if sc["start"] == "stages":
            for n in range(STAGES):
                out.append(dict(sc, name=f"stage_{n:02d}_idle", start=f"stage:{n}"))
        else:
            out.append(sc)
    return out


def keys_per_frame(sc):
    keys = [""] * sc["frames"]
    for first, count, buttons in sc.get("input", []):
        for f in range(first, min(first + count, sc["frames"])):
            keys[f] = buttons
    return keys


class LoggingHost:
    """Forwards to the host and logs every RAM write."""

    def __init__(self, h):
        self.h, self.log = h, []

    def write(self, addr, data):
        self.log.append([addr & 0xFFFF, bytes(data).hex()])
        self.h.write(addr, data)

    def __getattr__(self, name):
        return getattr(self.h, name)


def s32(b):
    return int.from_bytes(b, "big", signed=True)


def sample(r):
    def slot(s):
        return [int.from_bytes(r[s:s + 2], "big"), r[s + 2], r[s + 3], r[s + 0x0A],
                s32(r[s + 0x10:s + 0x14]), s32(r[s + 0x14:s + 0x18]),
                s32(r[s + 0x18:s + 0x1C]), s32(r[s + 0x1C:s + 0x20])]

    def w(a):
        return int.from_bytes(r[a:a + 2], "big")
    return {"gs": w(0xF300), "stage": w(0xFF42), "fc": w(0xF306), "seed": int.from_bytes(r[0xFF00:0xFF04], "big"),
            "cam": [w(0xFA84), w(0xFA80)], "score": int.from_bytes(r[0xF22C:0xF230], "big"),
            "power": w(0xF322), "tries": w(0xF324), "items": w(0xF320), "inv": r[0xF446],
            "player": slot(PLAYER),
            "objs": [[s] + slot(s)[:1] + slot(s)[1:] for s in oc.SLOTS
                     if s != PLAYER and w(s)]}


def record(h, sc, ram_log=None):
    """Returns the recording as JSON lines (str). The work RAM before the
    first frame is kept in record.ram0; with
    ram_log (a list) every frame's RAM after the frame is appended."""
    start = sc["start"]
    if start == "power_on":
        h.load_state(h.boot_state)
    else:
        assert start.startswith("stage:")
        assert boss_fight.reach(h, int(start[6:])), start
    keys = keys_per_frame(sc) if "input" in sc else None
    driver = boss_fight.Driver(int(start[6:])) if sc.get("driver") == "boss_fight" else None
    lh = LoggingHost(h)
    driver_end = None
    record.ram0 = h.ram()
    lines = [json.dumps({"scenario": sc, "start_state": {"gs": h.u16(0xF300), "stage": h.u16(0xFF42)}},
                        sort_keys=True, separators=(",", ":"))]
    for f in range(sc["frames"]):
        lh.log = []
        if driver:
            # the driver acts only while the round runs (it stops once the
            # boss is beaten and the game moves on)
            if driver_end is None:
                driver_end = driver.done(h, f)
            pressed = driver.step(lh, f) if driver_end is None else set()
            k = "+".join(sorted(pressed))
        else:
            if sc.get("keep_alive"):
                oc.keep_alive(lh)
            k = keys[f]
            pressed = {b for b in k.split("+") if b}
        h.run(1, pressed)
        if driver:
            driver.observe(h)
        rec = {"f": f, "keys": k, "pokes": lh.log}
        r = h.ram()
        if ram_log is not None:
            ram_log.append(r)
        rec.update(sample(r))
        lines.append(json.dumps(rec, sort_keys=True, separators=(",", ":")))
    return "\n".join(lines) + "\n"


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def host():
    from libretro_host import LibretroHost
    from common.rom import find_rom
    h = LibretroHost(find_rom(), workdir=str(ROOT / "build" / "emu"))
    h.calibrate_ram_order()
    h.boot_state = h.save_state()
    return h


def load(path):
    """A recording as (header, frames)."""
    with gzip.open(path, "rt") as f:
        lines = f.read().splitlines()
    return json.loads(lines[0]), [json.loads(x) for x in lines[1:]]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("command", choices=["record", "check", "hashes"])
    ap.add_argument("names", nargs="*")
    ap.add_argument("--out", default=str(ROOT / "build" / "reference"))
    ap.add_argument("--ram-log", action="store_true",
                    help="also write NAME.ram.gz: every frame's 64 KiB work RAM (debugging divergences)")
    args = ap.parse_args(argv)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    chosen = [sc for sc in scenarios() if not args.names or sc["name"] in args.names]
    h = host()
    known = json.loads(HASHES.read_text()) if HASHES.exists() else {}
    digests, bad = {}, []
    for sc in chosen:
        log = [] if args.ram_log else None
        text = record(h, sc, log)
        d = digest(text)
        if args.command in ("record", "hashes"):
            (out / f"{sc['name']}.ram0").write_bytes(record.ram0)
            if log is not None:
                with gzip.open(out / f"{sc['name']}.ram.gz", "wb", compresslevel=3) as fh:
                    fh.write(b"".join(log))
        digests[sc["name"]] = d
        if args.command in ("record", "hashes"):
            with gzip.open(out / f"{sc['name']}.jsonl.gz", "wt", compresslevel=6) as fh:
                fh.write(text)
        status = ""
        if args.command == "check":
            status = "ok" if known.get(sc["name"]) == d else f"MISMATCH (expected {known.get(sc['name'])})"
            if status != "ok":
                bad.append(sc["name"])
        print(f"{sc['name']:16s} {sc['frames']:6d} frames  {d[:16]}  {status}", flush=True)
    if args.command == "hashes":
        known.update(digests)
        HASHES.write_text(json.dumps(dict(sorted(known.items())), indent=1) + "\n")
        print(f"wrote {HASHES}")
    if bad:
        sys.exit(f"{len(bad)} recording(s) differ: {' '.join(bad)}")


if __name__ == "__main__":
    main()
