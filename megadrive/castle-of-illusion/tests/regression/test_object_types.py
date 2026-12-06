"""Object type table and scene scripts (docs/objects.md)."""

NULL_HANDLER = 0x001F68          # bare rts
TYPE_TABLE_W, TYPE_TABLE_L = 0x001D40, 0x001ED0
SCENE_SCRIPTS = 0x068620


def _u16(d, a):
    return d[a] << 8 | d[a + 1]


def _u32(d, a):
    return _u16(d, a) << 16 | _u16(d, a + 2)


def _handler(d, t):
    return _u16(d, TYPE_TABLE_W + 2 * t) if t < 0xC8 else _u32(d, TYPE_TABLE_L + 4 * (t - 0xC8))


def test_null_type_ids(rom):
    d = rom.data
    assert d[NULL_HANDLER:NULL_HANDLER + 2] == b"\x4e\x75"
    nulls = [t for t in range(1, 0x100) if _handler(d, t) == NULL_HANDLER]
    expected = [0x31, 0x4B, 0x66, 0x67, 0x68, 0x69, 0x88, 0x89, 0x8A, 0x8B,
                *range(0x99, 0xA0), 0xA4, 0xC0, 0xC1, 0xE5]
    assert nulls == expected


def test_scene_scripts(rom):
    d = rom.data
    counts, types = [], set()
    for i in range(4):
        e = SCENE_SCRIPTS + 6 * i
        n, p = d[e], _u32(d, e + 2)
        counts.append(n)
        for k in range(n):
            t = _u16(d, p + 6 * k)
            types.add(t)
            # every scripted type has a real handler
            assert t < 0x100 and _handler(d, t) != NULL_HANDLER, hex(t)
    assert counts == [31, 39, 7, 8]
    # the scripts never create the intro-range ids documented as unused
    assert not types & {0x19, 0x27, 0xB4}
