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


class RoutineRunner:
    def __init__(self, rom: bytes):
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

    def _on_io(self, mu, access, addr, size, value, _):
        pc = mu.reg_read(m.UC_M68K_REG_PC)
        kind = "w" if access == uc.UC_MEM_WRITE else "r"
        self.io.append(IoAccess(kind, addr, size, value, pc))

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
