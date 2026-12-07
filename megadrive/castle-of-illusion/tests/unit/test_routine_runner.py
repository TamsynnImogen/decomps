"""routine_runner's workaround for Unicorn's memory-form shift decoding
(see MEMORY_SHIFTS in tools/trace_analyser/routine_runner.py)."""

import re
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "trace_analyser"))


def _run_raw(code: bytes, a0: int, mem_at: int, value: int) -> int:
    uc = pytest.importorskip("unicorn")
    from unicorn import m68k_const as m
    mu = uc.Uc(uc.UC_ARCH_M68K, uc.UC_MODE_BIG_ENDIAN)
    mu.ctl_set_cpu_model(m.UC_CPU_M68K_M68000)
    mu.mem_map(0, 0x10000)
    mu.mem_write(0x1000, code + b"\x4e\x71")
    mu.mem_write(mem_at, value.to_bytes(2, "big"))
    mu.reg_write(m.UC_M68K_REG_A0, a0)
    mu.emu_start(0x1000, 0x1000 + len(code))
    return int.from_bytes(mu.mem_read(mem_at, 2), "big")


def test_unicorn_bug_still_present():
    """asr.w (d16,An) shifts logically and lsr.w (An) arithmetically in
    Unicorn; if this starts failing, the workaround may be unnecessary."""
    assert _run_raw(bytes.fromhex("E0E80018"), 0x2000, 0x2018, 0xFFFF) == 0x7FFF   # 68000: $FFFF
    assert _run_raw(bytes.fromhex("E2D0"), 0x2000, 0x2000, 0x8000) == 0xC000       # 68000: $4000


def test_memory_shift_list_is_complete():
    """MEMORY_SHIFTS holds every memory-form ASx/LSx in the disassembly."""
    from routine_runner import MEMORY_SHIFTS
    found = []
    for line in (ROOT / "disassembly/m68k/generated/coi.s").read_text().splitlines():
        m = re.match(r"\s+(as|ls)[lr]\.w\s+(\S+)\s+\| ([0-9A-F]{6})$", line)
        # register forms end in ",dN" or are a lone "dN"
        if m and not re.search(r"(^|,)d[0-7]$", m.group(2)):
            found.append(int(m.group(3), 16))
    assert tuple(found) == MEMORY_SHIFTS


def test_runner_executes_asr_correctly(rom):
    pytest.importorskip("unicorn")
    from routine_runner import RoutineRunner
    r = RoutineRunner(rom.data)
    # $00BD7A: asr.w (0x18,a0); roxr.w (0x1a,a0); then vy/4 etc. Run the
    # tail of PlayerMoveAndCollide from there (it returns with rts).
    for vx in (-0x5DC2, 0x3_4567, -1, 0x8000_0000 - 2**32):
        r.write_u32(0xFFDC18, vx & 0xFFFFFFFF)
        r.call(0x00BD7A, a={0: 0xFFFFDC00})
        assert r.read_u32(0xFFDC18) == (vx >> 1) & 0xFFFFFFFF, hex(vx)
