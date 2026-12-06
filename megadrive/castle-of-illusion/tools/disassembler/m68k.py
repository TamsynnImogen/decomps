"""Motorola 68000 instruction decoder.

Decodes plain MC68000 instructions only (no 68010+ forms). Invalid or
68010+-only encodings raise DecodeError, which matters because the analyser
uses decoding failures as evidence that a region is not code.

Operands are kept structured (see the Operand classes) so that the emitter can
substitute symbolic names for addresses after analysis. Rendering follows GNU
as m68k syntax with --register-prefix-optional.
"""

from __future__ import annotations

from dataclasses import dataclass, field


class DecodeError(Exception):
    pass


# ---------------------------------------------------------------------------
# Operands
# ---------------------------------------------------------------------------

@dataclass
class Operand:
    kind: str                 # see render_operand
    reg: int = 0              # register number
    value: int = 0            # displacement / address / immediate / target
    size: str = ""            # immediate size, or index size ('w'/'l')
    xreg: str = ""            # index register name for indexed modes
    xsize: str = ""
    raw_long_hi: int = 0      # for abs.l: top byte as encoded (00 vs FF)


def _sx8(v):
    return v - 0x100 if v & 0x80 else v


def _sx16(v):
    return v - 0x10000 if v & 0x8000 else v


def _sx32(v):
    return v - 0x100000000 if v & 0x80000000 else v


# Mode groups (68000 effective-address categories).
DN, AN, IND, POST, PRE, D16, IDX, ABSW, ABSL, PCD, PCX, IMM = range(12)
ALL = frozenset(range(12))
DATA = ALL - {AN}
MEM = ALL - {DN, AN}
CTRL = frozenset({IND, D16, IDX, ABSW, ABSL, PCD, PCX})
ALT = frozenset({DN, AN, IND, POST, PRE, D16, IDX, ABSW, ABSL})
DATA_ALT = ALT - {AN}
MEM_ALT = ALT - {DN, AN}
CTRL_ALT = CTRL - {PCD, PCX}

CONDS = ["t", "f", "hi", "ls", "cc", "cs", "ne", "eq",
         "vc", "vs", "pl", "mi", "ge", "lt", "gt", "le"]
SIZES = {0: "b", 1: "w", 2: "l"}


@dataclass
class Instruction:
    addr: int
    length: int
    mnemonic: str
    operands: list = field(default_factory=list)
    # Control flow classification:
    #   normal, jump, cond, call, return, ijump, icall, halt
    flow: str = "normal"
    target: int | None = None       # direct branch/jump/call target

    @property
    def end(self):
        return self.addr + self.length


class _Reader:
    def __init__(self, data: bytes, addr: int):
        self.data = data
        self.start = addr
        self.pc = addr

    def word(self) -> int:
        if self.pc + 2 > len(self.data):
            raise DecodeError("read past end of ROM")
        v = (self.data[self.pc] << 8) | self.data[self.pc + 1]
        self.pc += 2
        return v

    def long(self) -> int:
        return (self.word() << 16) | self.word()


def _index_operand(r: _Reader, base_kind: str, reg: int, base_pc: int):
    ext = r.word()
    if ext & 0x0700:
        # Bits 8-10 are 68020 full-format / scale fields; a 68000 assembler
        # never produces them.
        raise DecodeError("non-68000 index extension word")
    xn = (ext >> 12) & 7
    xname = ("a" if ext & 0x8000 else "d") + str(xn)
    xsize = "l" if ext & 0x0800 else "w"
    disp = _sx8(ext & 0xFF)
    if base_kind == "pcidx":
        return Operand("pcidx", value=(base_pc + disp) & 0xFFFFFF, xreg=xname,
                       xsize=xsize)
    return Operand("idx", reg=reg, value=disp, xreg=xname, xsize=xsize)


def decode_ea(r: _Reader, mode: int, reg: int, size: str, allowed) -> Operand:
    if mode == 0:
        key, op = DN, Operand("dn", reg=reg)
    elif mode == 1:
        key, op = AN, Operand("an", reg=reg)
    elif mode == 2:
        key, op = IND, Operand("ind", reg=reg)
    elif mode == 3:
        key, op = POST, Operand("post", reg=reg)
    elif mode == 4:
        key, op = PRE, Operand("pre", reg=reg)
    elif mode == 5:
        key = D16
        if key not in allowed:
            raise DecodeError("ea mode not allowed")
        op = Operand("d16", reg=reg, value=_sx16(r.word()))
    elif mode == 6:
        key = IDX
        if key not in allowed:
            raise DecodeError("ea mode not allowed")
        op = _index_operand(r, "idx", reg, 0)
    else:
        if reg == 0:
            key = ABSW
            if key not in allowed:
                raise DecodeError("ea mode not allowed")
            op = Operand("absw", value=_sx16(r.word()) & 0xFFFFFFFF)
        elif reg == 1:
            key = ABSL
            if key not in allowed:
                raise DecodeError("ea mode not allowed")
            v = r.long()
            op = Operand("absl", value=v, raw_long_hi=v >> 24)
        elif reg == 2:
            key = PCD
            if key not in allowed:
                raise DecodeError("ea mode not allowed")
            base = r.pc
            op = Operand("pcd", value=(base + _sx16(r.word())) & 0xFFFFFF)
        elif reg == 3:
            key = PCX
            if key not in allowed:
                raise DecodeError("ea mode not allowed")
            base = r.pc
            op = _index_operand(r, "pcidx", 0, base)
        elif reg == 4:
            key = IMM
            if key not in allowed:
                raise DecodeError("ea mode not allowed")
            if size == "b":
                # Some assemblers sign-extend byte immediates into the high
                # byte. Accept it; the round-trip check flags any mismatch.
                w = r.word()
                op = Operand("imm", value=w & 0xFF, size="b")
            elif size == "w":
                op = Operand("imm", value=r.word(), size="w")
            elif size == "l":
                op = Operand("imm", value=r.long(), size="l")
            else:
                raise DecodeError("immediate without size")
        else:
            raise DecodeError("invalid ea mode 7 register")
    if key not in allowed:
        raise DecodeError("ea mode not allowed")
    return op


def _reglist(mask: int, predec: bool) -> Operand:
    if predec:
        mask = int(f"{mask:016b}"[::-1], 2)
    return Operand("reglist", value=mask)


# ---------------------------------------------------------------------------
# Decoder
# ---------------------------------------------------------------------------

def decode(data: bytes, addr: int) -> Instruction:
    if addr & 1:
        raise DecodeError("odd address")
    r = _Reader(data, addr)
    op = r.word()
    mn, ops, flow, target = _decode_body(r, op, addr)
    return Instruction(addr, r.pc - addr, mn, ops, flow, target)


def _ea_fields(op):
    return (op >> 3) & 7, op & 7


def _decode_body(r: _Reader, op: int, addr: int):
    group = op >> 12
    mode, reg = _ea_fields(op)
    rx = (op >> 9) & 7

    # ------------------------------------------------------------ group 0
    if group == 0:
        if op & 0x0100:
            if mode == 1:
                opm = (op >> 6) & 7
                sz = "w" if opm in (4, 6) else "l"
                disp = Operand("d16", reg=reg, value=_sx16(r.word()))
                d = Operand("dn", reg=rx)
                if opm in (4, 5):
                    return f"movep.{sz}", [disp, d], "normal", None
                return f"movep.{sz}", [d, disp], "normal", None
            kind = ("btst", "bchg", "bclr", "bset")[(op >> 6) & 3]
            allowed = DATA if kind == "btst" else DATA_ALT
            dst = decode_ea(r, mode, reg, "b", allowed)
            return kind, [Operand("dn", reg=rx), dst], "normal", None

        # Immediate-to-CCR/SR forms
        special = {0x003C: ("ori", "ccr"), 0x007C: ("ori", "sr"),
                   0x023C: ("andi", "ccr"), 0x027C: ("andi", "sr"),
                   0x0A3C: ("eori", "ccr"), 0x0A7C: ("eori", "sr")}
        if op in special:
            name, dest = special[op]
            w = r.word()
            if dest == "ccr":
                if w & 0xFF00:
                    raise DecodeError("ccr immediate high byte")
                return f"{name}.b", [Operand("imm", value=w, size="b"),
                                     Operand(dest)], "normal", None
            return f"{name}.w", [Operand("imm", value=w, size="w"),
                                 Operand(dest)], "normal", None

        if rx == 4:
            kind = ("btst", "bchg", "bclr", "bset")[(op >> 6) & 3]
            bit = r.word() & 0xFF
            # btst #n allows PC-relative sources but not immediate.
            allowed = (DATA - {IMM}) if kind == "btst" else DATA_ALT
            dst = decode_ea(r, mode, reg, "b", allowed)
            return kind, [Operand("imm", value=bit, size="b"), dst], \
                "normal", None
        names = {0: "ori", 1: "andi", 2: "subi", 3: "addi", 5: "eori",
                 6: "cmpi"}
        if rx not in names:
            raise DecodeError("invalid group 0")
        sz = SIZES.get((op >> 6) & 3)
        if sz is None:
            raise DecodeError("invalid size")
        imm = decode_ea(r, 7, 4, sz, {IMM})
        dst = decode_ea(r, mode, reg, sz, DATA_ALT)
        return f"{names[rx]}.{sz}", [imm, dst], "normal", None

    # ------------------------------------------------------------ MOVE
    if group in (1, 2, 3):
        sz = {1: "b", 3: "w", 2: "l"}[group]
        src_allowed = ALL - {AN} if sz == "b" else ALL
        src = decode_ea(r, mode, reg, sz, src_allowed)
        dmode = (op >> 6) & 7
        if dmode == 1:
            if sz == "b":
                raise DecodeError("movea.b")
            return f"movea.{sz}", [src, Operand("an", reg=rx)], "normal", None
        dst = decode_ea(r, dmode, rx, sz, DATA_ALT)
        return f"move.{sz}", [src, dst], "normal", None

    # ------------------------------------------------------------ group 4
    if group == 4:
        fixed = {0x4E70: ("reset", "normal"), 0x4E71: ("nop", "normal"),
                 0x4E73: ("rte", "return"), 0x4E75: ("rts", "return"),
                 0x4E76: ("trapv", "normal"), 0x4E77: ("rtr", "return"),
                 0x4AFC: ("illegal", "halt")}
        if op in fixed:
            n, f = fixed[op]
            return n, [], f, None
        if op == 0x4E72:
            return "stop", [Operand("imm", value=r.word(), size="w")], \
                "normal", None
        if (op & 0xFFF0) == 0x4E40:
            return "trap", [Operand("quick", value=op & 15)], "normal", None
        if (op & 0xFFF8) == 0x4E50:
            # The displacement is signed; GNU as rejects "#0xfff0".
            return "link", [Operand("an", reg=op & 7),
                            Operand("quick", value=_sx16(r.word()))], \
                "normal", None
        if (op & 0xFFF8) == 0x4E58:
            return "unlk", [Operand("an", reg=op & 7)], "normal", None
        if (op & 0xFFF8) == 0x4E60:
            return "move.l", [Operand("an", reg=op & 7), Operand("usp")], \
                "normal", None
        if (op & 0xFFF8) == 0x4E68:
            return "move.l", [Operand("usp"), Operand("an", reg=op & 7)], \
                "normal", None
        if (op & 0xFFC0) in (0x4E80, 0x4EC0):
            is_jsr = (op & 0xFFC0) == 0x4E80
            ea = decode_ea(r, mode, reg, "", CTRL)
            tgt = None
            if ea.kind in ("absw", "absl", "pcd"):
                tgt = ea.value & 0xFFFFFF
            if is_jsr:
                return "jsr", [ea], ("call" if tgt is not None else "icall"), tgt
            return "jmp", [ea], ("jump" if tgt is not None else "ijump"), tgt
        if (op & 0xF1C0) == 0x41C0:
            ea = decode_ea(r, mode, reg, "", CTRL)
            return "lea", [ea, Operand("an", reg=rx)], "normal", None
        if (op & 0xF1C0) == 0x4180:
            ea = decode_ea(r, mode, reg, "w", DATA)
            return "chk.w", [ea, Operand("dn", reg=rx)], "normal", None
        if (op & 0xFFC0) == 0x40C0:
            ea = decode_ea(r, mode, reg, "w", DATA_ALT)
            return "move.w", [Operand("sr"), ea], "normal", None
        if (op & 0xFFC0) == 0x44C0:
            ea = decode_ea(r, mode, reg, "w", DATA)
            return "move.w", [ea, Operand("ccr")], "normal", None
        if (op & 0xFFC0) == 0x46C0:
            ea = decode_ea(r, mode, reg, "w", DATA)
            return "move.w", [ea, Operand("sr")], "normal", None
        if (op & 0xF900) == 0x4000 and ((op >> 6) & 3) != 3:
            name = {0x4000: "negx", 0x4200: "clr", 0x4400: "neg",
                    0x4600: "not"}[op & 0xFF00]
            sz = SIZES[(op >> 6) & 3]
            ea = decode_ea(r, mode, reg, sz, DATA_ALT)
            return f"{name}.{sz}", [ea], "normal", None
        if (op & 0xFFC0) == 0x4800:
            ea = decode_ea(r, mode, reg, "b", DATA_ALT)
            return "nbcd", [ea], "normal", None
        if (op & 0xFFF8) == 0x4840:
            return "swap", [Operand("dn", reg=op & 7)], "normal", None
        if (op & 0xFFC0) == 0x4840:
            ea = decode_ea(r, mode, reg, "", CTRL)
            return "pea", [ea], "normal", None
        if (op & 0xFFB8) == 0x4880:
            sz = "l" if op & 0x40 else "w"
            return f"ext.{sz}", [Operand("dn", reg=op & 7)], "normal", None
        if (op & 0xFB80) == 0x4880:
            sz = "l" if op & 0x40 else "w"
            mask = r.word()
            if op & 0x0400:      # memory to registers
                ea = decode_ea(r, mode, reg, sz, CTRL | {POST})
                return f"movem.{sz}", [ea, _reglist(mask, False)], \
                    "normal", None
            ea = decode_ea(r, mode, reg, sz, CTRL_ALT | {PRE})
            return f"movem.{sz}", [_reglist(mask, ea.kind == "pre"), ea], \
                "normal", None
        if op & 0xFFC0 == 0x4AC0:
            ea = decode_ea(r, mode, reg, "b", DATA_ALT)
            return "tas", [ea], "normal", None
        if (op & 0xFF00) == 0x4A00:
            sz = SIZES[(op >> 6) & 3]
            ea = decode_ea(r, mode, reg, sz, DATA_ALT)
            return f"tst.{sz}", [ea], "normal", None
        raise DecodeError("invalid group 4")

    # ------------------------------------------------------------ group 5
    if group == 5:
        if ((op >> 6) & 3) == 3:
            cond = CONDS[(op >> 8) & 15]
            if mode == 1:
                base = r.pc
                tgt = (base + _sx16(r.word())) & 0xFFFFFF
                # dbt never loops; it still has a target operand.
                return f"db{cond}", [Operand("dn", reg=reg),
                                     Operand("target", value=tgt)], \
                    "cond", tgt
            ea = decode_ea(r, mode, reg, "b", DATA_ALT)
            return f"s{cond}", [ea], "normal", None
        sz = SIZES[(op >> 6) & 3]
        q = rx or 8
        allowed = ALT - {AN} if sz == "b" else ALT
        ea = decode_ea(r, mode, reg, sz, allowed)
        name = "subq" if op & 0x0100 else "addq"
        return f"{name}.{sz}", [Operand("quick", value=q), ea], "normal", None

    # ------------------------------------------------------------ group 6
    if group == 6:
        cond = (op >> 8) & 15
        d8 = op & 0xFF
        base = r.pc
        if d8 == 0:
            disp, sfx = _sx16(r.word()), "w"
        else:
            disp, sfx = _sx8(d8), "s"
        tgt = (base + disp) & 0xFFFFFF
        if tgt & 1:
            raise DecodeError("odd branch target")
        if cond == 0:
            return f"bra.{sfx}", [Operand("target", value=tgt)], "jump", tgt
        if cond == 1:
            return f"bsr.{sfx}", [Operand("target", value=tgt)], "call", tgt
        return f"b{CONDS[cond]}.{sfx}", [Operand("target", value=tgt)], \
            "cond", tgt

    # ------------------------------------------------------------ group 7
    if group == 7:
        if op & 0x0100:
            raise DecodeError("invalid moveq")
        return "moveq", [Operand("quick", value=_sx8(op & 0xFF)),
                         Operand("dn", reg=rx)], "normal", None

    # ------------------------------------------------------------ groups 8/C
    if group in (8, 12):
        opm = (op >> 6) & 7
        if opm in (3, 7):
            if group == 8:
                name = "divu.w" if opm == 3 else "divs.w"
            else:
                name = "mulu.w" if opm == 3 else "muls.w"
            ea = decode_ea(r, mode, reg, "w", DATA)
            return name, [ea, Operand("dn", reg=rx)], "normal", None
        if (op & 0x01F0) == 0x0100:
            name = "sbcd" if group == 8 else "abcd"
            if op & 8:
                return name, [Operand("pre", reg=reg),
                              Operand("pre", reg=rx)], "normal", None
            return name, [Operand("dn", reg=reg), Operand("dn", reg=rx)], \
                "normal", None
        if group == 12 and opm in (5, 6) and mode in (0, 1):
            if opm == 5 and mode == 0:
                return "exg", [Operand("dn", reg=rx), Operand("dn", reg=reg)], \
                    "normal", None
            if opm == 5 and mode == 1:
                return "exg", [Operand("an", reg=rx), Operand("an", reg=reg)], \
                    "normal", None
            if opm == 6 and mode == 1:
                return "exg", [Operand("dn", reg=rx), Operand("an", reg=reg)], \
                    "normal", None
            raise DecodeError("invalid exg")
        name = "or" if group == 8 else "and"
        sz = SIZES[opm & 3]
        if opm < 4:
            ea = decode_ea(r, mode, reg, sz, DATA)
            return f"{name}.{sz}", [ea, Operand("dn", reg=rx)], "normal", None
        ea = decode_ea(r, mode, reg, sz, MEM_ALT)
        return f"{name}.{sz}", [Operand("dn", reg=rx), ea], "normal", None

    # ------------------------------------------------------------ groups 9/D
    if group in (9, 13):
        base = "sub" if group == 9 else "add"
        opm = (op >> 6) & 7
        if opm in (3, 7):
            sz = "w" if opm == 3 else "l"
            ea = decode_ea(r, mode, reg, sz, ALL)
            return f"{base}a.{sz}", [ea, Operand("an", reg=rx)], "normal", None
        sz = SIZES[opm & 3]
        if opm >= 4 and mode in (0, 1):
            if mode == 1:
                return f"{base}x.{sz}", [Operand("pre", reg=reg),
                                         Operand("pre", reg=rx)], "normal", None
            return f"{base}x.{sz}", [Operand("dn", reg=reg),
                                     Operand("dn", reg=rx)], "normal", None
        if opm < 4:
            allowed = ALL - {AN} if sz == "b" else ALL
            ea = decode_ea(r, mode, reg, sz, allowed)
            return f"{base}.{sz}", [ea, Operand("dn", reg=rx)], "normal", None
        ea = decode_ea(r, mode, reg, sz, MEM_ALT)
        return f"{base}.{sz}", [Operand("dn", reg=rx), ea], "normal", None

    # ------------------------------------------------------------ group B
    if group == 11:
        opm = (op >> 6) & 7
        if opm in (3, 7):
            sz = "w" if opm == 3 else "l"
            ea = decode_ea(r, mode, reg, sz, ALL)
            return f"cmpa.{sz}", [ea, Operand("an", reg=rx)], "normal", None
        sz = SIZES[opm & 3]
        if opm < 4:
            allowed = ALL - {AN} if sz == "b" else ALL
            ea = decode_ea(r, mode, reg, sz, allowed)
            return f"cmp.{sz}", [ea, Operand("dn", reg=rx)], "normal", None
        if mode == 1:
            return f"cmpm.{sz}", [Operand("post", reg=reg),
                                  Operand("post", reg=rx)], "normal", None
        ea = decode_ea(r, mode, reg, sz, DATA_ALT)
        return f"eor.{sz}", [Operand("dn", reg=rx), ea], "normal", None

    # ------------------------------------------------------------ group E
    if group == 14:
        kinds = ("as", "ls", "rox", "ro")
        d = "l" if op & 0x0100 else "r"
        if ((op >> 6) & 3) == 3:
            t = (op >> 9) & 7
            if t > 3:
                raise DecodeError("invalid memory shift")
            ea = decode_ea(r, mode, reg, "w", MEM_ALT)
            return f"{kinds[t]}{d}.w", [ea], "normal", None
        sz = SIZES[(op >> 6) & 3]
        t = (op >> 3) & 3
        if op & 0x20:
            src = Operand("dn", reg=rx)
        else:
            src = Operand("quick", value=rx or 8)
        return f"{kinds[t]}{d}.{sz}", [src, Operand("dn", reg=op & 7)], \
            "normal", None

    raise DecodeError(f"line {group:X} opcode")


# ---------------------------------------------------------------------------
# Rendering (GNU as, --register-prefix-optional)
# ---------------------------------------------------------------------------

def _hex(v: int) -> str:
    if v < 0:
        return f"-0x{-v:x}"
    return f"0x{v:x}" if v > 9 else str(v)


def reglist_text(mask: int) -> str:
    names = [f"d{i}" for i in range(8)] + [f"a{i}" for i in range(8)]
    parts = []
    i = 0
    while i < 16:
        if mask & (1 << i):
            j = i
            while j + 1 < 16 and (mask & (1 << (j + 1))) and (j + 1) // 8 == i // 8:
                j += 1
            parts.append(names[i] if i == j else f"{names[i]}-{names[j]}")
            i = j + 1
        else:
            i += 1
    return "/".join(parts)


def render_operand(o: Operand, sym=None) -> str:
    """sym(addr, kind) -> str|None lets the caller supply symbolic names."""
    def name_for(addr, kind):
        if sym:
            s = sym(addr, kind)
            if s:
                return s
        return None

    k = o.kind
    if k == "dn":
        return f"d{o.reg}"
    if k == "an":
        return "sp" if o.reg == 7 else f"a{o.reg}"
    areg = "sp" if o.reg == 7 else f"a{o.reg}"
    if k == "ind":
        return f"({areg})"
    if k == "post":
        return f"({areg})+"
    if k == "pre":
        return f"-({areg})"
    if k == "d16":
        # "(0.w,An)" stops GNU as shrinking an explicit zero displacement
        # to "(An)", which would change the encoding.
        if o.value == 0:
            return f"(0.w,{areg})"
        return f"({_hex(o.value)},{areg})"
    if k == "idx":
        return f"({_hex(o.value)},{areg},{o.xreg}.{o.xsize})"
    if k == "absw":
        s = name_for(o.value, "absw")
        return f"({s or '0x%x' % o.value}).w"
    if k == "absl":
        s = name_for(o.value, "absl")
        return f"({s or '0x%x' % o.value}).l"
    if k == "pcd":
        s = name_for(o.value, "pc")
        return f"({s or '0x%x' % o.value},pc)"
    if k == "pcidx":
        s = name_for(o.value, "pc")
        return f"({s or '0x%x' % o.value},pc,{o.xreg}.{o.xsize})"
    if k == "imm":
        s = name_for(o.value, "imm" if o.size == "l" else "imm_small")
        return f"#{s or _hex(o.value)}"
    if k == "quick":
        return f"#{o.value}"
    if k == "target":
        s = name_for(o.value, "target")
        return s or f"0x{o.value:x}"
    if k == "reglist":
        return reglist_text(o.value)
    if k in ("sr", "ccr", "usp"):
        return k
    raise ValueError(k)


def render(ins: Instruction, sym=None) -> str:
    if not ins.operands:
        return ins.mnemonic
    return f"{ins.mnemonic} " + ",".join(render_operand(o, sym)
                                         for o in ins.operands)
