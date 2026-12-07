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


FIELD_SIZE = {"u8": 1, "u16": 2, "u32": 4, "ptr32": 4, "ptr32_flag": 4, "addr32": 4, "off16": 2, "ptr16": 2, "lo16": 2}


@dataclass
class DataTable:
    """Declared data structure: `count` records of typed fields. ptr32 =
    long ROM pointer (0 allowed); ptr32_flag = ROM pointer whose bit 0 is a
    flag."""
    addr: int
    count: int
    fields: tuple
    confidence: str = "tentative"
    note: str = ""
    hi: int = 0                 # lo16 fields: high word of the target address
    base: int | None = None     # off16 base (default: the table's start)

    @property
    def stride(self):
        return sum(FIELD_SIZE[f] for f in self.fields)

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
    pointer_imms: dict = field(default_factory=dict)   # insn addr -> ROM target
    data_tables: dict = field(default_factory=dict)    # addr -> DataTable
    imm_diffs: dict = field(default_factory=dict)      # insn addr -> (to, from)
    fill_aligns: dict = field(default_factory=dict)    # addr -> (end, align, fill)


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
    # Instruction patterns whose long immediate is a ROM pointer (declared
    # with evidence): mnemonic + destination operand kind and displacement.
    pointer_rules = []
    for p in doc.get("pointer_operand", []):
        pointer_rules.append((p["mnemonic"], p["dest_kind"], p.get("dest_disp")))
    # Filler before a block that must stay aligned (emitted as .balign).
    for p in doc.get("fill_align", []):
        pointer_rules.append(("fill", p["addr"], p["end"], p["align"], p["fill"]))
    # Single instructions whose long immediate is a ROM pointer.
    for p in doc.get("pointer_imm", []):
        pointer_rules.append(("insn", p["insn"]))
    # Immediates that are the distance between two ROM labels.
    for p in doc.get("imm_difference", []):
        pointer_rules.append(("diff", p["insn"], p["to"], p["from"]))
        if "same_as" in p:
            pointer_rules.append(("same", p["to"], p["from"], *p["same_as"]))
    data_tables = []
    for t in doc.get("data_table", []):
        data_tables.append(DataTable(addr=t["addr"], count=t["count"],
                                     fields=tuple(t["fields"]),
                                     confidence=t.get("confidence", "tentative"),
                                     note=t.get("note", ""), hi=t.get("hi", 0),
                                     base=t.get("base")))
    return syms, tables, mirrors, helpers, pointer_rules, data_tables


def in_rom(a):
    return 0 <= a < ROM_LIMIT


class Analyser:
    def __init__(self, rom: bytes, symbols, tables, mirrors=(), helpers=None,
                 pointer_rules=(), data_tables=()):
        self.a = Analysis(rom=rom)
        self.declared_data = list(data_tables)
        self.pointer_rules = list(pointer_rules)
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
                # a structure and its first field may share an address
                key = s.addr if s.addr not in self.a.ext_symbols else (s.addr, s.name)
                self.a.ext_symbols[key] = s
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
        self.add_data_tables()
        for r in self.pointer_rules:
            if r[0] == "fill":
                _, addr, end, align, fill = r
                if end % align or any(b != fill for b in self.a.rom[addr:end]) or \
                        any(addr <= x < end for x in self.a.owner):
                    self.a.problems.append((addr, "fill_align: not all fill, or end not aligned"))
                else:
                    self.a.fill_aligns[addr] = (end, align, fill)
                    self._ref(self.a.data_refs, end, addr)
        # Distance assertions: (to, from) must equal (to2, from2).
        self.a.same_distance = [r[1:] for r in self.pointer_rules if r[0] == "same"]
        for to, frm, to2, frm2 in self.a.same_distance:
            for t in (to, frm, to2, frm2):
                self._ref(self.a.data_refs, t, 0)
            if to - frm != to2 - frm2:
                self.a.problems.append((to, "same_as distance differs"))
        return self.a

    def add_data_tables(self):
        a, rom = self.a, self.a.rom
        for t in self.declared_data:
            clash = next((b for b in range(t.addr, t.end) if b in a.owner), None)
            if clash is not None or any(j.addr < t.end and t.addr < j.end
                                        for j in a.tables.values()):
                a.problems.append((t.addr, "data_table overlaps code or a jump table"))
                continue
            a.data_tables[t.addr] = t
            p = t.addr
            for _ in range(t.count):
                for f in t.fields:
                    n = FIELD_SIZE[f]
                    v = int.from_bytes(rom[p:p + n], "big")
                    if f == "lo16":
                        # Low word of an address whose high word the code
                        # supplies (declared as `hi`).
                        self._ref(a.data_refs, (t.hi << 16) | v, p)
                    elif f == "ptr16" and v:
                        # Zero-extended word address of ROM below $10000.
                        self._ref(a.data_refs, v, p)
                    elif f == "off16":
                        # Word offset from the table's first byte (or `base`).
                        b = t.addr if t.base is None else t.base
                        self._ref(a.data_refs, b + v, p)
                        self._ref(a.data_refs, b, p)
                    elif f == "addr32" and v and in_rom(v) and v < len(rom):
                        # ROM or RAM address: only ROM targets are pointers.
                        self._ref(a.data_refs, v, p)
                    elif f in ("ptr32", "ptr32_flag") and v:
                        tgt = v & ~1 if f == "ptr32_flag" else v
                        if in_rom(tgt):
                            self._ref(a.data_refs, tgt, p)
                        else:
                            a.problems.append((p, f"data_table pointer ${v:X} outside ROM"))
                    p += n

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
        ops = ins.operands
        for rule in self.pointer_rules:
            if rule[0] == "insn" and rule[1] == ins.addr:
                imm = [o for o in ops if o.kind == "imm" and o.size == "l"]
                if imm and in_rom(imm[0].value) and imm[0].value < len(self.a.rom):
                    self.a.pointer_imms[ins.addr] = imm[0].value
                    self._ref(self.a.data_refs, imm[0].value, ins.addr)
                else:
                    self.a.problems.append((ins.addr, "pointer_imm: no ROM long immediate"))
            if rule[0] == "diff" and rule[1] == ins.addr:
                _, _, to, frm = rule
                imm = [o for o in ops if o.kind == "imm"]
                if not imm or (imm[0].value - (to - frm)) & 0xFFFF:
                    self.a.problems.append((ins.addr, "imm_difference does not match"))
                else:
                    self.a.imm_diffs[ins.addr] = (to, frm)
                    self._ref(self.a.data_refs, to, ins.addr)
                    self._ref(self.a.data_refs, frm, ins.addr)
        if len(ops) == 2 and ops[0].kind == "imm" and ops[0].size == "l":
            for mn, dk, dd in (r for r in self.pointer_rules if r[0] not in ("diff", "same", "insn", "fill")):
                if ins.mnemonic == mn and ops[1].kind == dk and \
                        (dd is None or ops[1].value == dd):
                    v = ops[0].value
                    if in_rom(v):
                        self.a.pointer_imms[ins.addr] = v
                        self._ref(self.a.data_refs, v, ins.addr)
                    else:
                        self.a.problems.append(
                            (ins.addr, f"pointer_operand immediate ${v:X} outside ROM"))
                    break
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
