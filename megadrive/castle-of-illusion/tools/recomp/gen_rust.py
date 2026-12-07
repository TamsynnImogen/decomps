#!/usr/bin/env python3
"""Static translation of the game's 68000 code into Rust (M7, hybrid
approach: docs/native-engine-architecture.md, "Translated code").

    gen_rust.py [--out build/recomp/coi_recomp.rs]

Reads the user's ROM and the analyser's instruction list (the same one
`make disasm` emits and rebuilds byte for byte) and writes one Rust
function per routine. The output is derived from the ROM, like the
disassembly listing: it stays in build/ and is never committed. The
native crate coi-recomp compiles it in when present.

Model (runtime: native/recomp/src/rt.rs):
* registers, condition codes and the bus live in `M`; every instruction
  becomes a few Rust statements on it;
* a routine is `fn f_ADDR(m, pc) -> u32`: a loop over its basic blocks,
  entered at any of its block leaders; it returns the address that its
  `rts`/`rte` popped;
* `jsr`/`bsr` push the return address on the 68000 stack in work RAM (so
  RAM stays identical to the original) and call the target; if the
  callee returns anywhere else than the expected address (code that drops
  or replaces return addresses) the caller returns that address in turn,
  up to the top-level loop, which dispatches it;
* computed jumps and calls, and the RAM vector stubs at $FFFF60, go
  through `dispatch`, which knows every block leader;
* routines in OVERRIDES are replaced by hand-written Rust (frame end,
  translated player); their generated version stays available.
"""

from __future__ import annotations

import argparse
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler"), str(ROOT / "tools" / "trace_analyser")]

import analyse  # noqa: E402
import m68k  # noqa: E402

# address -> Rust path of the hand-written replacement (native/recomp/src)
OVERRIDES = {
    0x0095B8: "crate::rt::wait_vblank",       # WaitVBlank: frame end
    0x00AEA2: "crate::overrides::player_handler",
}
VECTORS = (0x0000CF92, 0x0000D4C6)  # VBlank (level 6), HBlank (level 4)

BITS = {"b": 8, "w": 16, "l": 32}
MASK = {8: "0xFF", 16: "0xFFFF", 32: "0xFFFF_FFFF"}
COND = {
    "t": "true", "f": "false", "hi": "(!m.c && !m.z)", "ls": "(m.c || m.z)",
    "cc": "!m.c", "cs": "m.c", "ne": "!m.z", "eq": "m.z", "vc": "!m.v", "vs": "m.v",
    "pl": "!m.n", "mi": "m.n", "ge": "(m.n == m.v)", "lt": "(m.n != m.v)",
    "gt": "(!m.z && m.n == m.v)", "le": "(m.z || m.n != m.v)",
}


class Unsupported(Exception):
    pass


def table_targets(a, t):
    import routine_cases
    return routine_cases.table_targets(a, t)


def h(v):
    return f"0x{v & 0xFFFFFFFF:X}"


class Gen:
    def __init__(self, a):
        self.a = a
        self.ins = a.instructions
        self.tmp = 0

    # ------------------------------------------------------------ operands
    def t(self):
        self.tmp += 1
        return f"t{self.tmp}"

    def xreg(self, o):
        r = f"m.d[{o.xreg[1]}]" if o.xreg[0] == "d" else f"m.a[{o.xreg[1]}]"
        return f"({r} as u16 as i16 as i32 as u32)" if o.xsize == "w" else r

    def addr_of(self, o, bits, code):
        """Address expression of a memory operand; side effects (pre/post
        increment) are appended to code and happen once."""
        k = o.kind
        if k == "ind":
            v = self.t()
            code.append(f"let {v} = m.a[{o.reg}];")
            return v
        if k == "post":
            v = self.t()
            inc = 2 if bits == 8 and o.reg == 7 else bits // 8
            code.append(f"let {v} = m.a[{o.reg}]; m.a[{o.reg}] = {v}.wrapping_add({inc});")
            return v
        if k == "pre":
            v = self.t()
            inc = 2 if bits == 8 and o.reg == 7 else bits // 8
            code.append(f"m.a[{o.reg}] = m.a[{o.reg}].wrapping_sub({inc}); let {v} = m.a[{o.reg}];")
            return v
        if k == "d16":
            v = self.t()
            code.append(f"let {v} = m.a[{o.reg}].wrapping_add({h(o.value)});")
            return v
        if k == "idx":
            v = self.t()
            code.append(f"let {v} = m.a[{o.reg}].wrapping_add({h(o.value)}).wrapping_add({self.xreg(o)});")
            return v
        if k in ("absw", "absl", "pcd"):
            return h(o.value)
        if k == "pcidx":
            v = self.t()
            code.append(f"let {v} = {h(o.value)}u32.wrapping_add({self.xreg(o)});")
            return v
        raise Unsupported(f"address of {k}")

    def rd(self, bits, addr):
        return {8: f"m.rb({addr})", 16: f"m.rw({addr})", 32: f"m.rl({addr})"}[bits]

    def wr(self, bits, addr, val):
        return {8: f"m.wb({addr}, {val});", 16: f"m.ww({addr}, {val});", 32: f"m.wl({addr}, {val});"}[bits]

    def src(self, o, bits, code):
        """Value of a source operand, zero-extended to u32, masked to size."""
        k = o.kind
        if k == "dn":
            return f"(m.d[{o.reg}] & {MASK[bits]})"
        if k == "an":
            return f"(m.a[{o.reg}] & {MASK[bits]})"
        if k == "imm":
            return h(o.value & int(MASK[bits].replace("_", ""), 16))
        if k == "quick":
            return h(o.value & 0xFFFFFFFF)
        v = self.t()
        code.append(f"let {v} = {self.rd(bits, self.addr_of(o, bits, code))};")
        return v

    def dst(self, o, bits, code):
        """(read expression, write function) for a read-modify-write
        destination; the address is computed once."""
        k = o.kind
        if k == "dn":
            def w(val, r=o.reg):
                if bits == 32:
                    return f"m.d[{r}] = {val};"
                return f"m.d[{r}] = (m.d[{r}] & !{MASK[bits]}) | ({val} & {MASK[bits]});"
            return f"(m.d[{o.reg}] & {MASK[bits]})", w
        if k == "an":
            return f"m.a[{o.reg}]", (lambda val, r=o.reg: f"m.a[{r}] = {val};")
        ea = self.addr_of(o, bits, code)
        v = self.t()
        code.append(f"let {v}_a = {ea}; let {v}_r = {self.rd(bits, f'{v}_a')};")
        return f"{v}_r", (lambda val: self.wr(bits, f"{v}_a", val))

    def store(self, o, bits, val, code):
        """Write-only destination."""
        k = o.kind
        if k == "dn":
            if bits == 32:
                code.append(f"m.d[{o.reg}] = {val};")
            else:
                code.append(f"m.d[{o.reg}] = (m.d[{o.reg}] & !{MASK[bits]}) | ({val} & {MASK[bits]});")
            return
        if k == "an":
            code.append(f"m.a[{o.reg}] = {val};")
            return
        code.append(self.wr(bits, self.addr_of(o, bits, code), val))

    # -------------------------------------------------------- instructions
    def insn(self, i, code):
        """Translates a non-control-flow instruction (and the data part of
        control-flow ones) into code."""
        mn = i.mnemonic
        base, _, sz = mn.partition(".")
        bits = BITS.get(sz, 0)
        ops = i.operands
        c = code

        if base in ("move", "movea") and ops[1].kind in ("sr", "ccr"):
            if ops[0].kind != "imm":
                raise Unsupported("move to sr from non-immediate")
            fn = "set_sr" if ops[1].kind == "sr" else "set_ccr"
            c.append(f"m.{fn}({h(ops[0].value)});")
            return
        if base == "move" and ops[1].kind == "usp":
            c.append(f"m.usp = m.a[{ops[0].reg}];")
            return
        if base == "move":
            s = self.src(ops[0], bits, c)
            v = self.t()
            c.append(f"let {v} = {s};")
            self.store(ops[1], bits, v, c)
            c.append(f"m.nz({v}, {bits});")
            return
        if base == "movea":
            s = self.src(ops[0], bits, c)
            if bits == 16:
                s = f"({s} as u16 as i16 as i32 as u32)"
            c.append(f"m.a[{ops[1].reg}] = {s};")
            return
        if base == "moveq":
            v = (ops[0].value & 0xFF)
            v = v - 0x100 if v & 0x80 else v
            c.append(f"m.d[{ops[1].reg}] = {h(v)}; m.nz({h(v)}, 32);")
            return
        if base == "lea":
            c.append(f"m.a[{ops[1].reg}] = {self.addr_of(ops[0], 32, c)};")
            return
        if base == "clr":
            self.store(ops[0], bits, "0", c)
            c.append(f"m.nz(0, {bits});")
            return
        if base == "tst":
            s = self.src(ops[0], bits, c)
            c.append(f"m.nz({s}, {bits});")
            return
        if base in ("add", "sub", "addi", "subi", "addq", "subq", "adda", "suba"):
            op = "add" if base.startswith("add") else "sub"
            if ops[1].kind == "an":
                s = self.src(ops[0], bits, c)
                if bits == 16 and ops[0].kind != "quick":
                    s = f"({s} as u16 as i16 as i32 as u32)"
                fn = "wrapping_add" if op == "add" else "wrapping_sub"
                c.append(f"m.a[{ops[1].reg}] = m.a[{ops[1].reg}].{fn}({s});")
                return
            s = self.src(ops[0], bits, c)
            sv = self.t()
            c.append(f"let {sv} = {s};")
            r, w = self.dst(ops[1], bits, c)
            v = self.t()
            c.append(f"let {v} = m.{op}({bits}, {sv}, {r});")
            c.append(w(v))
            return
        if base in ("cmp", "cmpi", "cmpa"):
            s = self.src(ops[0], bits, c)
            if base == "cmpa":
                if bits == 16:
                    s = f"({s} as u16 as i16 as i32 as u32)"
                c.append(f"m.cmp(32, {s}, m.a[{ops[1].reg}]);")
                return
            sv = self.t()
            c.append(f"let {sv} = {s};")
            d = self.src(ops[1], bits, c)
            dv = self.t()
            c.append(f"let {dv} = {d}; m.cmp({bits}, {sv}, {dv});")
            return
        if base in ("and", "andi", "or", "ori", "eor", "eori"):
            sym = {"a": "&", "o": "|", "e": "^"}[base[0]]
            if ops[1].kind in ("sr", "ccr"):
                fn = "sr_op" if ops[1].kind == "sr" else "ccr_op"
                c.append(f"m.{fn}('{sym}', {h(ops[0].value)});")
                return
            s = self.src(ops[0], bits, c)
            sv = self.t()
            c.append(f"let {sv} = {s};")
            r, w = self.dst(ops[1], bits, c)
            v = self.t()
            c.append(f"let {v} = ({r} {sym} {sv}) & {MASK[bits]};")
            c.append(w(v))
            c.append(f"m.nz({v}, {bits});")
            return
        if base in ("neg", "not"):
            r, w = self.dst(ops[0], bits, c)
            v = self.t()
            if base == "neg":
                c.append(f"let {v} = m.sub({bits}, {r}, 0);")
            else:
                c.append(f"let {v} = !{r} & {MASK[bits]}; m.nz({v}, {bits});")
            c.append(w(v))
            return
        if base == "ext":
            r = ops[0].reg
            if bits == 16:
                c.append(f"let v = m.d[{r}] as u8 as i8 as i16 as u16 as u32; "
                         f"m.d[{r}] = (m.d[{r}] & 0xFFFF_0000) | v; m.nz(v, 16);")
            else:
                c.append(f"m.d[{r}] = m.d[{r}] as u16 as i16 as i32 as u32; m.nz(m.d[{r}], 32);")
            return
        if base == "swap":
            r = ops[0].reg
            c.append(f"m.d[{r}] = m.d[{r}].rotate_left(16); m.nz(m.d[{r}], 32);")
            return
        if base == "exg":
            x = "d" if ops[0].kind == "dn" else "a"
            y = "d" if ops[1].kind == "dn" else "a"
            c.append(f"let t = m.{x}[{ops[0].reg}]; m.{x}[{ops[0].reg}] = m.{y}[{ops[1].reg}]; m.{y}[{ops[1].reg}] = t;")
            return
        if base in ("mulu", "muls", "divu", "divs"):
            s = self.src(ops[0], 16, c)
            c.append(f"m.{base}({s}, {ops[1].reg});")
            return
        if base in ("asl", "asr", "lsl", "lsr", "rol", "ror", "roxl", "roxr"):
            if len(ops) == 1:          # memory form: word, count 1
                r, w = self.dst(ops[0], 16, c)
                v = self.t()
                c.append(f"let {v} = m.shift(\"{base}\", 16, {r}, 1);")
                c.append(w(v))
                return
            if ops[0].kind == "quick":
                cnt = h(ops[0].value)
            else:
                cnt = f"(m.d[{ops[0].reg}] & 63)"
            r, w = self.dst(ops[1], bits, c)
            v = self.t()
            c.append(f"let {v} = m.shift(\"{base}\", {bits}, {r}, {cnt});")
            c.append(w(v))
            return
        if base in ("btst", "bset", "bclr", "bchg"):
            nb = 32 if ops[1].kind == "dn" else 8
            if ops[0].kind == "imm":
                bit = h(ops[0].value % nb)
            else:
                bit = f"(m.d[{ops[0].reg}] % {nb})"
            bv = self.t()
            c.append(f"let {bv} = {bit};")
            if base == "btst":
                d = self.src(ops[1], nb, c)
                c.append(f"m.z = ({d} >> {bv}) & 1 == 0;")
                return
            r, w = self.dst(ops[1], nb, c)
            v = self.t()
            c.append(f"let {v} = {r}; m.z = ({v} >> {bv}) & 1 == 0;")
            op = {"bset": f"{v} | (1 << {bv})", "bclr": f"{v} & !(1 << {bv})", "bchg": f"{v} ^ (1 << {bv})"}[base]
            c.append(w(f"({op})"))
            return
        if base[0] == "s" and base[1:] in COND and base not in ("sub", "subq", "subi", "suba", "swap"):
            self.store(ops[0], 8, f"(if {COND[base[1:]]} {{ 0xFF }} else {{ 0 }})", c)
            return
        if base == "movem":
            self.movem(i, bits, c)
            return
        if base == "nop":
            return
        raise Unsupported(mn)

    def movem(self, i, bits, c):
        ops = i.operands
        if ops[0].kind == "reglist":           # registers to memory
            mask, o = ops[0].value, ops[1]
            regs = [r for r in range(16) if mask >> r & 1]
            name = lambda r: f"m.d[{r}]" if r < 8 else f"m.a[{r - 8}]"  # noqa: E731
            if o.kind == "pre":
                c.append(f"let mut p = m.a[{o.reg}];")
                for r in reversed(regs):
                    c.append(f"p = p.wrapping_sub({bits // 8}); {self.wr(bits, 'p', name(r))}")
                c.append(f"m.a[{o.reg}] = p;")
            else:
                ea = self.addr_of(o, bits, c)
                c.append(f"let mut p = {ea};")
                for r in regs:
                    c.append(f"{self.wr(bits, 'p', name(r))} p = p.wrapping_add({bits // 8});")
            return
        o, mask = ops[0], ops[1].value              # memory to registers
        regs = [r for r in range(16) if mask >> r & 1]
        if o.kind == "post":
            c.append(f"let mut p = m.a[{o.reg}];")
        else:
            c.append(f"let mut p = {self.addr_of(o, bits, c)};")
        for r in regs:
            v = self.rd(bits, "p")
            if bits == 16:
                v = f"({v} as u16 as i16 as i32 as u32)"
            dst = f"m.d[{r}]" if r < 8 else f"m.a[{r - 8}]"
            c.append(f"{dst} = {v}; p = p.wrapping_add({bits // 8});")
        if o.kind == "post":
            c.append(f"m.a[{o.reg}] = p;")


def build(a):
    ins = a.instructions
    # ---- entries: everything control can arrive at other than by
    # falling through or branching inside a routine
    entries = set(VECTORS)
    entries.add(int.from_bytes(a.rom[4:8], "big"))      # reset
    for i in ins.values():
        if i.flow == "call" and i.target is not None and i.target in ins:
            entries.add(i.target)
        if i.flow == "jump" and i.mnemonic.startswith("jmp") and i.target in ins:
            entries.add(i.target)
    for t in a.tables.values():
        entries.update(x for x in table_targets(a, t) if x in ins)
    entries.update(x for x in a.entry_points if x in ins)
    # RAM vector stubs ($00044C..): jmp targets
    entries.update(OVERRIDES)
    entries = {e for e in entries if e in ins}

    def body(entry):
        """Instruction addresses of the routine at entry: fallthrough and
        branches (conditional or bra) followed; unconditional jmp to another
        entry ends the walk (tail call)."""
        seen, todo = set(), [entry]
        while todo:
            pc = todo.pop()
            while pc in ins and pc not in seen:
                i = ins[pc]
                seen.add(pc)
                if i.flow == "cond" and i.target in ins:
                    todo.append(i.target)
                if i.flow == "jump":
                    if i.target in ins and not (i.mnemonic.startswith("jmp") and i.target in entries and i.target != entry):
                        todo.append(i.target)
                    break
                if i.flow in ("return", "ijump", "halt"):
                    break
                pc = i.end
        return seen

    routines = {e: body(e) for e in sorted(entries)}
    # leaders per routine
    leaders = {}
    for e, b in routines.items():
        L = {e}
        for pc in b:
            i = ins[pc]
            if i.flow == "cond" or (i.flow == "jump" and i.target in b):
                if i.target in b:
                    L.add(i.target)
                if i.end in b:
                    L.add(i.end)
            if i.mnemonic.startswith("dbf"):
                L.add(i.target)
            if i.flow in ("call", "icall") and i.end in b:
                L.add(i.end)
        leaders[e] = L
    return entries, routines, leaders


def owner_map(routines, leaders):
    """address -> routine entry for dispatch (an address that is a leader
    of several routines goes to the one where it is the entry, else the
    first)."""
    own = {}
    for e in sorted(routines):
        for L in sorted(leaders[e]):
            if L == e or L not in own:
                own[L] = e
    for e in routines:
        own[e] = e
    return own


def fname(e):
    return f"f_{e:06X}"


def emit(a, out):
    g = Gen(a)
    ins = a.instructions
    entries, routines, leaders = build(a)
    own = owner_map(routines, leaders)
    lines = ["// Generated by tools/recomp/gen_rust.py from the user's ROM. Do not edit;",
             "// do not commit (derived from the ROM's code).",
             "// (lints are allowed where it is included: native/recomp/src/lib.rs)",
             "use crate::rt::M;", ""]
    unsupported = defaultdict(int)

    def call_target(t):
        if t in OVERRIDES:
            return f"{OVERRIDES[t]}(m)"
        if t in own:
            return f"{fname(own[t])}(m, {h(t)})"
        return f"dispatch(m, {h(t)})"

    for e in sorted(routines):
        b = routines[e]
        L = sorted(leaders[e])
        Ls = set(L)
        lines.append(f"pub fn {fname(e)}(m: &mut M, mut pc: u32) -> u32 {{")
        lines.append("    loop {")
        lines.append("        match pc {")
        for lead in L:
            lines.append(f"            {h(lead)} => {{")
            pc = lead
            body_lines = []
            n = 0
            while True:
                i = ins[pc]
                n += 1
                c = []
                g.tmp = 0
                c.append(f"// {pc:06X} {m68k.render(i)}")
                mn = i.mnemonic
                base = mn.split(".")[0]
                term = None
                try:
                    if i.flow == "normal":
                        g.insn(i, c)
                    elif base in ("bra", "jmp") and i.flow == "jump":
                        t = i.target
                        if t in Ls:
                            term = f"pc = {h(t)}; continue;"
                            if t <= pc:
                                term = f"m.backedge({h(t)}); {term}"
                        else:
                            term = f"return {call_target(t)};"
                    elif i.flow == "cond" and base == "dbf":
                        r = i.operands[0].reg
                        c.append(f"let cnt = (m.d[{r}] as u16).wrapping_sub(1); "
                                 f"m.d[{r}] = (m.d[{r}] & 0xFFFF_0000) | cnt as u32;")
                        bk = f"m.backedge({h(i.target)}); " if i.target <= pc else ""
                        c.append(f"if cnt != 0xFFFF {{ {bk}pc = {h(i.target)}; continue; }}")
                        term = f"pc = {h(i.end)}; continue;"
                    elif i.flow == "cond":
                        cond = COND[base[1:]]
                        t = i.target
                        if t in Ls:
                            bk = f"m.backedge({h(t)}); " if t <= pc else ""
                            c.append(f"if {cond} {{ {bk}pc = {h(t)}; continue; }}")
                        else:
                            c.append(f"if {cond} {{ return {call_target(t)}; }}")
                        term = f"pc = {h(i.end)}; continue;"
                    elif i.flow == "call" and i.target is not None:
                        nxt = h(i.end)
                        c.append(f"m.push32({nxt});")
                        c.append(f"let r = {call_target(i.target)}; if r != {nxt} {{ return r; }}")
                        term = f"pc = {nxt}; continue;"
                    elif i.flow in ("icall", "ijump"):
                        o = i.operands[0]
                        tgt = g.addr_of(o, 32, c)
                        if i.flow == "icall":
                            nxt = h(i.end)
                            c.append(f"let tg = {tgt}; m.push32({nxt});")
                            c.append(f"let r = dispatch(m, tg); if r != {nxt} {{ return r; }}")
                            term = f"pc = {nxt}; continue;"
                        else:
                            term = f"return dispatch(m, {tgt});"
                    elif base == "rts":
                        term = "return m.pop32() & 0xFF_FFFF;"
                    elif base == "rte":
                        term = "return m.rte();"
                    else:
                        raise Unsupported(f"flow {i.flow} {mn}")
                except Unsupported as ex:
                    unsupported[str(ex)] += 1
                    c.append(f"m.unsupported({h(pc)}, \"{ex}\");")
                    term = term or "return m.halt();"
                body_lines += c
                if term:
                    body_lines.append(term)
                    break
                pc = i.end
                if pc not in b:
                    body_lines.append(f"return {call_target(pc)};")
                    break
                if pc in Ls:
                    body_lines.append(f"pc = {h(pc)}; continue;")
                    break
            lines.append(f"                m.steps += {n};")
            lines += ["                " + x for x in body_lines]
            lines.append("            }")
        lines.append(f"            _ => return m.bad_entry({h(e)}, pc),")
        lines.append("        }")
        lines.append("    }")
        lines.append("}")
        lines.append("")

    lines.append("/// Runs the code at `pc` (any block leader, override or RAM stub)")
    lines.append("/// until it returns; gives the address returned to.")
    lines.append("pub fn dispatch(m: &mut M, pc: u32) -> u32 {")
    lines.append("    match pc & 0xFF_FFFF {")
    for t in sorted(OVERRIDES):
        lines.append(f"        {h(t)} => {OVERRIDES[t]}(m),")
    for addr in sorted(own):
        if addr in OVERRIDES:
            continue
        lines.append(f"        {h(addr)} => {fname(own[addr])}(m, {h(addr)}),")
    lines.append("        p => m.dispatch_other(p),")
    lines.append("    }")
    lines.append("}")
    lines.append("")
    lines.append("/// Generated (untranslated-by-hand) version of an overridden routine.")
    lines.append("pub fn original(m: &mut M, pc: u32) -> u32 {")
    lines.append("    match pc {")
    for t in sorted(OVERRIDES):
        lines.append(f"        {h(t)} => {fname(own[t])}(m, {h(t)}),")
    lines.append("        _ => m.bad_entry(0, pc),")
    lines.append("    }")
    lines.append("}")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines) + "\n")
    return len(routines), sum(len(b) for b in routines.values()), len(ins), unsupported


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "build" / "recomp" / "coi_recomp.rs"))
    args = ap.parse_args(argv)
    from common.rom import load_rom
    rom = load_rom().data
    a = analyse.Analyser(rom, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    nr, ni, total, uns = emit(a, Path(args.out))
    print(f"{nr} routines, {ni} instructions emitted ({total} distinct in the analysis)")
    for k, v in sorted(uns.items()):
        print(f"  unsupported: {k} x{v}")


if __name__ == "__main__":
    main()
