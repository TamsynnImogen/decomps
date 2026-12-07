"""Byte coverage (tools/assets/coverage.py): undecoded bytes may not hide a
raw ROM pointer. The pointer-like longs found are numeric data, read
by their code as words or numbers (PROGRESS.md, byte coverage)."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets"), str(ROOT / "tools" / "disassembler")]


def test_no_hidden_pointers(rom):
    import coverage
    a, cls, _ = coverage.classify(rom.data)
    assert coverage.pointer_like(rom.data, a, cls) == [
        (0x06DC1E, 0x070000),   # words 7, 0 of the records at $06DC18
    ]
    undecoded = sum(1 for c in cls if c in (None, "ref_data?"))
    assert undecoded <= 40



def test_no_unnamed_rom_addresses_in_code(rom):
    """Absolute operands into the ROM all land on something the emitter
    labels (a traced instruction, a declared table or a data reference), and
    the three long immediates used with an address register are pinned:
    two are emitted as labels, one is a RAM offset. The
    other long immediates in the ROM range (about 380) are 16.16 speeds,
    scores, VDP/DMA words and packed bytes, written to data registers or
    object fields. A missed address would break a moved build on a path the
    shift test does not reach."""
    import coverage
    a, _, _ = coverage.classify(rom.data)
    labelled = set(a.instructions) | {t.addr for t in a.data_tables.values()} | set(a.data_refs)
    unlabelled, imm_to_an = [], []
    for addr, ins in a.instructions.items():
        ops = ins.operands
        for i, o in enumerate(ops):
            if o.kind in ("absw", "absl") and o.value < 0x80000 and o.value not in labelled:
                unlabelled.append((addr, o.value))
            if o.kind == "imm" and o.size == "l" and 0x200 <= o.value < 0x80000 \
                    and i + 1 < len(ops) and ops[i + 1].kind == "an":
                imm_to_an.append((addr, o.value))
    assert unlabelled == []
    assert sorted(imm_to_an) == [
        (0x000324, 0x000200),   # movea.l #Reset,a0: emitted as a label
        (0x00A228, 0x068692),   # cmpa.l #dat_068692,a1: emitted as a label
        (0x058FA6, 0x002000),   # adda.l: offset into the $FF1020 RAM buffer, not a ROM address
    ]


def test_ram_naming_does_not_regress(rom):
    """Share of absolute RAM references that go to named symbols
    (tools/disassembler/ram_usage.py, structure members of sized symbols
    included; 1928 of 2346 when this was written).
    A symbol address typo (e.g. 0x00FFFFxx instead of the sign-extended
    0xFFFFFFxx a `.w` operand needs) silently unnames its uses."""
    import tomllib
    import analyse
    import ram_usage
    a = analyse.Analyser(rom.data, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    u = ram_usage.usage(a)
    syms = tomllib.load(open(ROOT / "analysis" / "symbols.toml", "rb"))["symbol"]
    named = set()
    for s in syms:
        if s.get("kind") == "ram":
            base = s["addr"] & 0xFFFFFF
            named.update(range(base, base + max(1, s.get("size", 0))))
    to_named = sum(len(v) for k, v in u.items() if k in named)
    assert to_named >= 1928, to_named
