"""Decoder tests that need no ROM.

1. Hand-written encodings with known meanings.
2. Round trip: assemble a varied instruction list with GNU as, decode the
   bytes, render, assemble the rendering again; both binaries must match.
"""

import subprocess

import pytest

import m68k


def dec(hexstr, addr=0):
    data = bytes.fromhex(hexstr)
    return m68k.decode(data, addr)


@pytest.mark.parametrize("hexstr,text,length,flow", [
    ("4e75", "rts", 2, "return"),
    ("4e73", "rte", 2, "return"),
    ("7000", "moveq #0,d0", 2, "normal"),
    ("70ff", "moveq #-1,d0", 2, "normal"),
    ("3038f300", "move.w (0xfffff300).w,d0", 4, "normal"),
    ("4eb900009486", "jsr (0x9486).l", 6, "call"),
    ("4e90", "jsr (a0)", 2, "icall"),
    ("6066", "bra.s 0x68", 2, "jump"),
    ("66000010", "bne.w 0x12", 4, "cond"),
    ("51c9fff8", "dbf d1,0xfffffa", 4, "cond"),  # target 2-8
    ("48e7fffe", "movem.l d0-d7/a0-a6,-(sp)", 4, "normal"),
    ("4cdf7fff", "movem.l (sp)+,d0-d7/a0-a6", 4, "normal"),
    ("46fc2700", "move.w #0x2700,sr", 4, "normal"),
    ("303b000e", "move.w (0x10,pc,d0.w),d0", 4, "normal"),  # 2+$0E
    ("3028 0000".replace(" ", ""), "move.w (0.w,a0),d0", 4, "normal"),
    ("4afc", "illegal", 2, "halt"),
])
def test_known_encodings(hexstr, text, length, flow):
    ins = dec(hexstr)
    assert m68k.render(ins) == text
    assert ins.length == length
    assert ins.flow == flow


@pytest.mark.parametrize("hexstr", [
    "ffff",        # line F
    "a000",        # line A
    "4e7a0801",    # movec (68010+)
    "303b0100",    # index ext with bit 8 set (68020 full format)
    "0ec0",        # group 0, rx=7 (moves, 68010)
    "6001",        # odd branch target
])
def test_rejects_non_68000(hexstr):
    with pytest.raises(m68k.DecodeError):
        dec(hexstr + "0000000000")


ROUNDTRIP = """
 ori.b #0x12,d0
 andi.w #0xff00,(a1)
 subi.l #0x10000,(4,a2)
 addi.b #1,(a3)+
 eori.w #1,-(a4)
 cmpi.l #0x12345678,(0x10,a5,d3.w)
 btst #3,d1
 bset #7,(0x1234).w
 bclr d2,(a0)
 bchg d0,(0xff0000).l
 movep.w (2,a0),d1
 movep.l d2,(4,a1)
 move.b (a0)+,(a1)+
 move.w (8,pc,d0.w),d1
 move.l #0x40000080,(a4)
 movea.w (0xfffff28e).w,a1
 movea.l d0,a6
 move.w sr,-(sp)
 move.w d0,ccr
 move.w #0x2700,sr
 move.l a0,usp
 move.l usp,a1
 negx.l d0
 clr.w (0x22,a0)
 neg.b d1
 not.l (a2)
 nbcd d0
 swap d3
 pea (0x20,a0)
 ext.w d0
 ext.l d1
 movem.l d0-d7/a0-a6,-(sp)
 movem.w (a0)+,d0-d3/a5
 tst.b (3,a0)
 tas (a1)
 trap #5
 link a6,#-16
 unlk a6
 nop
 stop #0x2000
 trapv
 rtr
 lea (0x29c,pc),a5
 chk.w (a0),d1
 addq.w #8,d0
 subq.l #1,(a0)
 st d0
 sne (0x10,a0)
 divu.w #10,d0
 divs.w d1,d2
 sbcd d0,d1
 sbcd -(a0),-(a1)
 or.w (a0),d0
 or.l d1,(a2)+
 sub.w d1,d2
 suba.l #4,a0
 subx.l d0,d1
 subx.b -(a1),-(a2)
 cmp.b (a0),d0
 cmpa.w d1,a2
 cmpm.w (a0)+,(a1)+
 eor.l d3,(a4)
 mulu.w d0,d1
 muls.w (2,a0),d2
 abcd d0,d1
 exg d0,d1
 exg a0,a1
 exg d2,a3
 and.b #0xf,d0
 and.w d1,(a1)
 add.l (a0)+,d0
 adda.w (a1),a2
 addx.w d0,d1
 asl.w #1,d0
 asr.l d1,d2
 lsl.b #4,d3
 lsr.w #8,d4
 roxl.l #2,d5
 roxr.w d6,d7
 rol.b #1,d0
 ror.l #3,d1
 asl.w (a0)
 lsr.w (0x10,a1)
 roxl.w (0x1000).w
 ror.w (a2)+
 move.w (0.w,a0),d0
"""


def _assemble(gas, objcopy, src, tmp_path, name):
    s = tmp_path / f"{name}.s"
    o = tmp_path / f"{name}.o"
    b = tmp_path / f"{name}.bin"
    s.write_text(" .text\n" + src + "\n")
    r = subprocess.run([gas, "-m68000", "--register-prefix-optional",
                        "-o", str(o), str(s)], capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    subprocess.run([objcopy, "-O", "binary", "-j", ".text", str(o), str(b)],
                   check=True)
    return b.read_bytes()


def _pc_relative_resolver(value, kind):
    # render() prints PC-relative operands as absolute targets for people;
    # gas needs a same-section expression to compute the displacement.
    if kind in ("target", "pc"):
        return f"start+0x{value:x}"
    return None


def test_roundtrip_through_gas(gas, objcopy, tmp_path):
    original = _assemble(gas, objcopy, ROUNDTRIP, tmp_path, "a")
    lines = ["start:"]
    pc = 0
    while pc < len(original):
        ins = m68k.decode(original, pc)
        lines.append(" " + m68k.render(ins, _pc_relative_resolver))
        pc = ins.end
    again = _assemble(gas, objcopy, "\n".join(lines), tmp_path, "b")
    assert again == original
    assert len(lines) - 1 == len([l for l in ROUNDTRIP.splitlines()
                                  if l.strip()])


def test_reglist_text():
    assert m68k.reglist_text(0xFFFF) == "d0-d7/a0-a7"
    assert m68k.reglist_text(0x0101) == "d0/a0"
    assert m68k.reglist_text(0x00E0) == "d5-d7"
