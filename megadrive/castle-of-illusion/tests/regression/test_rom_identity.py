"""Facts about the supported ROM, each verified by direct reads."""

from rom_inspector import inspect


def test_known_revision(rom):
    assert rom.revision["id"] == "usa-europe-rev00"
    assert rom.sha1 == "4ac3687634a5acc55ac7f156c6de9749158713e4"
    assert rom.crc32 == "ba4e9fd0"


def test_header_and_checksum(rom):
    info = inspect(rom)
    assert info["checksum"]["match"]
    assert info["checksum"]["stored"] == 0x4270
    assert info["header"]["serial"] == "Gk 00001015-00"
    assert info["header"]["region"] == "US"
    assert info["size_matches_header"]


def test_vectors(rom):
    assert rom.u32(0) == 0x00FFFF00
    assert rom.u32(4) == 0x200
    assert rom.u32(0x70) == 0xD4C6
    assert rom.u32(0x78) == 0xCF92
    others = {rom.u32(i * 4) for i in range(1, 64) if i not in (28, 30)}
    assert others == {0x200}
