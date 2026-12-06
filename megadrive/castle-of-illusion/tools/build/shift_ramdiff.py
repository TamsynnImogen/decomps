#!/usr/bin/env python3
"""Find where a shifted build first behaves differently in RAM.

Runs the original ROM and a shifted build (from shift_test.py) through the
shift-test scenario and reports the first frame whose 68000 RAM differs
other than by moved pointers (a long that is exactly +pad, both ROM
addresses at or after the padding), ignoring the stack area. Prints the differing addresses and the
top of both stacks, which shows where execution parted.

    shift_ramdiff.py SHIFTED.bin --at 0x4FA [--pad 4] [--frames 12000]
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"), str(ROOT / "tools" / "build")]


def unswap(b):
    x = bytearray(b)
    x[0::2], x[1::2] = x[1::2], x[0::2]
    return bytes(x)


def real_diffs(x, y, at, pad):
    bad = []
    for i in range(len(x)):
        if x[i] == y[i]:
            continue
        for s in range(max(0, i - 3) & ~1, i + 1, 2):
            u = int.from_bytes(x[s:s + 4], "big")
            v = int.from_bytes(y[s:s + 4], "big")
            if v - u == pad and at <= u < 0x400000:
                break
            # word ROM addresses (zero-extended by the code)
            u2 = int.from_bytes(x[s:s + 2], "big")
            v2 = int.from_bytes(y[s:s + 2], "big")
            if s + 2 > i and v2 - u2 == pad and at <= u2:
                break
        else:
            bad.append(i)
    return bad


def dump(rom, frames, path):
    """Child process: write raw RAM of every frame to path."""
    import shift_test
    from libretro_host import LibretroHost
    h = LibretroHost(rom, workdir=str(ROOT / "build" / "emu"))
    with open(path, "wb") as f:
        for i in range(frames):
            h.run(1, shift_test.drive(h, i))
            h.ram_swapped = True
            f.write(h.ram())


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("shifted", nargs="?")
    ap.add_argument("--at", type=lambda v: int(v, 0), default=0x4FA)
    ap.add_argument("--pad", type=lambda v: int(v, 0), default=4)
    ap.add_argument("--frames", type=int, default=12000)
    ap.add_argument("--dump", nargs=2)
    ap.add_argument("--stage", type=int)
    args = ap.parse_args(argv)
    import shift_test
    shift_test.STAGE = args.stage
    if args.dump:
        dump(args.dump[0], args.frames, args.dump[1])
        return 0
    from common.rom import load_rom
    out = ROOT / "build" / "shift"
    procs = []
    for name, rom in (("ref", load_rom().path), ("shift", args.shifted)):
        procs.append(subprocess.Popen([sys.executable, __file__, "--frames", str(args.frames),
                                       "--dump", str(rom), str(out / f"ram_{name}.bin")]
                                      + ([] if args.stage is None else ["--stage", str(args.stage)]),
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
    for p in procs:
        p.wait()
    a = (out / "ram_ref.bin").read_bytes()
    b = (out / "ram_shift.bin").read_bytes()
    n = 0x10000
    for f in range(min(len(a), len(b)) // n):
        x, y = a[f * n:(f + 1) * n], b[f * n:(f + 1) * n]
        if x == y:
            continue
        # The stack ($FFFD00-$FFFEFF) holds interrupted registers: the
        # checksum loop over 4 more bytes moves interrupts by a few cycles.
        d = [i for i in real_diffs(x, y, args.at, args.pad) if not 0xFD00 <= i < 0xFF00]
        if d:
            print(f"first real RAM difference at frame {f}: {len(d)} bytes")
            for i in d[:24]:
                s = i & ~1
                print(f"  ${0xFF0000 + i:06X}  ref {x[s:s + 4].hex()}  shift {y[s:s + 4].hex()}"
                      f"  (previous frame {a[(f - 1) * n:f * n][s:s + 4].hex()})")
            sp = 0xFE00
            print("  stack ref  ", x[sp:0xFF00].hex())
            print("  stack shift", y[sp:0xFF00].hex())
            return 1
    print("no real RAM difference")
    return 0


if __name__ == "__main__":
    sys.exit(main())
