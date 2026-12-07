"""Run individual ROM routines on an emulated MC68000 (Unicorn) in isolation.

This is not a Mega Drive emulator: there is no VDP, Z80, YM2612 or timing.
It executes the CPU instructions of one routine against ROM + work RAM so
that pure computations (RNG, maths, decompression, table walks, physics
steps) can be checked against reimplementations. Hardware accesses are
recorded so a test can assert that a routine touched (or did not touch)
devices.

Memory model:
  * ROM ($000000-$07FFFF) read-only image of the user's ROM.
  * Work RAM: 64 KiB aliased at $00FF0000 and $FFFF0000, because the
    68000 has a 24-bit bus but Unicorn decodes all 32 bits, and the game
    uses both the (xxxx).w (sign-extended) and (xxxxxx).l forms.
  * $A00000-$A1FFFF (Z80/IO) and $C00000-$C0001F (VDP) mapped as plain
    memory with write/read logging.
"""

from __future__ import annotations

import ctypes
from dataclasses import dataclass, field

import unicorn as uc
from unicorn import m68k_const as m

RAM_SIZE = 0x10000
# Unicorn (QEMU) decodes memory-form ASL/ASR/LSL/LSR wrongly: it takes the
# arithmetic/logical choice from opcode bit 3 (part of the addressing
# mode) instead of bits 9-10, so e.g. asr.w (d16,An) shifts logically and
# lsr.w (An) arithmetically (shown by tests/unit/test_routine_runner.py).
# These are all such instructions in the ROM (test_memory_shift_list
# checks the list against the disassembly); the runner executes them
# itself.
MEMORY_SHIFTS = (0x00BD7A,)   # asr.w (0x18,a0) in PlayerMoveAndCollide
BOOT_VDP_REGS = 0x00ACC6
RETURN_SENTINEL = 0x000100   # inside the ROM header: never executed
STACK_TOP = 0xFFFFFE00

_DREGS = [m.UC_M68K_REG_D0 + i for i in range(8)]
_AREGS = [m.UC_M68K_REG_A0 + i for i in range(8)]


@dataclass
class IoAccess:
    kind: str     # "r" or "w"
    addr: int
    size: int
    value: int
    pc: int


@dataclass
class RunResult:
    d: list
    a: list
    sr: int
    instructions: int
    io: list = field(default_factory=list)


class MiniVdp:
    """Just enough of the VDP to capture what a routine writes to VRAM,
    CRAM and VSRAM through the ports: register writes, address commands,
    auto-increment, 68k->VDP DMA, VRAM fill and VRAM copy. No timing, no
    display, no interrupts; the status register reads $3600 (FIFO
    empty, no DMA busy, not in VBlank). Writes outside these cases are counted in `unhandled`."""

    def __init__(self, runner):
        self.r = runner
        # registers as LoadVDPRegisterTable leaves them at boot ($00ACC6,
        # 19 bytes): auto-increment 2, DMA enabled. Routines rely on them.
        self.reg = list(runner.rom[BOOT_VDP_REGS:BOOT_VDP_REGS + 19]) + [0] * 5
        self.vram = bytearray(0x10000)
        self.cram = [0] * 64
        self.vsram = [0] * 40
        self.code = 0
        self.addr = 0
        self.pending = None
        self.fill_pending = False
        self.unhandled = 0

    def _read_src(self, a):
        a &= 0xFFFFFF
        if a >= 0xE00000:
            return self.r.read_u16(0xFF0000 | a & 0xFFFF)
        return int.from_bytes(self.r.rom[a:a + 2], "big") if a + 2 <= len(self.r.rom) else 0

    def _store(self, value):
        t = self.code & 0xF
        if t == 1:
            a = self.addr & 0xFFFE
            hi, lo = value >> 8 & 0xFF, value & 0xFF
            if self.addr & 1:          # odd address: bytes swapped
                hi, lo = lo, hi
            self.vram[a], self.vram[a + 1] = hi, lo
        elif t == 3:
            self.cram[(self.addr >> 1) & 63] = value & 0xEEE
        elif t == 5:
            if (self.addr >> 1) < 40:
                self.vsram[self.addr >> 1] = value & 0x7FF
        else:
            self.unhandled += 1
        self.addr = (self.addr + self.reg[15]) & 0xFFFF

    def ctrl(self, value):
        if self.pending is None and value & 0xE000 == 0x8000:
            self.reg[value >> 8 & 0x1F] = value & 0xFF
            return
        if self.pending is None:
            self.pending = value
            return
        hi, self.pending = self.pending, None
        self.code = (hi >> 14 & 3) | (value >> 2 & 0x3C)
        self.addr = (hi & 0x3FFF) | (value & 3) << 14
        if self.code & 0x20 and self.reg[1] & 0x10:
            mode = self.reg[23] >> 6
            length = (self.reg[19] | self.reg[20] << 8) or 0x10000
            if mode < 2:
                src = (self.reg[21] | self.reg[22] << 8 | (self.reg[23] & 0x7F) << 16) << 1
                for i in range(length):
                    self._store(self._read_src(src + 2 * i))
            elif mode == 2:
                self.fill_pending = length
            else:
                src = self.reg[21] | self.reg[22] << 8
                for i in range(length):
                    self.vram[self.addr] = self.vram[(src + i) & 0xFFFF]
                    self.addr = (self.addr + self.reg[15]) & 0xFFFF

    def data(self, value):
        self.pending = None
        if self.fill_pending:
            n, self.fill_pending = self.fill_pending, False
            self._store(value)
            for _ in range(n - 1):        # approximate: fill byte = high byte
                self.vram[self.addr] = value >> 8 & 0xFF
                self.addr = (self.addr + self.reg[15]) & 0xFFFF
            return
        self._store(value)


class RoutineRunner:
    def __init__(self, rom: bytes, vdp: bool = False):
        self.rom = rom
        self.mu = uc.Uc(uc.UC_ARCH_M68K, uc.UC_MODE_BIG_ENDIAN)
        self.mu.ctl_set_cpu_model(m.UC_CPU_M68K_M68000)
        self.mu.mem_map(0, 0x80000, uc.UC_PROT_READ | uc.UC_PROT_EXEC)
        self.mu.mem_write(0, rom)
        self._ram = ctypes.create_string_buffer(RAM_SIZE)
        ptr = ctypes.addressof(self._ram)
        self.mu.mem_map_ptr(0x00FF0000, RAM_SIZE, uc.UC_PROT_ALL, ptr)
        self.mu.mem_map_ptr(0xFFFF0000, RAM_SIZE, uc.UC_PROT_ALL, ptr)
        self.mu.mem_map(0xA00000, 0x20000, uc.UC_PROT_ALL)
        self.mu.mem_map(0xC00000, 0x1000, uc.UC_PROT_ALL)
        self.io: list[IoAccess] = []
        self.count = 0
        for start, end in ((0xA00000, 0xA1FFFF), (0xC00000, 0xC00FFF)):
            self.mu.hook_add(uc.UC_HOOK_MEM_WRITE | uc.UC_HOOK_MEM_READ,
                             self._on_io, begin=start, end=end)
        self.mu.hook_add(uc.UC_HOOK_CODE, self._on_code)
        self.vdp = MiniVdp(self) if vdp else None
        for a in MEMORY_SHIFTS:
            self.mu.hook_add(uc.UC_HOOK_CODE, self._memory_shift, begin=a, end=a)

    def _memory_shift(self, mu, addr, size, _):
        """ASx/LSx.w by one on (d16,An), as a 68000 does it."""
        op = int.from_bytes(mu.mem_read(addr, 2), "big")
        kind, left, mode, reg = op >> 9 & 3, op >> 8 & 1, op >> 3 & 7, op & 7
        if op & 0xF0C0 != 0xE0C0 or kind > 1 or mode != 5:
            raise RuntimeError(f"${addr:06X}: memory shift form ${op:04X} not handled")
        disp = int.from_bytes(mu.mem_read(addr + 2, 2), "big", signed=True)
        ea = (mu.reg_read(_AREGS[reg]) + disp) & 0xFFFFFFFF
        v = int.from_bytes(mu.mem_read(ea, 2), "big")
        if left:
            out, carry = v << 1 & 0xFFFF, v >> 15
            overflow = kind == 0 and (v ^ out) & 0x8000 != 0
        else:
            out = (v >> 1) | (v & 0x8000 if kind == 0 else 0)
            carry, overflow = v & 1, False
        mu.mem_write(ea, out.to_bytes(2, "big"))
        sr = mu.reg_read(m.UC_M68K_REG_SR) & ~0x1F
        sr |= (0x11 if carry else 0) | (8 if out & 0x8000 else 0) | (4 if out == 0 else 0) | (2 if overflow else 0)
        mu.reg_write(m.UC_M68K_REG_SR, sr)
        mu.reg_write(m.UC_M68K_REG_PC, addr + 4)

    def _on_io(self, mu, access, addr, size, value, _):
        pc = mu.reg_read(m.UC_M68K_REG_PC)
        kind = "w" if access == uc.UC_MEM_WRITE else "r"
        self.io.append(IoAccess(kind, addr, size, value, pc))
        if self.vdp is not None and 0xC00000 <= addr < 0xC00008:
            if kind == "w":
                words = [value & 0xFFFF] if size == 2 else [value >> 16 & 0xFFFF, value & 0xFFFF]
                for w in words:
                    (self.vdp.ctrl if addr & 4 else self.vdp.data)(w)
            else:
                # status register (both port addresses mirror it here)
                mu.mem_write(0xC00004, b"\x36\x00")

    def _on_code(self, mu, addr, size, _):
        self.count += 1

    # ---------------------------------------------------------- RAM helpers
    @staticmethod
    def _ram_off(addr: int) -> int:
        return addr & 0xFFFF

    def ram_write(self, addr: int, data: bytes):
        off = self._ram_off(addr)
        ctypes.memmove(ctypes.addressof(self._ram) + off, data, len(data))

    def ram_read(self, addr: int, n: int) -> bytes:
        off = self._ram_off(addr)
        return self._ram.raw[off:off + n]

    def write_u32(self, addr, v):
        self.ram_write(addr, (v & 0xFFFFFFFF).to_bytes(4, "big"))

    def read_u32(self, addr):
        return int.from_bytes(self.ram_read(addr, 4), "big")

    def write_u16(self, addr, v):
        self.ram_write(addr, (v & 0xFFFF).to_bytes(2, "big"))

    def read_u16(self, addr):
        return int.from_bytes(self.ram_read(addr, 2), "big")

    def stub(self, addr: int):
        """Make the routine at `addr` return at once (rts), e.g. PlaySound,
        which waits on the Z80 this runner does not emulate."""
        def hook(mu, a, size, _):
            sp = mu.reg_read(m.UC_M68K_REG_A7)
            ret = int.from_bytes(mu.mem_read(sp, 4), "big")
            mu.reg_write(m.UC_M68K_REG_A7, sp + 4)
            mu.reg_write(m.UC_M68K_REG_PC, ret)
        self.mu.hook_add(uc.UC_HOOK_CODE, hook, begin=addr, end=addr)

    # ---------------------------------------------------------- execution
    def call(self, addr: int, d=None, a=None, max_instructions=1_000_000,
             sr=0x2700) -> RunResult:
        """jsr to `addr` with the given registers; run until it returns."""
        mu = self.mu
        self.io = []
        self.count = 0
        for i, r in enumerate(_DREGS):
            mu.reg_write(r, (d or {}).get(i, 0) & 0xFFFFFFFF)
        for i, r in enumerate(_AREGS[:7]):
            mu.reg_write(r, (a or {}).get(i, 0) & 0xFFFFFFFF)
        # SR first: changing the S bit swaps the active stack pointer, so
        # writing A7 before SR would set the wrong one.
        mu.reg_write(m.UC_M68K_REG_SR, sr)
        sp = STACK_TOP - 4
        self.write_u32(sp, RETURN_SENTINEL)
        mu.reg_write(m.UC_M68K_REG_A7, sp)
        mu.emu_start(addr, RETURN_SENTINEL, count=max_instructions)
        pc = mu.reg_read(m.UC_M68K_REG_PC)
        if pc != RETURN_SENTINEL:
            raise RuntimeError(f"routine ${addr:06X} did not return "
                               f"(stopped at ${pc:06X} after {self.count})")
        return RunResult(
            d=[mu.reg_read(r) for r in _DREGS],
            a=[mu.reg_read(r) for r in _AREGS],
            sr=mu.reg_read(m.UC_M68K_REG_SR),
            instructions=self.count,
            io=list(self.io))
