"""Palettes.

Mega Drive colours are 9-bit: word 0000 BBB0 GGG0 RRR0. Castle of Illusion
stores most palettes in a sparse "indexed" form read by `LoadPalette`
($00CF3E, into PaletteBuffer $FFF780) and `LoadPaletteTarget` ($00CF44,
into $FFF800). Each word carries one colour plus its destination in the
bits colours do not use:

    bits 15-12  index within the line (0-15)
    bit 8       +32
    bit 4       +16
    bit 0       last entry of the list
    colour      word & $0EEE

Verified by executing the ROM routine (tests/regression/test_compression.py).
"""

from __future__ import annotations


def decode_sparse(data: bytes, offset: int) -> tuple[dict[int, int], int]:
    """Return ({cram index 0-63: colour word}, bytes consumed)."""
    out: dict[int, int] = {}
    p = offset
    while True:
        w = data[p] << 8 | data[p + 1]
        p += 2
        idx = (w >> 12) | (w & 0x10) | (w & 0x100) >> 3
        out[idx] = w & 0x0EEE
        if w & 1:
            return out, p - offset


def md_to_rgb(c: int) -> tuple[int, int, int]:
    """9-bit colour to 8-bit RGB using the linear 0..252 scale (36 per
    step). Real hardware is non-linear; see docs/assets.md."""
    r, g, b = (c >> 1) & 7, (c >> 5) & 7, (c >> 9) & 7
    return r * 36, g * 36, b * 36


def grey_line() -> list[tuple[int, int, int]]:
    """Fallback for tiles whose palette is not yet known: index -> grey."""
    return [(i * 17, i * 17, i * 17) for i in range(16)]
