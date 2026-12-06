"""Z80 instruction decoder (documented instruction set + flagged
undocumented forms).

    decode(data, pc) -> Z80Insn(addr, length, text, flow, target, undocumented)

Output syntax is the one GNU z80asm (Bas Wijnen) accepts, so the decoder
is verified by a decode -> assemble round trip over every opcode
(tests/unit/test_z80_decoder.py). Built on the usual x/y/z/p/q split of
the opcode byte.
"""

from __future__ import annotations

from dataclasses import dataclass

R = ["b", "c", "d", "e", "h", "l", "(hl)", "a"]
RP = ["bc", "de", "hl", "sp"]
RP2 = ["bc", "de", "hl", "af"]
CC = ["nz", "z", "nc", "c", "po", "pe", "p", "m"]
ALU = ["add a,", "adc a,", "sub ", "sbc a,", "and ", "xor ", "or ", "cp "]
ROT = ["rlc", "rrc", "rl", "rr", "sla", "sra", "sli", "srl"]   # sli = undocumented "sll"
IM = ["0", "0", "1", "2", "0", "0", "1", "2"]
BLI = {(4, 0): "ldi", (4, 1): "cpi", (4, 2): "ini", (4, 3): "outi",
       (5, 0): "ldd", (5, 1): "cpd", (5, 2): "ind", (5, 3): "outd",
       (6, 0): "ldir", (6, 1): "cpir", (6, 2): "inir", (6, 3): "otir",
       (7, 0): "lddr", (7, 1): "cpdr", (7, 2): "indr", (7, 3): "otdr"}


@dataclass
class Z80Insn:
    """`undocumented` covers undocumented opcodes and alias encodings an
    assembler would not reproduce; emit those as `db` bytes."""

    addr: int
    length: int
    text: str
    flow: str = "normal"          # normal, jump, cond, call, ccall, return, cret, ijump, halt
    target: int | None = None
    undocumented: bool = False


def _h(v, digits=2):
    return f"0x{v:0{digits}x}"


def decode(data: bytes, pc: int, base: int = 0) -> Z80Insn:
    """Decode at data[pc - base]."""
    pos = pc - base
    start = pos

    def byte():
        nonlocal pos
        b = data[pos]
        pos += 1
        return b

    def word():
        lo = byte()
        return lo | byte() << 8

    def sdisp():
        d = byte()
        return d - 256 if d & 0x80 else d

    undoc = False
    flow, target = "normal", None
    op = byte()
    index = None                    # "ix" / "iy" after DD / FD
    if op in (0xDD, 0xFD):
        index = "ix" if op == 0xDD else "iy"
        op = byte()
        if op in (0xDD, 0xFD, 0xED):
            # prefix with no effect: treat the DD/FD byte as a lone (no-op) prefix
            return Z80Insn(pc, 1, f"db {_h(data[start])}", undocumented=True)

    def hl_reg():
        return index or "hl"

    disp = None

    def mem_hl():
        nonlocal disp
        if index is None:
            return "(hl)"
        if disp is None:
            disp = sdisp()
        sign = "+" if disp >= 0 else "-"
        return f"({index}{sign}{abs(disp)})"

    def reg8(i, allow_index_halves=True):
        nonlocal undoc
        if i == 6:
            return mem_hl()
        if index and i in (4, 5) and allow_index_halves:
            undoc = True
            return index + ("h" if i == 4 else "l")
        return R[i]

    # ---------------------------------------------------------- CB
    if op == 0xCB:
        if index:
            disp = sdisp()
            op2 = byte()
        else:
            op2 = byte()
        x, y, z = op2 >> 6, op2 >> 3 & 7, op2 & 7
        if index:
            m = mem_hl()
            if z != 6:
                undoc = True              # result also copied to a register
            if x == 0:
                t = f"{ROT[y]} {m}"
            elif x == 1:
                t = f"bit {y},{m}"          # z != 6: alias of the z = 6 form
            elif x == 2:
                t = f"res {y},{m}"
            else:
                t = f"set {y},{m}"
            if z != 6 and x != 1:
                t += f",{R[z]}"
        else:
            r = R[z]
            if x == 0:
                if y == 6:
                    undoc = True
                t = f"{ROT[y]} {r}"
            elif x == 1:
                t = f"bit {y},{r}"
            elif x == 2:
                t = f"res {y},{r}"
            else:
                t = f"set {y},{r}"
        if index is None and y == 6 and x == 0:
            undoc = True
        return Z80Insn(pc, pos - start, t, undocumented=undoc)

    # ---------------------------------------------------------- ED
    if op == 0xED and index is None:
        op2 = byte()
        x, y, z = op2 >> 6, op2 >> 3 & 7, op2 & 7
        p, q = y >> 1, y & 1
        if x == 1:
            if z == 0:
                t = "in f,(c)" if y == 6 else f"in {R[y]},(c)"
                undoc = y == 6
            elif z == 1:
                t = "out (c),0" if y == 6 else f"out (c),{R[y]}"
                undoc = y == 6
            elif z == 2:
                t = f"{'sbc' if q == 0 else 'adc'} hl,{RP[p]}"
            elif z == 3:
                nn = word()
                t = f"ld ({_h(nn, 4)}),{RP[p]}" if q == 0 else f"ld {RP[p]},({_h(nn, 4)})"
                undoc = p == 2                # ED 63/6B: long alias of 22/2A
            elif z == 4:
                t, undoc = "neg", y != 0
            elif z == 5:
                if y == 1:
                    t, flow = "reti", "return"
                else:
                    t, flow, undoc = "retn", "return", y != 0
            elif z == 6:
                t, undoc = f"im {IM[y]}", y not in (0, 2, 3)
            else:
                names = ["ld i,a", "ld r,a", "ld a,i", "ld a,r", "rrd", "rld", None, None]
                t = names[y]
                if t is None:
                    return Z80Insn(pc, 2, f"db {_h(0xED)},{_h(op2)}", undocumented=True)
            return Z80Insn(pc, pos - start, t, flow, undocumented=undoc)
        if x == 2 and (y, z) in BLI:
            return Z80Insn(pc, 2, BLI[(y, z)])
        return Z80Insn(pc, 2, f"db {_h(0xED)},{_h(op2)}", undocumented=True)

    # ---------------------------------------------------------- unprefixed (or DD/FD)
    x, y, z = op >> 6, op >> 3 & 7, op & 7
    p, q = y >> 1, y & 1
    t = None
    uses_index = False

    if x == 0:
        if z == 0:
            if y == 0:
                t = "nop"
            elif y == 1:
                t = "ex af,af'"
            elif y == 2:
                d = sdisp()
                target = (pc + (pos - start) + d) & 0xFFFF
                t, flow = f"djnz {_h(target, 4)}", "cond"
            elif y == 3:
                d = sdisp()
                target = (pc + (pos - start) + d) & 0xFFFF
                t, flow = f"jr {_h(target, 4)}", "jump"
            else:
                d = sdisp()
                target = (pc + (pos - start) + d) & 0xFFFF
                t, flow = f"jr {CC[y - 4]},{_h(target, 4)}", "cond"
        elif z == 1:
            if q == 0:
                nn = word()
                reg = hl_reg() if p == 2 else RP[p]
                uses_index = p == 2
                t = f"ld {reg},{_h(nn, 4)}"
            else:
                reg = hl_reg() if p == 2 else RP[p]
                uses_index = p == 2
                t = f"add {hl_reg()},{reg}"
                uses_index = True
        elif z == 2:
            if p == 0:
                t = "ld (bc),a" if q == 0 else "ld a,(bc)"
            elif p == 1:
                t = "ld (de),a" if q == 0 else "ld a,(de)"
            elif p == 2:
                nn = word()
                t = f"ld ({_h(nn, 4)}),{hl_reg()}" if q == 0 else f"ld {hl_reg()},({_h(nn, 4)})"
                uses_index = True
            else:
                nn = word()
                t = f"ld ({_h(nn, 4)}),a" if q == 0 else f"ld a,({_h(nn, 4)})"
        elif z == 3:
            reg = hl_reg() if p == 2 else RP[p]
            uses_index = p == 2
            t = f"{'inc' if q == 0 else 'dec'} {reg}"
        elif z in (4, 5):
            r = reg8(y)
            uses_index = y in (4, 5, 6)
            t = f"{'inc' if z == 4 else 'dec'} {r}"
        elif z == 6:
            r = reg8(y)                      # displacement comes before n
            uses_index = y in (4, 5, 6)
            n = byte()
            t = f"ld {r},{_h(n)}"
        else:
            t = ["rlca", "rrca", "rla", "rra", "daa", "cpl", "scf", "ccf"][y]
    elif x == 1:
        if z == 6 and y == 6:
            t, flow = "halt", "halt"
        else:
            if index and (y == 6 or z == 6):
                # ld r,(ix+d) / ld (ix+d),r: the other operand is never ixh/ixl
                dst = reg8(y, allow_index_halves=False)
                src = reg8(z, allow_index_halves=False)
            else:
                dst, src = reg8(y), reg8(z)
            uses_index = y in (4, 5, 6) or z in (4, 5, 6)
            t = f"ld {dst},{src}"
    elif x == 2:
        r = reg8(z)
        uses_index = z in (4, 5, 6)
        t = f"{ALU[y]}{r}"
    else:
        if z == 0:
            t, flow = f"ret {CC[y]}", "cret"
        elif z == 1:
            if q == 0:
                reg = hl_reg() if p == 2 else RP2[p]
                uses_index = p == 2
                t = f"pop {reg}"
            else:
                if p == 0:
                    t, flow = "ret", "return"
                elif p == 1:
                    t = "exx"
                elif p == 2:
                    t, flow = f"jp ({hl_reg()})", "ijump"
                    uses_index = True
                else:
                    t = f"ld sp,{hl_reg()}"
                    uses_index = True
        elif z == 2:
            target = word()
            t, flow = f"jp {CC[y]},{_h(target, 4)}", "cond"
        elif z == 3:
            if y == 0:
                target = word()
                t, flow = f"jp {_h(target, 4)}", "jump"
            elif y == 2:
                t = f"out ({_h(byte())}),a"
            elif y == 3:
                t = f"in a,({_h(byte())})"
            elif y == 4:
                t = f"ex (sp),{hl_reg()}"
                uses_index = True
            elif y == 5:
                t = "ex de,hl"
            elif y == 6:
                t = "di"
            elif y == 7:
                t = "ei"
        elif z == 4:
            target = word()
            t, flow = f"call {CC[y]},{_h(target, 4)}", "ccall"
        elif z == 5:
            if q == 0:
                reg = hl_reg() if p == 2 else RP2[p]
                uses_index = p == 2
                t = f"push {reg}"
            elif p == 0:
                target = word()
                t, flow = f"call {_h(target, 4)}", "call"
        elif z == 6:
            t = f"{ALU[y]}{_h(byte())}"
        else:
            target = y * 8
            t, flow = f"rst {_h(target)}", "call"

    if index and not uses_index:
        # DD/FD in front of an instruction that does not use HL: the prefix
        # is ignored by the CPU. Emit it as a byte so the round trip holds.
        return Z80Insn(pc, 1, f"db {_h(data[start])}", undocumented=True)
    return Z80Insn(pc, pos - start, t, flow, target, undoc)
