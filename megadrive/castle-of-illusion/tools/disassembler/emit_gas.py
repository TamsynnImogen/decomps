"""Emit an Analysis as GNU as (m68k, --register-prefix-optional) source.

Design rules:
  * The output must rebuild the original ROM byte-for-byte.
  * Every instruction is written symbolically where GNU as reproduces the
    original encoding. Where it would not (it silently optimises some forms,
    e.g. move.l #0,d0 -> moveq), the instruction is written as raw .short
    words with the decoded text kept in a comment. Those are counted and
    reported, not hidden.
  * Undiscovered bytes are emitted as .byte data and stay "unknown".
"""

from __future__ import annotations

import m68k
from analyse import Analysis, ROM_LIMIT

COMMENT = "|"


class Labeller:
    def __init__(self, a: Analysis):
        self.a = a
        self.names: dict[int, str] = {}
        self.inline: set[int] = set()     # placed at an emitted boundary
        self._build()

    def _build(self):
        a = self.a
        want = {}

        def add(addr, prefix):
            if 0 <= addr < ROM_LIMIT and addr not in want:
                want[addr] = prefix

        for addr, s in a.symbols.items():
            want[addr] = None
            self.names[addr] = s.name
        for t in a.calls:
            add(t, "sub")
        for t in a.entry_points:
            add(t, "sub")
        for t in a.branch_refs:
            add(t, "loc")
        for t in a.tables.values():
            add(t.addr, "tbl")
        for t in a.data_refs:
            add(t, "dat")
        # Mirror aliases: a call into RAM resolves to a ROM stub label too.
        for addr, prefix in want.items():
            if addr not in self.names:
                self.names[addr] = f"{prefix}_{addr:06X}"

    def name(self, addr):
        return self.names.get(addr)


def _ext_expr(sym, raw: int, kind: str) -> str:
    """Expression for an external (RAM/hardware) symbol that evaluates to
    exactly the encoded operand value."""
    v = sym.addr & 0xFFFFFFFF
    if kind == "absw":
        # (x).w encodes the low 16 bits; the symbol must sign-extend to raw.
        if v == raw:
            return sym.name
        return None
    if v == raw:
        return sym.name
    if (v & 0xFFFFFF) == raw:
        return f"{sym.name}&0xffffff"
    if (v | 0xFF000000) == raw:
        return f"{sym.name}|0xff000000"
    return None


class Emitter:
    def __init__(self, a: Analysis, raw_insns=frozenset(), probe=False,
                 pad_at=None, pad=0):
        self.a = a
        # Shift test: insert `pad` zero bytes before ROM address `pad_at`
        # (an instruction or table boundary). Not a matching build.
        self.pad_at, self.pad = pad_at, pad
        self.L = Labeller(a)
        self.raw_insns = set(raw_insns)
        self.probe = probe
        self.ext_by24 = {}
        for s in a.ext_symbols.values():
            k = s.addr & 0xFFFFFF
            # a field name beats a structure that starts at the same address
            if k not in self.ext_by24 or (self.ext_by24[k].size and not s.size):
                self.ext_by24[k] = s
        # Sized RAM structures (symbol `size`): an operand inside one is
        # written as Name+offset when no symbol starts at that address.
        self.ext_ranges = sorted((s.addr & 0xFFFFFF, (s.addr & 0xFFFFFF) + s.size, s)
                                 for s in a.ext_symbols.values() if s.size)
        self.stats = {"insn": 0, "insn_raw": 0, "data_bytes": 0,
                      "table_bytes": 0}

    # ---------------------------------------------------------- symbolise
    def sym(self, value, kind):
        if kind in ("target", "pc"):
            # A bare number here would be read by gas as a displacement, not
            # a target, so never leave a PC-relative operand unsymbolised.
            return self.L.name(value) or f"rom_start+0x{value:x}"
        if kind in ("absw", "absl"):
            v24 = value & 0xFFFFFF
            if kind == "absw" and v24 < 0x8000 or kind == "absl" and \
                    v24 < ROM_LIMIT and value >> 24 == 0:
                n = self.L.name(v24)
                if n:
                    return n
            s = self.ext_by24.get(v24)
            if s:
                return _ext_expr(s, value, kind)
            for lo, hi, s in self.ext_ranges:
                if lo < v24 < hi:
                    e = _ext_expr(s, (value - (v24 - lo)) & 0xFFFFFFFF, kind)
                    if e:
                        return f"{e}+0x{v24 - lo:x}" if e == s.name else f"({e})+0x{v24 - lo:x}"
            return None
        if kind == "imm_small":
            # Byte/word immediates are symbolic only when declared as a
            # label distance ([[imm_difference]]).
            cur = getattr(self, "_cur", None)
            if cur is not None and cur.addr in self.a.imm_diffs:
                to, frm = self.a.imm_diffs[cur.addr]
                return f"{self.L.name(to)}-{self.L.name(frm)}"
            return None
        if kind == "imm":
            cur = getattr(self, "_cur", None)
            if cur is not None and self.a.pointer_imms.get(cur.addr) == value:
                return self.L.name(value)
            if cur is not None and cur.addr in self.a.imm_diffs:
                to, frm = self.a.imm_diffs[cur.addr]
                return f"{self.L.name(to)}-{self.L.name(frm)}"
            # Only explicitly declared symbols: an immediate that happens to
            # equal an address is not evidence that it is a pointer.
            s = self.a.symbols.get(value)
            return s.name if s else None
        return None

    # ---------------------------------------------------------- output
    def emit(self) -> str:
        a = self.a
        out = []
        w = out.append
        w(f"{COMMENT} Castle of Illusion (USA/Europe rev 00) - 68000 program")
        w(f"{COMMENT} GENERATED by tools/disassembler/disasm.py from the user's ROM.")
        w(f"{COMMENT} Do not edit: change analysis/symbols.toml and regenerate.")
        w(f"{COMMENT} Contains ROM bytes; never commit this file.")
        w("")
        w(f"{COMMENT} ---- RAM / hardware equates (from analysis/symbols.toml)")
        for s in sorted(a.ext_symbols.values(), key=lambda s: s.addr):
            w(f"\t.equ {s.name}, 0x{s.addr & 0xFFFFFFFF:x}"
              f"\t{COMMENT} {s.kind}, {s.confidence}")
        w("")
        w("\t.text")
        w("rom_start:")

        rom = a.rom
        table_at = {t.addr: t for t in a.tables.values()
                    if t.fmt not in ("bra", "bra_s")}
        boundaries = set(a.instructions) | set(table_at) | set(a.data_tables) | set(a.fill_aligns)
        if self.pad_at is not None:
            boundaries.add(self.pad_at)
        label_addrs = set(self.L.names)

        # Labels that do not land on an emitted boundary need .set
        pending_set = []
        # Labels inside an instruction or table entry are defined relative to
        # an anchor at the start of that instruction/table, so they stay
        # correct if code moves.
        anchors = {}
        for b in label_addrs:
            o = a.owner.get(b)
            if o is not None and o != b:
                anchors[b] = o
                continue
            for t in table_at.values():
                if t.addr < b < t.end and (b - t.addr) % t.stride:
                    anchors[b] = t.addr
        anchor_at = set(anchors.values())
        addr = 0
        end = len(rom)
        while addr < end:
            if self.pad_at is not None and addr == self.pad_at:
                w(f"\t.space {self.pad}\t{COMMENT} shift test padding")
            if addr in anchor_at:
                w(f".Lanchor_{addr:06X}:")
            if addr in label_addrs:
                self._label(w, addr)
            if addr in a.instructions:
                ins = a.instructions[addr]
                self._insn(w, ins)
                for b in range(addr + 1, ins.end):
                    if b in label_addrs:
                        pending_set.append(b)
                addr = ins.end
                continue
            if addr in table_at:
                t = table_at[addr]
                addr = self._table(w, t, label_addrs, pending_set)
                continue
            if addr in a.data_tables:
                addr = self._data_table(w, a.data_tables[addr], label_addrs)
                continue
            if addr in a.fill_aligns:
                fend, align, fill = a.fill_aligns[addr]
                w(f"\t.balign 0x{align:x}, 0x{fill:02x}\t{COMMENT} {addr:06X} filler up to"
                  f" ${fend:06X} (keeps the next block aligned)")
                self.stats["data_bytes"] += fend - addr
                addr = fend
                continue
            # Data run up to next boundary/label/16 bytes.
            stop = addr + 1
            while (stop < end and stop - addr < 16 and stop not in boundaries
                   and stop not in label_addrs):
                stop += 1
            chunk = rom[addr:stop]
            self.stats["data_bytes"] += len(chunk)
            w("\t.byte " + ",".join(f"0x{b:02x}" for b in chunk)
              + f"\t{COMMENT} {addr:06X}")
            addr = stop
        if pending_set:
            w("")
            w(f"{COMMENT} Labels inside instructions (overlapping references)")
            for b in sorted(set(pending_set)):
                o = anchors.get(b)
                if o is None:
                    w(f"\t.set {self.L.name(b)}, rom_start+0x{b:x}")
                else:
                    w(f"\t.set {self.L.name(b)}, .Lanchor_{o:06X}+{b - o}")
        for to, frm, to2, frm2 in getattr(a, "same_distance", ()):
            n = self.L.name
            w(f"\t.if ({n(to)}-{n(frm)}) - ({n(to2)}-{n(frm2)})")
            w(f'\t.error "{n(to)}-{n(frm)} must equal {n(to2)}-{n(frm2)}"')
            w("\t.endif")
        return "\n".join(out) + "\n"

    def _label(self, w, addr):
        name = self.L.name(addr)
        s = self.a.symbols.get(addr)
        w("")
        if s and s.note:
            w(f"{COMMENT} {s.name} [{s.confidence}] {s.note}")
        w(f"{name}:")

    def _insn(self, w, ins):
        self.stats["insn"] += 1
        self._cur = ins
        text = m68k.render(ins, self.sym)
        self._cur = None
        raw = self.a.rom[ins.addr:ins.end]
        if ins.addr in self.raw_insns:
            self.stats["insn_raw"] += 1
            words = ",".join(f"0x{int.from_bytes(raw[i:i+2], 'big'):04x}"
                             for i in range(0, len(raw), 2))
            w(f"\t.short {words}\t{COMMENT} {ins.addr:06X} {text}  [raw]")
            return
        if self.probe and not ins.mnemonic.startswith("db"):
            # dbcc is a relaxable frag in gas, so its size is not known in
            # pass 1; the final byte comparison still checks it.
            w(f"1:\t{text}")
            w(f"\t.if (. - 1b) - {ins.length}")
            w(f'\t.warning "SIZE {ins.addr:06X}"')
            w("\t.endif")
        else:
            w(f"\t{text:<44}{COMMENT} {ins.addr:06X}")

    def _data_table(self, w, t, label_addrs):
        rom = self.a.rom
        w(f"{COMMENT} data table: {' '.join(t.fields)} x{t.count} ({t.confidence})")
        p = t.addr
        for i in range(t.count):
            parts = []
            for f in t.fields:
                n = {"u8": 1, "u16": 2, "off16": 2, "ptr16": 2, "lo16": 2}.get(f, 4)
                if p != t.addr and p in label_addrs:
                    if parts:
                        w("\t" + "; ".join(parts))
                        parts = []
                    self._label(w, p)
                v = int.from_bytes(rom[p:p + n], "big")
                d = {1: ".byte", 2: ".short", 4: ".long"}[n]
                txt = None
                if f == "lo16" and self.L.name((t.hi << 16) | v):
                    ln = self.L.name((t.hi << 16) | v)
                    # gas rejects the value if the target leaves the bank
                    # upwards; shift_test.py checks the linked ROM too.
                    txt = f"{d} {ln}-0x{t.hi << 16:x}"
                if f == "ptr16" and v and self.L.name(v):
                    txt = f"{d} {self.L.name(v)}"
                if f == "off16":
                    b = t.addr if t.base is None else t.base
                    tn, bn = self.L.name(b + v), self.L.name(b)
                    if tn and bn:
                        txt = f"{d} {tn}-{bn}"
                if f == "addr32" and v and v < len(rom):
                    name = self.L.name(v)
                    if name:
                        txt = f"{d} {name}"
                if f in ("ptr32", "ptr32_flag") and v:
                    tgt = v & ~1 if f == "ptr32_flag" else v
                    name = self.L.name(tgt)
                    if name:
                        txt = f"{d} {name}" + ("+1" if tgt != v else "")
                if txt is None:
                    txt = f"{d} 0x{v:0{2 * n}x}"
                parts.append(txt)
                p += n
            self.stats["table_bytes"] += t.stride
            w(f"\t{'; '.join(parts):<44}{COMMENT} {p - t.stride:06X}")
        return t.end

    def _table(self, w, t, label_addrs, pending_set):
        rom = self.a.rom
        base_name = self.L.name(t.addr)
        w(f"{COMMENT} jump table: {t.fmt} x{t.count} ({t.source}"
          f"{', ' + t.confidence if t.source == 'manual' else ''})")
        for b in range(t.addr + 1, t.end):
            if (b - t.addr) % t.stride and b in label_addrs:
                pending_set.append(b)
        for i in range(t.count):
            p = t.addr + i * t.stride
            if i and p in label_addrs:
                self._label(w, p)
            raw = rom[p:p + t.stride]
            val = int.from_bytes(raw, "big")
            line = None
            if i not in t.skip:
                if t.fmt == "word_abs":
                    n = self.L.name(val)
                    line = f"\t.short {n}" if n else None
                elif t.fmt == "long_abs":
                    n = self.L.name(val & 0xFFFFFF)
                    line = f"\t.long {n}" if n and val >> 24 == 0 else None
                elif t.fmt in ("word_rel", "word_rel_u"):
                    off = int.from_bytes(raw, "big",
                                         signed=t.fmt == "word_rel")
                    n = self.L.name(t.addr + off)
                    line = f"\t.short {n}-{base_name}" if n else None
                elif t.fmt == "byte_rel":
                    n = self.L.name(t.base + val)
                    b = self.L.name(t.base)
                    line = f"\t.byte {n}-{b}" if n and b else None
            if line is None:
                fmt = {1: ".byte", 2: ".short", 4: ".long"}[t.stride]
                line = f"\t{fmt} 0x{val:0{t.stride * 2}x}"
                if i in t.skip:
                    line += f"\t{COMMENT} [{i}] not a code address"
            self.stats["table_bytes"] += t.stride
            w(f"{line:<45}{COMMENT} {p:06X}")
        return t.end
