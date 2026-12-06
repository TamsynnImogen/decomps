"""Z80 decoder: every opcode (all prefixes) decoded, assembled with GNU
z80asm and compared byte for byte. Undocumented and alias forms must be
flagged, since the emitter writes them as bytes."""

import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "disassembler"))

from z80 import decode  # noqa: E402


@pytest.fixture(scope="module")
def z80asm():
    local = ROOT / "build/toolchain/usr/bin/z80asm"
    t = str(local) if local.exists() else shutil.which("z80asm")
    if not t:
        pytest.skip("z80asm not installed (tools/build/setup_toolchain.sh)")
    return t


def all_encodings():
    ops = []
    tail = bytes([0x12, 0x34, 0x56])
    for a in range(256):
        if a in (0xCB, 0xED, 0xDD, 0xFD):
            continue
        ops.append(bytes([a]) + tail)
    for b in range(256):
        ops.append(bytes([0xCB, b]) + tail)
        ops.append(bytes([0xED, b]) + tail)
    for pre in (0xDD, 0xFD):
        for b in range(256):
            if b == 0xCB:
                continue
            ops.append(bytes([pre, b]) + tail)
        for b in range(256):
            ops.append(bytes([pre, 0xCB, 0x05, b]) + tail)
            ops.append(bytes([pre, 0xCB, 0xFB, b]) + tail)
    return ops


def test_round_trip_every_opcode(z80asm, tmp_path):
    pc = 0x0200
    lines, want, insns = [f"org {pc:#x}"], bytearray(), []
    for enc in all_encodings():
        ins = decode(enc, pc, base=pc)
        insns.append((enc, ins))
        raw = enc[:ins.length]
        if ins.undocumented:
            lines.append("db " + ",".join(f"0x{b:02x}" for b in raw))
        else:
            lines.append(ins.text)
        want += raw
        pc += ins.length
    src = tmp_path / "all.asm"
    src.write_text("\n".join(lines) + "\n")
    out = tmp_path / "all.bin"
    r = subprocess.run([z80asm, "-o", str(out), str(src)], capture_output=True, text=True)
    assert r.returncode == 0, r.stderr[-2000:]
    got = out.read_bytes()
    if got != bytes(want):
        # locate the first differing instruction for a useful message
        off = next(i for i in range(min(len(got), len(want))) if got[i] != want[i])
        p = 0
        for enc, ins in insns:
            if p + ins.length > off:
                pytest.fail(f"{enc[:ins.length].hex()} -> {ins.text!r}: assembler gives "
                            f"{got[p:p + ins.length].hex()}")
            p += ins.length
    documented = sum(1 for _, i in insns if not i.undocumented)
    assert documented >= 762          # 252 + CB 248 + ED 58 + DD/FD 76 + DDCB/FDCB 128


def test_flow_and_targets():
    i = decode(bytes([0x18, 0xFE]), 0x100, base=0x100)
    assert (i.text, i.flow, i.target) == ("jr 0x0100", "jump", 0x100)
    i = decode(bytes([0xCD, 0x34, 0x12]), 0, base=0)
    assert (i.flow, i.target) == ("call", 0x1234)
    i = decode(bytes([0xC9]), 0, base=0)
    assert i.flow == "return"
    i = decode(bytes([0xDD, 0xE9]), 0, base=0)
    assert (i.text, i.flow) == ("jp (ix)", "ijump")
    i = decode(bytes([0xDD, 0x36, 0xFD, 0x12]), 0, base=0)
    assert i.text == "ld (ix-3),0x12" and i.length == 4
