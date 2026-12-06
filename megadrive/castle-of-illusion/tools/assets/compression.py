"""Decompressors for the two compression formats Castle of Illusion uses.

The formats are the ones the Mega Drive community calls *Nemesis* (tile
art) and *Enigma* (tilemaps). These implementations are written from the
game's own routines and checked against them by executing the ROM code on
an emulated 68000 (tests/regression/test_compression.py):

* Nemesis: `NemesisDecToVDP` $07FBAE / `NemesisDecToRAM` $07FBC0
* Enigma:  `EnigmaDec` $07FCEE

Stdlib only. Both functions take the whole ROM (or any bytes) and an
offset, and return (output bytes, number of input bytes consumed).
"""

from __future__ import annotations


class _Bits:
    """MSB-first bit reader."""

    def __init__(self, data: bytes, pos: int):
        self.data, self.pos, self.bit = data, pos, 0

    def read(self, n: int) -> int:
        v = 0
        for _ in range(n):
            byte = self.data[self.pos]
            v = v << 1 | (byte >> (7 - self.bit)) & 1
            self.bit += 1
            if self.bit == 8:
                self.bit, self.pos = 0, self.pos + 1
        return v

    def peek(self, n: int) -> int:
        save = self.pos, self.bit
        v = self.read(n)
        self.pos, self.bit = save
        return v


# --------------------------------------------------------------- Nemesis

def nemesis_decompress(data: bytes, offset: int = 0) -> tuple[bytes, int]:
    """Return (tiles, header+table+stream length rounded as consumed)."""
    p = offset
    header = data[p] << 8 | data[p + 1]
    p += 2
    xor_mode = bool(header & 0x8000)
    rows = (header & 0x7FFF) * 8

    # Code table: (code length, code) -> (nibble, repeat count)
    codes: dict[tuple[int, int], tuple[int, int]] = {}
    nibble = 0
    b = data[p]
    p += 1
    while b != 0xFF:
        if b & 0x80:
            nibble = b & 0x0F
            b = data[p]
            p += 1
            continue
        length = b & 0x0F
        run = (b & 0x70) >> 4
        code = data[p]
        p += 1
        codes[(length, code)] = (nibble, run)
        b = data[p]
        p += 1

    bits = _Bits(data, p)
    out = bytearray()
    row = prev = 0
    nibbles_in_row = 0

    def emit(n):
        nonlocal row, nibbles_in_row, prev
        row = (row << 4 | n) & 0xFFFFFFFF
        nibbles_in_row += 1
        if nibbles_in_row == 8:
            value = row ^ prev if xor_mode else row
            prev = value
            out.extend(value.to_bytes(4, "big"))
            row = nibbles_in_row = 0

    while len(out) < rows * 4:
        if bits.peek(6) == 0x3F:                 # inline: 3-bit count, nibble
            bits.read(6)
            run = bits.read(3)
            n = bits.read(4)
        else:
            for length in range(1, 9):
                key = (length, bits.peek(length))
                if key in codes:
                    bits.read(length)
                    n, run = codes[key]
                    break
            else:
                raise ValueError(f"Nemesis: no code at {bits.pos:#x}")
        for _ in range(run + 1):
            emit(n)
            if len(out) >= rows * 4:
                break
    used = bits.pos + (1 if bits.bit else 0) - offset
    return bytes(out), used


# --------------------------------------------------------------- Enigma

def enigma_decompress(data: bytes, offset: int = 0, base: int = 0) -> tuple[bytes, int]:
    """Return (big-endian words, bytes consumed as the ROM routine's a0)."""
    p = offset
    index_bits = data[p]
    if index_bits & 0x80:
        index_bits -= 0x100                      # ext.w, as the original
    flags = data[p + 1] & 0x1F
    inc = ((data[p + 2] << 8 | data[p + 3]) + base) & 0xFFFF
    common = ((data[p + 4] << 8 | data[p + 5]) + base) & 0xFFFF
    bits = _Bits(data, p + 6)
    out: list[int] = []
    mask = (1 << index_bits) - 1 if 0 < index_bits <= 16 else None

    def inline():
        d3 = base & 0xFFFF
        if flags & 0x10 and bits.read(1):
            d3 |= 0x8000
        if flags & 0x08 and bits.read(1):
            d3 = (d3 + 0x4000) & 0xFFFF
        if flags & 0x04 and bits.read(1):
            d3 = (d3 + 0x2000) & 0xFFFF
        if flags & 0x02 and bits.read(1):
            d3 |= 0x1000
        if flags & 0x01 and bits.read(1):
            d3 |= 0x0800
        if mask is None:
            raise ValueError("Enigma: unsupported index width")
        return (bits.read(index_bits) + d3) & 0xFFFF

    while True:
        if bits.peek(1) == 0:                    # 6-bit command: 0x + count
            op = bits.read(2)
        else:
            op = bits.read(3)
        count = bits.read(4)
        if op == 0:                              # 00: incrementing value
            for _ in range(count + 1):
                out.append(inc)
                inc = (inc + 1) & 0xFFFF
        elif op == 1:                            # 01: common value
            out.extend([common] * (count + 1))
        elif op == 4:
            v = inline()
            out.extend([v] * (count + 1))
        elif op == 5:
            v = inline()
            for _ in range(count + 1):
                out.append(v)
                v = (v + 1) & 0xFFFF
        elif op == 6:
            v = inline()
            for _ in range(count + 1):
                out.append(v)
                v = (v - 1) & 0xFFFF
        else:
            if count == 0xF:
                break
            for _ in range(count + 1):
                out.append(inline())

    # End position as the ROM leaves a0 (word aligned past the last byte read).
    end = bits.pos + (1 if bits.bit else 0)
    end += end & 1
    return b"".join(v.to_bytes(2, "big") for v in out), end - offset
