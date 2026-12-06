#!/usr/bin/env python3
"""Inspect a Mega Drive cartridge image: hashes, header, checksum, vectors.

Usage:
    rom_inspector.py [--rom PATH] [--json] [--allow-unknown]

All values are read directly from the image; nothing is assumed.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from common.rom import load_rom, RomError  # noqa: E402

HEADER_FIELDS = [
    # name, offset, length
    ("console", 0x100, 16),
    ("copyright", 0x110, 16),
    ("title_domestic", 0x120, 48),
    ("title_overseas", 0x150, 48),
    ("serial", 0x180, 14),
    ("io_support", 0x190, 16),
    ("sram", 0x1B0, 12),
    ("modem", 0x1BC, 12),
    ("notes", 0x1C8, 40),
    ("region", 0x1F0, 16),
]

VECTOR_NAMES = {
    0: "Initial SSP", 1: "Reset PC", 2: "Bus error", 3: "Address error",
    4: "Illegal instruction", 5: "Zero divide", 6: "CHK", 7: "TRAPV",
    8: "Privilege violation", 9: "Trace", 10: "Line A", 11: "Line F",
    24: "Spurious interrupt", 25: "Level 1 autovector",
    26: "Level 2 autovector (external, TH pin)", 27: "Level 3 autovector",
    28: "Level 4 autovector (VDP HBlank)", 29: "Level 5 autovector",
    30: "Level 6 autovector (VDP VBlank)", 31: "Level 7 autovector",
}
for _n in range(16):
    VECTOR_NAMES[32 + _n] = f"TRAP #{_n}"


def word_checksum(data: bytes, start: int, end_inclusive: int) -> int:
    """Sum of big-endian words from `start` to `end_inclusive`, mod 2^16."""
    total = 0
    end = min(end_inclusive + 1, len(data))
    for a in range(start, end - 1, 2):
        total += (data[a] << 8) | data[a + 1]
    return total & 0xFFFF


def inspect(rom) -> dict:
    d = rom.data
    header = {}
    for name, off, length in HEADER_FIELDS:
        raw = d[off:off + length]
        header[name] = raw.decode("ascii", errors="replace").rstrip()
    header["checksum_stored"] = rom.u16(0x18E)
    header["rom_start"] = rom.u32(0x1A0)
    header["rom_end"] = rom.u32(0x1A4)
    header["ram_start"] = rom.u32(0x1A8)
    header["ram_end"] = rom.u32(0x1AC)

    computed = word_checksum(d, 0x200, header["rom_end"])
    region = header["region"].strip()
    standard_codes = set("JUE")
    region_notes = []
    for ch in region:
        if ch not in standard_codes:
            region_notes.append(
                f"character '{ch}' is not one of the standard J/U/E codes")

    vectors = []
    for i in range(64):
        v = rom.u32(i * 4)
        vectors.append({
            "index": i,
            "offset": i * 4,
            "value": v,
            "name": VECTOR_NAMES.get(i, "Reserved / unassigned"),
        })

    # Group vectors that share a destination: the usual "everything goes to
    # one handler" pattern is easier to read collapsed.
    by_target: dict[int, list[int]] = {}
    for v in vectors[1:]:
        by_target.setdefault(v["value"], []).append(v["index"])

    return {
        "file": str(rom.path),
        "size": len(d),
        "hashes": {"sha256": rom.sha256, "sha1": rom.sha1, "md5": rom.md5,
                   "crc32": rom.crc32},
        "known_revision": rom.revision["id"] if rom.revision else None,
        "header": header,
        "checksum": {
            "stored": header["checksum_stored"],
            "computed": computed,
            "range": [0x200, header["rom_end"]],
            "match": computed == header["checksum_stored"],
        },
        "size_matches_header": header["rom_end"] + 1 == len(d),
        "region_notes": region_notes,
        "vectors": vectors,
        "vector_targets": {f"{t:06X}": idx for t, idx in by_target.items()},
    }


def render_text(info: dict) -> str:
    h = info["header"]
    out = []
    out.append(f"File      {info['file']}")
    out.append(f"Size      {info['size']} bytes "
               f"(header end ${h['rom_end']:06X}, "
               f"{'consistent' if info['size_matches_header'] else 'MISMATCH'})")
    for k, v in info["hashes"].items():
        out.append(f"{k.upper():9} {v}")
    out.append(f"Revision  {info['known_revision'] or 'UNKNOWN'}")
    out.append("")
    for name, _, _ in HEADER_FIELDS:
        out.append(f"{name:15} '{h[name]}'")
    out.append(f"{'rom range':15} ${h['rom_start']:06X}-${h['rom_end']:06X}")
    out.append(f"{'ram range':15} ${h['ram_start']:06X}-${h['ram_end']:06X}")
    c = info["checksum"]
    out.append(f"{'checksum':15} stored ${c['stored']:04X}, computed "
               f"${c['computed']:04X} over ${c['range'][0]:06X}-"
               f"${c['range'][1]:06X}: {'MATCH' if c['match'] else 'MISMATCH'}")
    for n in info["region_notes"]:
        out.append(f"{'region note':15} {n}")
    out.append("")
    out.append("Vectors (grouped by destination)")
    for target, idxs in info["vector_targets"].items():
        names = [info["vectors"][i]["name"] for i in idxs]
        if len(idxs) > 4:
            desc = f"{len(idxs)} vectors (all others)"
        else:
            desc = ", ".join(f"#{i} {n}" for i, n in zip(idxs, names))
        out.append(f"  ${target}  {desc}")
    out.append(f"  initial SSP ${info['vectors'][0]['value']:08X}")
    return "\n".join(out)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom")
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--allow-unknown", action="store_true")
    args = ap.parse_args(argv)
    try:
        rom = load_rom(args.rom, require_known=not args.allow_unknown)
    except RomError as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    info = inspect(rom)
    print(json.dumps(info, indent=2) if args.json else render_text(info))
    return 0 if info["checksum"]["match"] else 1


if __name__ == "__main__":
    sys.exit(main())
