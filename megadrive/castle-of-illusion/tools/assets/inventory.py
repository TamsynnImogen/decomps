#!/usr/bin/env python3
"""Inventory of compressed blocks in the ROM, with the evidence for each.

    inventory.py [--rom ROM] [--json build/assets/inventory.json]

Sources, strongest first:
  call     the block's address is loaded into a0 by `lea` right before a
           call to a decompressor (instruction address cited);
  table    the block is listed in a table a decompressor loop walks
           (art lists $003D1C, level map table $00E55A, demo maps $009942);
  scan     a pointer to it exists somewhere in the ROM and it passes the
           strict Nemesis validity check (prefix-free code table, decodes to
           exactly the declared tile count). Not used for Enigma, which has
           no comparable check.

Output is metadata only (addresses, sizes, evidence): safe to commit.
The decompressed data itself is written only by extract.py, under build/.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]

from common.rom import load_rom  # noqa: E402
from assets.compression import nemesis_decompress, enigma_decompress  # noqa: E402
from assets.palette import decode_sparse  # noqa: E402

NEMESIS = {0x07FBAE: "vdp", 0x07FBC0: "ram"}
ENIGMA = 0x07FCEE
PALETTE = {0x00CF3E: 0xFFF780, 0x00CF44: 0xFFF800}
ART_LISTS = 0x003D1C
LEVEL_MAPS = 0x00E55A
DEMO_MAPS = 0x009942


class Inventory:
    def __init__(self, rom: bytes):
        self.d = rom
        self.blocks: dict[int, dict] = {}

    def u16(self, a):
        return self.d[a] << 8 | self.d[a + 1]

    def u32(self, a):
        return self.u16(a) << 16 | self.u16(a + 2)

    def add(self, addr, fmt, source, where, **extra):
        b = self.blocks.get(addr)
        if b is None:
            if fmt == "nemesis":
                out, used = nemesis_decompress(self.d, addr)
                size = {"tiles": len(out) // 32}
            elif fmt == "palette":
                cols, used = decode_sparse(self.d, addr)
                out = bytes(2 * len(cols))
                size = {"colours": len(cols)}
            else:
                out, used = enigma_decompress(self.d, addr)
                size = {"words": len(out) // 2}
            b = self.blocks[addr] = {"addr": addr, "format": fmt, "packed": used,
                                     "unpacked": len(out), **size, "evidence": []}
        elif b["format"] != fmt:
            raise ValueError(f"{addr:#x} used as both {b['format']} and {fmt}")
        ev = {"source": source, "at": where, **extra}
        if ev not in b["evidence"]:
            b["evidence"].append(ev)

    # -- call sites -------------------------------------------------------
    def from_calls(self):
        import analyse
        syms = analyse.load_symbols(ROOT / "analysis" / "symbols.toml")
        a = analyse.Analyser(self.d, *syms).run()
        insns = sorted(a.instructions.values(), key=lambda i: i.addr)
        for k, ins in enumerate(insns):
            if ins.flow not in ("call", "jump") or ins.target is None:
                continue
            fmt = ("nemesis" if ins.target in NEMESIS else
                   "enigma" if ins.target == ENIGMA else
                   "palette" if ins.target in PALETTE else None)
            if not fmt:
                continue
            want = 1 if fmt == "palette" else 0          # a1 or a0
            for prev in reversed(insns[max(0, k - 6):k]):
                if prev.end != insns[insns.index(prev) + 1].addr or prev.flow != "normal":
                    break                        # not straight-line code
                dst = prev.operands[-1] if prev.operands else None
                if dst is None or dst.kind != "an" or dst.reg != want:
                    continue
                src = prev.operands[0]           # last write to a0 before the call
                if prev.mnemonic == "lea" and src.kind in ("absl", "absw", "pcd"):
                    self.add(src.value & 0xFFFFFF, fmt, "call", ins.addr, lea=prev.addr)
                break

    # -- tables ------------------------------------------------------------
    def from_art_lists(self):
        """$003CE6: groups indexed by $FFFF44, entries by $FFFF46; each entry
        (count-1, offset) to a list of (VDP command, Nemesis pointer)."""
        base = ART_LISTS
        groups = [self.u16(base + 2 * i) for i in range(6)]
        bounds = sorted(groups) + [None]
        for gi, g in enumerate(groups):
            nxt = next((x for x in sorted(groups) if x > g), None)
            first_list = None
            k = 0
            while True:
                e = base + g + 4 * k
                if nxt is not None and e >= base + nxt:
                    break
                if first_list is not None and e >= first_list:
                    break
                cnt, off = self.u16(e), self.u16(e + 2)
                lst = base + g + off
                first_list = lst if first_list is None else min(first_list, lst)
                for j in range(cnt + 1):
                    cmd, ptr = self.u32(lst + 8 * j), self.u32(lst + 8 * j + 4)
                    vram = (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14
                    self.add(ptr, "nemesis", "table", lst + 8 * j,
                             table="art_lists", group=gi, entry=k, vram=vram)
                k += 1
        del bounds

    def from_level_maps(self):
        """$00E51E: 1-based 10-byte entries ending at $00E55A + 10n:
        long pointer (bit 0 set = Nemesis), long destination, word base."""
        i = 1
        while True:
            e = LEVEL_MAPS + 10 * i - 10
            ptr, dest, basew = self.u32(e), self.u32(e + 4), self.u16(e + 8)
            if not (0x200 <= (ptr & ~1) < len(self.d)) or not (0xFF0000 <= dest <= 0xFFFFFF):
                break
            fmt = "nemesis" if ptr & 1 else "enigma"
            self.add(ptr & ~1, fmt, "table", e, table="level_maps", index=i,
                     dest=dest, base=basew)
            i += 1

    def _indexed_pairs(self, first, table, to_vram):
        """1-based tables of 8-byte entries (VDP command or RAM address,
        Nemesis pointer). Ends at the first implausible entry."""
        i, zeros = 1, 0
        while True:
            e = first + 8 * (i - 1)
            a, b = self.u32(e), self.u32(e + 4)
            if a == 0 and b == 0 and zeros < 2:     # unused slot
                zeros += 1
                i += 1
                continue
            zeros = 0
            if to_vram:
                cmd, ptr = a, b
                ok = cmd & 0xC000FFFC == 0x40000000 and 0x200 <= ptr < len(self.d) and not ptr & 1
            else:
                ptr, dest = a, b
                ok = 0x200 <= ptr < len(self.d) and not ptr & 1 and 0xFF0000 <= dest <= 0xFFFFFF
            if not ok or not self.nemesis_valid(ptr):
                break
            extra = ({"vram": (cmd >> 16 & 0x3FFF) | (cmd & 3) << 14} if to_vram
                     else {"dest": dest})
            self.add(ptr, "nemesis", "table", e, table=table, index=i, **extra)
            i += 1

    def from_indexed_art(self):
        # $00A794: entries ending at $00A950 + 8i (VDP command, pointer)
        self._indexed_pairs(0x00A950, "indexed_art", True)
        # $00E4AE: entries at $00E4C6 + 8i (pointer, RAM destination)
        self._indexed_pairs(0x00E4CE, "ram_art", False)

    def from_demo_maps(self):
        for i in range(3):
            self.add(self.u32(DEMO_MAPS + 4 * i), "enigma", "table",
                     DEMO_MAPS + 4 * i, table="demo", index=i)

    # -- scan --------------------------------------------------------------
    def nemesis_valid(self, a):
        d = self.d
        n = self.u16(a) & 0x7FFF
        if not 1 <= n <= 0x800:
            return False
        p, codes, seen, b = a + 3, [], False, d[a + 2]
        while b != 0xFF:
            if b & 0x80:
                seen = True
            else:
                L = b & 15
                if not seen or not 1 <= L <= 8 or d[p] >> L:
                    return False
                codes.append((L, d[p]))
                p += 1
                if len(codes) > 256:
                    return False
            b = d[p]
            p += 1
        if not codes:
            return False
        for L1, c1 in codes:
            for L2, c2 in codes:
                if (L1, c1) != (L2, c2) and L1 <= L2 and c2 >> (L2 - L1) == c1:
                    return False
        try:
            nemesis_decompress(d, a)
        except (ValueError, IndexError):
            return False
        return True

    def from_scan(self, code_ranges):
        import bisect
        starts = [s for s, _ in code_ranges]

        def in_code(x):
            k = bisect.bisect_right(starts, x) - 1
            return k >= 0 and code_ranges[k][0] <= x < code_ranges[k][1]

        refs: dict[int, list[int]] = {}
        for a in range(0, len(self.d) - 3, 2):
            v = self.u32(a)
            if 0x200 <= v < len(self.d) and not v & 1 and not in_code(v):
                refs.setdefault(v, []).append(a)
        for v, where in sorted(refs.items()):
            if v in self.blocks or not self.nemesis_valid(v):
                continue
            self.add(v, "nemesis", "scan", where[0], pointers=len(where))

    def overlaps(self):
        items = sorted((b["addr"], b["addr"] + b["packed"]) for b in self.blocks.values())
        return [(x, y) for x, y in zip(items, items[1:]) if x[1] > y[0]]


def code_ranges_from_build():
    m = ROOT / "build" / "coi.map.json"
    if not m.exists():
        raise SystemExit("run `make disasm` first (needs build/coi.map.json)")
    return json.loads(m.read_text())["code"]


def build(rom_bytes):
    inv = Inventory(rom_bytes)
    inv.from_calls()
    inv.from_art_lists()
    inv.from_level_maps()
    inv.from_demo_maps()
    inv.from_indexed_art()
    inv.from_scan(code_ranges_from_build())
    return inv


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom")
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    inv = build(load_rom(args.rom).data)
    blocks = sorted(inv.blocks.values(), key=lambda b: b["addr"])
    for b in blocks:
        srcs = sorted({e["source"] for e in b["evidence"]})
        unit = next(k for k in ("tiles", "words", "colours") if k in b)
        size = f"{b[unit]} {unit}"
        print(f"{b['addr']:06X} {b['format']:8} {b['packed']:6} -> {b['unpacked']:6}  {size:12} {','.join(srcs)}")
    nem = [b for b in blocks if b["format"] == "nemesis"]
    eni = [b for b in blocks if b["format"] == "enigma"]
    pal = [b for b in blocks if b["format"] == "palette"]
    print(f"{len(nem)} Nemesis ({sum(b['packed'] for b in nem)} bytes), "
          f"{len(eni)} Enigma ({sum(b['packed'] for b in eni)} bytes), "
          f"{len(pal)} palettes ({sum(b['packed'] for b in pal)} bytes); "
          f"overlaps: {len(inv.overlaps())}")
    if args.json:
        Path(args.json).parent.mkdir(parents=True, exist_ok=True)
        Path(args.json).write_text(json.dumps(blocks, indent=1))
    return 1 if inv.overlaps() else 0


if __name__ == "__main__":
    sys.exit(main())
