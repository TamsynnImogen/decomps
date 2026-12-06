"""Extent of sprite animation tables (format: tools/assets/sprites.py).

anim_table_ranges(rom, table) -> list of (lo, hi, what) byte ranges used by
the table: the word offsets, every animation's frame list, and every frame
mapping reached from it. Raises ValueError when the bytes do not parse as
an animation table (odd or out-of-range offsets, implausible counts), so
callers can use it as a validity check.
"""


def _u16(b, a):
    return b[a] << 8 | b[a + 1]


def anim_table_ranges(rom, table, max_anims=128):
    # Offsets are not sorted: the index ends at the lowest offset.
    first, i = 0x10000, 0
    while 2 * i < first:
        off = _u16(rom, table + 2 * i)
        if off == 0 or off & 1:
            raise ValueError("bad offset")
        first = min(first, off)
        i += 1
        if i > max_anims:
            raise ValueError("too many animations")
    n_anims = first // 2
    out = [(table, table + first, "anim_index")]
    maps = set()
    for i in range(n_anims):
        off = _u16(rom, table + 2 * i)
        if off & 1 or off < first or table + off >= len(rom) or off > 0x4000:
            raise ValueError(f"bad offset {i}")
        a = table + off
        # Frame count: BuildObjectSprites ($001ADA-$001AE4) advances +$0B
        # and resets it to 0 when it reaches this byte, so frames 0..n-1;
        # n = 0 also resets every time: one static frame.
        n = max(rom[a], 1)
        if n > 64:
            raise ValueError("bad frame count")
        base = a + 2
        out.append((a, base + 2 * n, "animation"))
        for f in range(n):
            w = _u16(rom, base + 2 * f)
            m = base + ((w - 2) & 0x7FFF)
            if m >= len(rom):
                raise ValueError("mapping outside ROM")
            maps.add(m)
    for m in maps:
        n = rom[m]
        if n & 0x80:
            out.append((m, m + 6, "mapping"))
        else:
            if n > 40:
                raise ValueError("too many pieces")
            out.append((m, m + 6 + 5 * (n + 1), "mapping"))
    return out
