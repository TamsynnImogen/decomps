"""The generated disassembly must rebuild the ROM byte-for-byte, and the
decoder must agree with capstone (if installed) on every traced instruction."""

import json
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]


def test_rebuild_is_identical(rom, gas):
    import build
    assert build.main(["--quiet"]) == 0
    report = json.loads((ROOT / "build/disasm_report.json").read_text())
    assert report["identical"]
    assert report["rom_sha256"] == rom.sha256
    assert not report["analysis_problems"]


def test_decoder_matches_capstone(rom):
    capstone = pytest.importorskip("capstone")
    import analyse
    a = analyse.Analyser(rom.data, *analyse.load_symbols(
        ROOT / "analysis/symbols.toml")).run()
    cs = capstone.Cs(capstone.CS_ARCH_M68K, capstone.CS_MODE_M68K_000)
    mismatches = []
    for addr, ins in a.instructions.items():
        c = next(cs.disasm(rom.data[addr:addr + 12], addr), None)
        cm = c.mnemonic.split(".")[0].replace("dbra", "dbf") if c else None
        if c is None or c.size != ins.length or \
                cm != ins.mnemonic.split(".")[0]:
            mismatches.append(addr)
    assert not mismatches, [hex(m) for m in mismatches[:10]]
