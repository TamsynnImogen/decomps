#!/usr/bin/env python3
"""Per-call test cases for the native port (docs/native-engine-architecture.md,
"Verifying translated routines").

    routine_cases.py [--routine player_body] [SCENARIO ...]
    routine_cases.py [--routine player_body] --fuzz N [--seed S]

Each reference scenario (tests/fixtures/reference_scenarios.json; default:
all of them) is replayed in the emulator exactly as reference_runs.py
records it. For each frame f >= 1 that is in a round (GameState $0E, a
player in its slot), the work RAM after frame f-1, with JoyHeld/JoyPressed
($FFF308) taken from frame f, is the input state of one case. The ROM
routine is executed on it with routine_runner (Unicorn: the game's own
instructions, no emulated hardware; PlaySound and the routines listed in
ROUTINES are stubbed) and the RAM it leaves is the expected output, except
$FFFC00-$FFFDFF, where the runner keeps its stack (copied from the input).
A translated routine given the same input must produce exactly that RAM.

The input is real game RAM but not exactly what the routine saw in the
console run (objects that run before the player in the same frame have
not run yet). That does not matter for the comparison: both
implementations start from the same bytes.

Output, in build/m7/ (derived from the user's ROM; git-ignored):

  SCENARIO.ROUTINE.cases, uncompressed:
    "COIC" u32 version=1, u32 entry address, u32 a0, u32 case count
    64 KiB  first input RAM
    per case: u32 frame,
              u32 n, n x (u16 offset, u8 value)   input  = previous input + these
              u32 m, m x (u16 offset, u8 value)   output = input + these
  fuzz.ROUTINE.cases (--fuzz): N inputs made from the recorded cases'
    inputs by perturbing the fields the routine reads (FUZZ below:
    state, animation, velocities, position, input, flags), to reach paths
    the recordings do not. Inputs on which the ROM routine does not return
    within the instruction limit, or faults, are dropped.
  ROUTINE.coverage.json: the ROM instructions the cases executed, by
    routine label, against all instructions statically reachable from the
    entry (stubs excluded): which paths the comparison covers.
"""

from __future__ import annotations

import argparse
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"),
                str(ROOT / "tools" / "disassembler")]

N = 0x10000
PLAY_SOUND = 0x079F86
# routine_runner's stack: STACK_TOP ($FFFE00) and the 512 bytes below
STACK_HI = 0xFE00
STACK_LO = STACK_HI - 0x200
GAME_STATE_ROUND = 0x0E
# name: (entry, a0, extra routines made to return at once)
ROUTINES = {
    # PlayerHandler, run by sub_00187C on the player slot
    "player": (0x00AEA2, 0xFFFFDC00, ()),
    # the same without the camera ($00F6E4), which is translated separately
    "player_body": (0x00AEA2, 0xFFFFDC00, (0x00F6E4,)),
}


def load_inputs(path):
    """Input RAMs of a case file."""
    d = path.read_bytes()
    n = struct.unpack(">I", d[16:20])[0]
    p = 20 + N
    cur = bytearray(d[20:p])
    out = []
    for _ in range(n):
        p += 4
        for k in range(2):
            m = struct.unpack(">I", d[p:p + 4])[0]
            p += 4
            if k == 0:
                for i in range(m):
                    off, v = struct.unpack(">HB", d[p + 3 * i:p + 3 * i + 3])
                    cur[off] = v
                out.append(bytes(cur))
            p += 3 * m
    return out


# Player-slot and RAM fields perturbed by --fuzz: (offset, size, generator).
def fuzz_player(r, rng):
    def put(off, size, v):
        r[off:off + size] = (v & ((1 << 8 * size) - 1)).to_bytes(size, "big")
    P = 0xDC00
    if rng.random() < 0.6:
        put(P + 0x03, 1, rng.randrange(0x33))
    if rng.random() < 0.5:
        put(P + 0x0A, 1, 2 * rng.randrange(39))
        put(P + 0x0B, 1, rng.randrange(4))
        put(P + 0x0C, 1, rng.randrange(8))
    if rng.random() < 0.7:
        put(P + 0x18, 4, rng.randrange(-0x50000, 0x50000))
    if rng.random() < 0.7:
        put(P + 0x1C, 4, rng.randrange(-0x70000, 0x70000))
    if rng.random() < 0.5:
        x = int.from_bytes(r[P + 0x10:P + 0x14], "big") + rng.randrange(-0x400000, 0x400000)
        put(P + 0x10, 4, max(x, 0x100000))
        y = int.from_bytes(r[P + 0x14:P + 0x18], "big") + rng.randrange(-0x400000, 0x400000)
        put(P + 0x14, 4, max(y, 0x100000))
    if rng.random() < 0.35:
        # onto a map block of a rarer collision type (slopes, water,
        # pits, spikes, ...), at a random offset
        mp = int.from_bytes(r[0xFA88:0xFA8C], "big") & 0xFFFF
        width = int.from_bytes(r[0xFA8E:0xFA90], "big")
        rows = int.from_bytes(r[0xFA8C:0xFA8E], "big")
        if width and rows and mp >= 0x2000:
            for _ in range(200):
                bx, by = rng.randrange(width), rng.randrange(1, rows)
                i = mp + by * width + bx
                if i >= N:
                    continue
                t = r[0x1400 + r[i]]
                if t not in (0, 1, 2, 8) or rng.random() < 0.02:
                    put(P + 0x10, 4, (bx * 16 + rng.randrange(-20, 36)) << 16 | rng.randrange(0x10000))
                    put(P + 0x14, 4, (by * 16 + rng.randrange(-8, 40)) << 16 | rng.randrange(0x10000))
                    break
    if rng.random() < 0.2:
        # onto a platform object (ObjectSlots with flags bit 5), with
        # random platform flags
        plats = [0xD000 + 0x40 * k for k in range(32) if r[0xD002 + 0x40 * k] & 0x20]
        if plats:
            a1 = rng.choice(plats)
            put(a1 + 0x0E, 1, rng.randrange(16))
            put(P + 0x10, 2, int.from_bytes(r[a1 + 0x10:a1 + 0x12], "big") + rng.randrange(-24, 24))
            put(P + 0x14, 2, int.from_bytes(r[a1 + 0x14:a1 + 0x16], "big") + rng.randrange(-40, 24))
    if rng.random() < 0.3:
        put(P + 0x31, 1, rng.choice([0, 0, 2, 4]))
    put(0xF308, 1, rng.randrange(256))
    put(0xF309, 1, rng.randrange(256))
    for addr, choices, prob in (
            (0xF406, range(16), 0.5), (0xF405, range(0x30), 0.3), (0xF410, range(256), 0.4),
            (0xF408, (0, 1, 2), 0.4), (0xF456, (0, 1), 0.2), (0xF458, (0, 1), 0.2),
            (0xF459, (0, 1), 0.2), (0xF446, range(4), 0.2), (0xF445, (0, 1), 0.1),
            (0xF444, (0, 1), 0.1), (0xF44E, (0, 1), 0.1), (0xF452, (0, 1, 2), 0.05),
            (0xF44B, (0, 1), 0.1), (0xF44C, (0, 1), 0.1), (0xF44D, range(6), 0.05),
            (0xF450, (0, 1), 0.1), (0xF45A, (0, 1), 0.05), (0x9864, (0, 1), 0.05),
            (0xF457, (0, 1), 0.1), (0xF312, (0, 1), 0.2), (0xF447, (0, 1), 0.05),
            (0xF448, range(3), 0.1), (0xF416, range(0x16), 0.2), (0xF420, (0, 1), 0.1),
            (0xF441, range(4), 0.1)):
        if rng.random() < prob:
            put(addr, 1, rng.choice(list(choices)))
    if rng.random() < 0.3:
        put(0xF320, 2, rng.randrange(6))
    if rng.random() < 0.2:
        put(0xF316, 2, rng.randrange(3))
    if rng.random() < 0.2:
        put(0xF314, 2, rng.randrange(3))
    if rng.random() < 0.2:
        put(0xF346, 2, rng.randrange(3))
    if rng.random() < 0.2:
        put(P + 0x22, 2, rng.choice([0, 1, 2, 0x1E, 0x1F, 0x41, 0x40]))
    if rng.random() < 0.1:
        put(P + 0x26, 1, rng.randrange(3))
    if r[0xF447] or rng.random() < 0.05:
        # a hang object must be a real slot
        put(0xF230, 4, 0xFFFF0000 | (0xD000 + 0x40 * rng.randrange(48)))
    if rng.random() < 0.1:
        put(0x9880, 2, rng.randrange(0x40))
    return r


FUZZERS = {"player": fuzz_player, "player_body": fuzz_player}


def delta(a, b):
    out = bytearray()
    n = 0
    for i in range(N):
        if a[i] != b[i]:
            out += struct.pack(">HB", i, b[i])
            n += 1
    return struct.pack(">I", n) + out


class CaseBuilder:
    """Fed the RAM after each frame (as reference_runs.record's ram_log);
    builds the cases as it goes."""

    def __init__(self, rr, entry, a0, ram0):
        self.rr, self.entry, self.a0 = rr, entry, a0
        self.prev_frame = ram0
        self.prev_input = None
        self.first = None
        self.cases = []
        self.f = 0

    def append(self, ram):
        self.f += 1
        before, self.prev_frame = self.prev_frame, ram
        if int.from_bytes(before[0xF300:0xF302], "big") != GAME_STATE_ROUND or \
                int.from_bytes(before[0xDC00:0xDC02], "big") == 0:
            return
        inp = bytearray(before)
        inp[0xF308:0xF30A] = ram[0xF308:0xF30A]
        self.add(bytes(inp))

    def add(self, inp, limit=1_000_000):
        """One case from an input RAM; False if the ROM routine faulted or
        did not return."""
        self.rr.ram_write(0xFF0000, inp)
        try:
            self.rr.call(self.entry, a={0: self.a0}, max_instructions=limit)
        except Exception:
            return False
        out = bytearray(self.rr.ram_read(0xFF0000, N))
        out[STACK_LO:STACK_HI] = inp[STACK_LO:STACK_HI]
        if self.first is None:
            self.first = self.prev_input = inp
        self.cases.append(struct.pack(">I", self.f) + delta(self.prev_input, inp) + delta(inp, out))
        self.prev_input = inp
        return True

    def data(self):
        head = b"COIC" + struct.pack(">IIII", 1, self.entry, self.a0, len(self.cases))
        return head + (self.first or bytes(N)) + b"".join(self.cases)


def table_targets(a, t):
    out = []
    for i in range(t.count):
        if i in t.skip:
            continue
        p = t.addr + i * t.stride
        b = a.rom[p:p + t.stride]
        if t.fmt == "word_abs":
            out.append(int.from_bytes(b, "big"))
        elif t.fmt == "word_rel_u":
            out.append(t.addr + int.from_bytes(b, "big"))
        elif t.fmt == "word_rel":
            out.append(t.addr + int.from_bytes(b, "big", signed=True))
        elif t.fmt == "long_abs":
            out.append(int.from_bytes(b, "big") & 0xFFFFFF)
        elif t.fmt in ("bra", "bra_s"):
            out.append(p)
        elif t.fmt == "byte_rel":
            out.append((t.base if t.base is not None else t.addr) + int.from_bytes(b, "big", signed=True))
    return out


def reachable(a, entry, stubs):
    """Instruction addresses statically reachable from entry: branches and
    calls followed, jump tables referenced by a reached instruction
    entered, stubbed routines not entered."""
    tables_by_ref = {}
    for t in a.tables.values():
        for src in set(a.data_refs.get(t.addr, ())) | ({t.referenced_from} - {None}) | set(t.sites):
            tables_by_ref.setdefault(src, []).append(t)
    seen, todo = set(), [entry]
    while todo:
        pc = todo.pop()
        while pc not in seen and pc not in stubs:
            ins = a.instructions.get(pc)
            if ins is None:
                break
            seen.add(pc)
            for t in tables_by_ref.get(pc, ()):
                todo.extend(table_targets(a, t))
            if ins.target is not None and ins.flow in ("jump", "cond", "call"):
                todo.append(ins.target)
            if ins.flow in ("jump", "return", "ijump", "halt"):
                break
            pc = ins.end
    return seen


def coverage(rom, entry, stubs, executed):
    import analyse
    a = analyse.Analyser(rom, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    static = reachable(a, entry, set(stubs) | {PLAY_SOUND})
    starts = sorted(addr for addr in a.symbols if addr in static)
    names = {addr: a.symbols[addr].name for addr in starts}
    import bisect
    by_label = {}
    for pc in sorted(static):
        i = bisect.bisect_right(starts, pc) - 1
        name = names[starts[i]] if i >= 0 else f"${pc:06X}"
        hit, total = by_label.get(name, (0, 0))
        by_label[name] = (hit + (pc in executed), total + 1)
    return {"entry": f"${entry:06X}", "stubs": [f"${s:06X}" for s in sorted(set(stubs) | {PLAY_SOUND})],
            "executed_list": [f"${pc:06X}" for pc in sorted(executed)],
            "instructions": len(static), "executed": len(static & executed),
            "by_label": {k: {"executed": h, "of": t} for k, (h, t) in sorted(by_label.items())},
            "never_executed": [f"${pc:06X}" for pc in sorted(static - executed)]}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--routine", default="player_body", choices=sorted(ROUTINES))
    ap.add_argument("names", nargs="*")
    ap.add_argument("--fuzz", type=int, default=0, help="make N fuzzed cases from the recorded ones")
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args(argv)
    import reference_runs
    import unicorn as uc
    from common.rom import load_rom
    from routine_runner import RoutineRunner
    rom = load_rom().data
    entry, a0, stubs = ROUTINES[args.routine]
    rr = RoutineRunner(rom)
    for a in (PLAY_SOUND, *stubs):
        rr.stub(a)
    executed = set()
    rr.mu.hook_add(uc.UC_HOOK_CODE, lambda mu, addr, size, _: executed.add(addr), begin=0, end=0x7FFFF)
    out = ROOT / "build" / "m7"
    out.mkdir(parents=True, exist_ok=True)
    covfile = out / f"{args.routine}.coverage.json"
    if args.fuzz:
        import random
        rng = random.Random(args.seed)
        pool = []
        for p in sorted(out.glob(f"*.{args.routine}.cases")):
            if not p.name.startswith("fuzz."):
                pool += load_inputs(p)[::7]
        if covfile.exists():
            executed |= {int(a[1:], 16) for a in json.loads(covfile.read_text()).get("executed_list", [])}
        b = CaseBuilder(rr, entry, a0, None)
        dropped = 0
        while len(b.cases) < args.fuzz:
            b.f += 1
            r = FUZZERS[args.routine](bytearray(rng.choice(pool)), rng)
            if not b.add(bytes(r), limit=200_000):
                dropped += 1
        p = out / f"fuzz.{args.routine}.cases"
        p.write_bytes(b.data())
        print(f"{p.relative_to(ROOT)}: {len(b.cases)} cases ({dropped} inputs dropped)")
        cov = coverage(rom, entry, stubs, executed)
        covfile.write_text(json.dumps(cov, indent=1) + "\n")
        print(f"{cov['executed']}/{cov['instructions']} reachable instructions executed (recorded + fuzzed)")
        return
    h = reference_runs.host()
    total = 0
    for sc in reference_runs.scenarios():
        if args.names and sc["name"] not in args.names:
            continue

        class Log:
            builder = None

            def append(self, ram):
                if self.builder is None:
                    self.builder = CaseBuilder(rr, entry, a0, reference_runs.record.ram0)
                self.builder.append(ram)

        log = Log()
        reference_runs.record(h, sc, log)
        b = log.builder
        p = out / f"{sc['name']}.{args.routine}.cases"
        p.write_bytes(b.data())
        total += len(b.cases)
        print(f"{p.relative_to(ROOT)}: {len(b.cases)} cases", flush=True)
    cov = coverage(rom, entry, stubs, executed)
    covfile.write_text(json.dumps(cov, indent=1) + "\n")
    print(f"{total} cases; {cov['executed']}/{cov['instructions']} reachable instructions executed")


if __name__ == "__main__":
    main()
