"""Reference model of $00CE3C (PlayerInput): JoyHeld/JoyPressed -> $FFF310.

Transcribed instruction by instruction, including the original's slips
(on the swap paths some `bclr` clear the held bit, #8/#10, where the
pressed bit #0/#2 would be expected). Verified against the ROM routine on
an emulated 68000 (tests/regression/test_routines.py).

Input word: high byte JoyHeld, low byte JoyPressed (layout SACBRLDU).
"""

M16 = 0xFFFF
CONFIG_TABLE = bytes([0x01, 0x03, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x02, 0x00])
SECOND_TABLE = bytes([0x01, 0x03, 0x02])


def _rol(v, n):
    n &= 15
    return ((v << n) | (v >> (16 - n))) & M16 if n else v


def _ror(v, n):
    return _rol(v, 16 - n)


def _cond(d1, src_bit, d0, set_bit, clr_bit):
    if d0 >> src_bit & 1:
        return d1 | (1 << set_bit)
    return d1 & ~(1 << clr_bit) & M16


def player_input(joy: int, swap_flags: int, f40a: int, config: int) -> int:
    d0 = joy & M16
    d1 = d0
    if swap_flags & 1:                         # swap Up/Down
        d1 = _cond(d1, 0, d0, 1, 1)
        d1 = _cond(d1, 1, d0, 0, 8)            # original clears #8, not #0
        d1 = _cond(d1, 8, d0, 9, 9)
        d1 = _cond(d1, 9, d0, 8, 8)
    if swap_flags & 2:                         # swap Left/Right
        d1 = _cond(d1, 2, d0, 3, 3)
        d1 = _cond(d1, 3, d0, 2, 10)           # original clears #10, not #2
        d1 = _cond(d1, 10, d0, 11, 11)
        d1 = _cond(d1, 11, d0, 10, 10)
    if f40a & 0xFF:
        return d1
    d2, d3, d4 = d1 & 0x1010, d1 & 0x2020, d1 & 0x4040   # B, C, A
    d1 &= 0x8F8F
    off = (config & 0xFF) * 3

    def sub(tbl, i):
        nonlocal d2, d3, d4
        d4 = _rol(d4, tbl[i])
        d2 = _rol(d2, tbl[i + 1])
        d3 = _rol(d3, tbl[i + 2])
        return (d2 | d3 | d4) & 0x8080

    d6 = sub(_config_bytes(off), 0)
    if d6:
        d1 |= _ror(d6, 3)
    d6 = sub(SECOND_TABLE, 0)
    d1 |= _ror(d6, 2)
    return d1 & M16


def _config_bytes(off):
    # lea (dat_00CF30,pc,d5.w): reads past the table for config >= 3, into
    # dat_00CF3A and the following code; only 0..2 occur in practice.
    rom_tail = CONFIG_TABLE + SECOND_TABLE + bytes([0x00])
    return rom_tail[off:off + 3]


def describe(config: int):
    """Which physical button drives action bits 4 and 5, for docs."""
    names = {0x40: "A", 0x10: "B", 0x20: "C"}
    out = {}
    for mask, name in names.items():
        r = player_input(mask << 8 | mask, 0, 0, config)
        out[name] = [b for b in (4, 5) if r >> b & 1 and r >> (b + 8) & 1] or \
            [b for b in (4, 5) if r >> b & 1]
    return out
