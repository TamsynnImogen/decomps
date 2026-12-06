"""Recursive-traversal code discovery for the 68000 program.

Starting points:
  * the reset and interrupt vectors in the ROM header,
  * every symbol of kind "code" in analysis/symbols.toml,
  * every jump table declared in analysis/symbols.toml,
  * jump tables recognised automatically from common dispatch idioms.

Only bytes reached this way are classified as code. Everything else stays
data/unknown. Automatically recognised tables are tagged so that they are
reported separately from hand-verified ones.
"""

from __future__ import annotations

import tomllib
from collections import deque
from dataclasses import dataclass, field
from pathlib import Path

import m68k

ROM_LIMIT = 0x80000


@dataclass
class Symbol:
    addr: int
    name: str
    kind: str                       # code, data, ram, hw, const
    confidence: str = "tentative"   # confirmed, strong, tentative, unknown
    note: str = ""
    size: int = 0


@dataclass
class JumpTable:
    addr: int
    fmt: str               # word_abs, word_rel, long_abs, bra
    count: int
    source: str            # "manual" or "auto:<pattern>"
    referenced_from: int | None = None
    confidence: str = "tentative"
    note: str = ""
    skip: tuple = ()       # entry indices that are not valid code targets
    base: int | None = None  # byte_rel: address the byte offsets are added to
    sites: tuple = ()        # manual tables: the indirect jump(s) that use it

    @property
    def stride(self):
        return {"word_abs": 2, "word_rel": 2, "word_rel_u": 2,
                "long_abs": 4, "bra": 4, "bra_s": 2, "byte_rel": 1}[self.fmt]

    @property
    def end(self):
        return self.addr + self.count * self.stride


@dataclass
class Analysis:
    rom: bytes
    instructions: dict = field(default_factory=dict)   # addr -> Instruction
    owner: dict = field(default_factory=dict)          # byte addr -> insn addr
    tables: dict = field(default_factory=dict)         # addr -> JumpTable
    symbols: dict = field(default_factory=dict)        # addr -> Symbol (ROM)
    ext_symbols: dict = field(default_factory=dict)    # addr -> Symbol (RAM/hw)
    calls: dict = field(default_factory=dict)          # target -> set(callers)
    branch_refs: dict = field(default_factory=dict)    # target -> set(srcs)
    data_refs: dict = field(default_factory=dict)      # target -> set(srcs)
    entry_points: set = field(default_factory=set)     # subroutine starts
    problems: list = field(default_factory=list)       # (addr, message)
    indirect: list = field(default_factory=list)       # unresolved ijump/icall


def load_symbols(path: Path):
    with open(path, "rb") as f:
        doc = tomllib.load(f)
    syms = []
    for s in doc.get("symbol", []):
        syms.append(Symbol(addr=s["addr"], name=s["name"], kind=s["kind"],
                           confidence=s.get("confidence", "tentative"),
                           note=s.get("note", ""), size=s.get("size", 0)))
    helpers = {}
    for h in doc.get("dispatch_helper", []):
        helpers[h["addr"]] = (h["table_reg"], h["format"])
    mirrors = []
    for m in doc.get("ram_mirror", []):
        mirrors.append((m["ram"] & 0xFFFFFF, m["rom"], m["size"]))
    tables = []
    for t in doc.get("jump_table", []):
        tables.append(JumpTable(addr=t["addr"], fmt=t["format"],
                                count=t["count"], source="manual",
                                confidence=t.get("confidence", "tentative"),
                                note=t.get("note", ""),
                                skip=tuple(t.get("skip", ())),
                                base=t.get("base"),
                                sites=tuple(t.get("site", ()))))
    return syms, tables, mirrors, helpers


def in_rom(a):
    return 0 <= a < ROM_LIMIT


class Analyser:
    def __init__(self, rom: bytes, symbols, tables, mirrors=(), helpers=None):
        self.a = Analysis(rom=rom)
        # helper addr -> (table register, table format): routines that take
        # a jump table in a register and dispatch on object state.
        self.helpers = dict(helpers or {})
        # (ram_start, rom_start, size): code copied from ROM into RAM at boot.
        self.mirrors = list(mirrors)
        self.queue = deque()
        for s in symbols:
            if in_rom(s.addr) and s.kind in ("code", "data", "table"):
                self.a.symbols[s.addr] = s
            else:
                self.a.ext_symbols[s.addr] = s
        self.manual_tables = tables

    # -------------------------------------------------------------- helpers
    def rom_alias(self, addr):
        """Map a RAM address inside a ROM->RAM mirror to its ROM source."""
        a24 = addr & 0xFFFFFF
        for ram, rom_start, size in self.mirrors:
            if ram <= a24 < ram + size:
                return rom_start + (a24 - ram)
        return None

    def push(self, addr, why):
        alias = self.rom_alias(addr)
        if alias is not None:
            addr = alias
        if in_rom(addr) and not addr & 1:
            self.queue.append((addr, why))
        else:
            self.a.problems.append((addr, f"bad code target from {why}"))

    def _ref(self, d, target, src):
        d.setdefault(target, set()).add(src)

    # -------------------------------------------------------------- main
    def run(self):
        rom = self.a.rom
        # Vectors 1..63: only queue distinct destinations.
        for i in range(1, 64):
            v = int.from_bytes(rom[i * 4:i * 4 + 4], "big")
            self.a.entry_points.add(v)
            self.push(v, f"vector {i}")
        for s in self.a.symbols.values():
            if s.kind == "code":
                self.a.entry_points.add(s.addr)
                self.push(s.addr, f"symbol {s.name}")
        for t in self.manual_tables:
            self.add_table(t)
        self.drain()
        return self.a

    def drain(self):
        while self.queue:
            addr, why = self.queue.popleft()
            self.trace(addr, why)

    def trace(self, addr, why):
        a = self.a
        prev = None
        history = []      # straight-line instructions in this block
        while True:
            if addr in a.instructions:
                return
            if addr in a.owner:
                a.problems.append(
                    (addr, f"overlaps instruction at ${a.owner[addr]:06X} "
                           f"(reached via {why})"))
                return
            if any(t.fmt not in ("bra", "bra_s") and t.addr <= addr < t.end
                   for t in a.tables.values()):
                a.problems.append((addr, f"flows into jump table ({why})"))
                return
            if not in_rom(addr):
                a.problems.append((addr, f"flow leaves ROM ({why})"))
                return
            try:
                ins = m68k.decode(a.rom, addr)
            except m68k.DecodeError as e:
                a.problems.append((addr, f"decode failed: {e} ({why})"))
                return
            # Refuse to overlap existing instructions with the new one.
            for b in range(addr, ins.end):
                if b in a.owner:
                    a.problems.append(
                        (addr, f"would overlap ${a.owner[b]:06X} ({why})"))
                    return
            a.instructions[addr] = ins
            for b in range(addr, ins.end):
                a.owner[b] = addr

            self.note_operand_refs(ins)
            self.detect_tables(ins, prev)
            self.detect_helper_call(ins, history)
            history.append(ins)

            f = ins.flow
            if f in ("jump", "cond", "call") and ins.target is not None:
                if f == "call":
                    self._ref(a.calls, ins.target, addr)
                    a.entry_points.add(ins.target)
                else:
                    self._ref(a.branch_refs, ins.target, addr)
                self.push(ins.target, f"${addr:06X}")
            if f in ("ijump", "icall"):
                a.indirect.append(addr)
            if f in ("jump", "ijump", "return", "halt"):
                return
            prev = ins
            addr = ins.end
            why = f"fallthrough ${prev.addr:06X}"

    def note_operand_refs(self, ins):
        for o in ins.operands:
            if o.kind in ("pcd", "pcidx"):
                self._ref(self.a.data_refs, o.value, ins.addr)
            elif o.kind in ("absw", "absl"):
                v = o.value & 0xFFFFFF
                if in_rom(v) and ins.mnemonic not in ("jsr", "jmp"):
                    self._ref(self.a.data_refs, v, ins.addr)

    # -------------------------------------------------------------- tables
    def add_table(self, t: JumpTable):
        a = self.a
        if t.addr in a.tables:
            return
        a.tables[t.addr] = t
        rom = a.rom
        for i in range(t.count):
            if i in t.skip:
                continue
            p = t.addr + i * t.stride
            if t.fmt in ("bra", "bra_s"):
                self.push(p, f"table ${t.addr:06X}[{i}]")
                continue
            if t.fmt == "word_abs":
                tgt = int.from_bytes(rom[p:p + 2], "big")
            elif t.fmt == "long_abs":
                tgt = int.from_bytes(rom[p:p + 4], "big") & 0xFFFFFF
            elif t.fmt == "word_rel_u":
                tgt = t.addr + int.from_bytes(rom[p:p + 2], "big")
            elif t.fmt == "byte_rel":
                tgt = t.base + rom[p]
            else:   # word_rel
                off = int.from_bytes(rom[p:p + 2], "big", signed=True)
                tgt = t.addr + off
            self._ref(a.calls, tgt, p)
            a.entry_points.add(tgt)
            self.push(tgt, f"table ${t.addr:06X}[{i}]")

    def detect_tables(self, ins, prev):
        """Recognise dispatch idioms whose table follows predictable rules."""
        if ins.mnemonic not in ("jmp", "jsr") or not ins.operands:
            return
        op = ins.operands[0]
        rom = self.a.rom
        # Pattern A: jmp (tbl,pc,Dn) into a list of bra.w instructions.
        if op.kind == "pcidx":
            base = op.value
            # Pattern B: move.w (tbl,pc,Dn),Dm ; jmp (tbl,pc,Dm) -> word_rel
            if (prev is not None and prev.mnemonic == "move.w"
                    and prev.operands[0].kind == "pcidx"
                    and prev.operands[0].value == base):
                n = self.count_word_rel(base)
                if n:
                    self.add_table(JumpTable(base, "word_rel", n,
                                             "auto:move.w+jmp pc-indexed",
                                             ins.addr))
                return
            n = 0
            while (base + n * 4 < ROM_LIMIT
                   and int.from_bytes(rom[base + n * 4:base + n * 4 + 2],
                                      "big") == 0x6000):
                n += 1
            if n:
                self.add_table(JumpTable(base, "bra", n,
                                         "auto:pc-indexed bra.w list",
                                         ins.addr))

    def detect_helper_call(self, ins, history):
        """lea (tbl),aN ... bra/bsr/jsr/jmp Helper  -> table at tbl."""
        if ins.target not in self.helpers or ins.flow not in ("jump", "call"):
            return
        reg, fmt = self.helpers[ins.target]
        regno = int(reg[1])
        for prev in reversed(history[-6:]):
            ops = prev.operands
            if (prev.mnemonic == "lea" and ops[1].reg == regno
                    and ops[0].kind in ("pcd", "absw", "absl")):
                base = ops[0].value & 0xFFFFFF
                n = self.count_table(base, fmt)
                if n:
                    self.add_table(JumpTable(
                        base, fmt, n, f"auto:lea+helper ${ins.target:06X}",
                        ins.addr))
                else:
                    self.a.problems.append(
                        (base, f"helper table at ${base:06X} has no "
                               f"plausible entries (${ins.addr:06X})"))
                return
            # Any other write to the register ends the search.
            if ops and ops[-1].kind == "an" and ops[-1].reg == regno:
                break
        self.a.problems.append(
            (ins.addr, "helper call without a recognisable table load"))

    def count_table(self, base, fmt):
        """Count entries of an auto-detected table. A table normally sits
        directly before its handlers, so it ends at the lowest target that
        lies above it; also stop at implausible or already-known bytes."""
        rom = self.a.rom
        a = self.a
        limit = ROM_LIMIT
        n = 0
        while True:
            p = base + n * 2
            if p >= limit or p + 2 > len(rom):
                break
            if n and (p in a.owner or p in a.tables):
                break
            v = int.from_bytes(rom[p:p + 2], "big")
            tgt = v if fmt == "word_abs" else base + v
            if (v == 0 or tgt & 1 or not in_rom(tgt)
                    or base <= tgt < p + 2):
                break
            if tgt > base:
                limit = min(limit, tgt)
            n += 1
        return n

    def count_word_rel(self, base):
        """Entries until the first entry's target (tables usually precede
        their handlers), stopping at implausible values."""
        rom = self.a.rom
        limit = ROM_LIMIT
        n = 0
        while base + n * 2 < limit:
            off = int.from_bytes(rom[base + n * 2:base + n * 2 + 2], "big",
                                 signed=True)
            tgt = base + off
            if off == 0 or tgt & 1 or not in_rom(tgt):
                break
            if tgt > base:
                limit = min(limit, tgt)
            n += 1
        return n
