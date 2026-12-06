from rom_inspector import word_checksum


def test_word_checksum_wraps():
    data = bytes(0x200) + b"\xff\xff\x00\x02"
    assert word_checksum(data, 0x200, 0x203) == 0x0001


def test_word_checksum_respects_end():
    data = bytes(0x200) + b"\x00\x01\x00\x02\x00\x04"
    assert word_checksum(data, 0x200, 0x203) == 3
