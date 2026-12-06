#!/usr/bin/env python3
"""Byte coverage of the ROM: what every byte is known to be, and the
largest stretches that are still unclassified.

    coverage.py [--top 40] [--json build/assets/coverage.json]

Classes, from the analysis (analysis/symbols.toml + tracer) and the asset
inventory (tools/assets/inventory.py), each with its evidence:
  header       $000100-$0001FF (vectors are a declared data table)
  code         traced instructions
  jump_table   jump tables
  data_table   declared [[data_table]] records
  fill         [[fill_align]] filler, and runs of $FF/$00 >= 16 bytes
               (fill runs are "probable", listed separately)
  nemesis/enigma/palette   inventory blocks (packed size)
  nemesis_unref  valid Nemesis blocks no pointer reaches (probably unused)
  block_defs   16x16 block definitions for sub_058F84 ($04A2F0)
  copy_src     source of a counted copy loop (lea, constant count, dbf)
  byte_map     cmd + w/h/base header, one byte per cell (sub_00AE1E)
  anim_frames  animation-slot frame lists (SetupAnimSlots records)
  map_block    animated level-map blocks (w*h bytes per frame)
  sound_seq/sound_table/sound_voice  song and effect sequences, their
               headers and tables, FM voices (tools/assets/sound.py), in
               the bank window $070000-$0784AF and the Z80 RAM images
  sound_seq_unref  bank gaps that parse as a sequence ending exactly at
               the gap end (unused song fragments)
  sound_unref?  rest of the bank window: no table or track reaches it
  z80_driver   Z80 driver images copied by the loader (symbol sizes)
  sprite_anim  animation tables and frame mappings (anim_extent.py)
  placement    object spawn lists and start lists (tools/assets/spawns.py)
  plane_map    uncompressed plane maps copied by the map blit ($00ADD8)
  player_art   uncompressed player frames (PlayerArtTable $016B80)
  player_art_unref?  tile art in that span no table entry reaches
  sprite_map_unref  frame mappings no animation reaches (exact chain)
  pad?         1-4 byte alignment gaps beside sprite data
  pad          single bytes at odd addresses before classified data
  nemesis_pad  two zero bytes between two Nemesis blocks
  enigma_unref   Enigma blocks no pointer reaches (decode fits the gap)
  plane_map_unref?, ptr_table_unref   see the notes in classify()
  code_unref   gaps that decode as 68000 code ending exactly at the gap
               end in rts/bra/jmp, branches to traced code (unreachable)
  ref_data?    referenced from code/tables, format not decoded yet
               (extent bounded by the next known object)
Anything else is "unclassified" (nothing found that references it). For each unclassified gap the report gives
the references into it (data_refs from code/tables) so the next step is
clear. Metadata only: no ROM bytes are written.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]

SOUND = (0x070000, 0x0784B0)


def classify(rom: bytes):
    import analyse
    from assets import inventory
    from emit_gas import Labeller
    a = analyse.Analyser(rom, *analyse.load_symbols(ROOT / "analysis" / "symbols.toml")).run()
    cls = [None] * len(rom)

    insns = sorted(a.instructions.values(), key=lambda x: x.addr)

    def u16(x):
        return rom[x] << 8 | rom[x + 1]

    def mark(lo, hi, c):
        for i in range(max(0, lo), min(hi, len(rom))):
            if cls[i] is None:
                cls[i] = c

    for i in a.owner:
        cls[i] = "code"
    for t in a.tables.values():
        if t.fmt not in ("bra", "bra_s"):
            mark(t.addr, t.end, "jump_table")
    for t in a.data_tables.values():
        mark(t.addr, t.end, "data_table")
    for addr, (end, _, _) in a.fill_aligns.items():
        mark(addr, end, "fill")
    mark(0x100, 0x200, "header")
    inv = inventory.build(rom)
    for addr, b in inv.blocks.items():
        mark(addr, addr + b["packed"], b["format"])
    # Sound data parsed from the driver's formats (tools/assets/sound.py):
    # sequence bytes reached from the song/effect tables, headers and
    # tables, FM voices. The rest of the bank window is unreferenced.
    from assets.sound import SoundBank, unreferenced_sequences
    sb = SoundBank(rom)
    for lo, hi, what in sb.ranges:
        mark(lo, hi, "sound_voice" if "voice" in what else
             "sound_seq" if "track" in what else "sound_table")
    for lo, hi in unreferenced_sequences(sb):
        mark(lo, hi, "sound_seq_unref")
    mark(*SOUND, "sound_unref?")
    # Object placement (tools/assets/spawns.py): spawn lists (Nemesis or
    # raw; raw lists counted to the last byte the parser uses) and start
    # object lists (count byte + 7-byte records).
    from assets import spawns
    for lv, n in enumerate(spawns.ROUNDS_PER_LEVEL):
        for rn in range(n):
            p, kind, data = spawns.spawn_list_bytes(rom, lv, rn)
            if kind == "nemesis":
                _, used = spawns.nemesis_decompress(rom, p + 2)
                mark(p, p + 2 + used, "placement")
            else:
                sp = spawns.parse_spawn_list(data)
                T = spawns._u16(data, 0)
                end = max([4 + sp["columns"] * sp["rows"], T + 2 * max(sp["groups"] or [0])]
                          + [r["offset"] + 9 for g in sp["groups"].values() for r in g["records"]])
                mark(p, p + end, "placement")
            q, recs = spawns.start_objects(rom, lv, rn)
            mark(q, q + 1 + 7 * len(recs), "placement")
    # Sprite animation tables reached from pointer immediates (object +$06
    # writes): index, animations and frame mappings (anim_extent.py; only
    # tables that parse cleanly).
    from assets import anim_extent
    for t in sorted(set(a.pointer_imms.values())):
        try:
            for lo, hi, _ in anim_extent.anim_table_ranges(rom, t):
                mark(lo, hi, "sprite_anim")
        except ValueError:
            pass
    # Plane maps copied by the map blit (sub_00ADD8 / loc_00ADDE: d1+1 words
    # per row, d2+1 rows, from a1): the two record tables that feed it, and
    # direct calls whose a1/d1/d2 are constants just before the call.
    def plane(src, w1, h1):
        if 0x200 <= src < len(rom):
            mark(src, src + 2 * (w1 + 1) * (h1 + 1), "plane_map")
    for i in range(34):                     # $00A7B8: src, cmd, d1, d2
        r = 0x00A7B8 + 12 * i
        plane(int.from_bytes(rom[r:r + 4], "big"), u16(r + 8), u16(r + 10))
    for i in range(7):                      # $0064B6: src, cmd, d1, d2
        r = 0x0064B6 + 10 * i
        plane(int.from_bytes(rom[r:r + 4], "big"), u16(r + 6), u16(r + 8))
    for k, ins in enumerate(insns):
        if ins.mnemonic not in ("jsr", "bsr.w", "bsr.s", "jmp", "bra.w", "bra.s") or \
                not ins.operands or ins.operands[0].value not in (0x00ADD8, 0x00ADDE):
            continue
        regs = {}
        for prev in reversed(insns[max(0, k - 8):k]):
            ops = prev.operands
            if len(ops) != 2 or ops[1].kind not in ("an", "dn"):
                continue
            key = ("a" if ops[1].kind == "an" else "d") + str(ops[1].reg)
            if key in regs:
                continue
            if prev.mnemonic == "lea" and ops[0].kind in ("absl", "pcd"):
                regs[key] = ops[0].value & 0xFFFFFF
            elif ops[0].kind in ("imm", "quick"):
                regs[key] = ops[0].value
            else:
                regs[key] = None
        if all(regs.get(r) is not None for r in ("a1", "d1", "d2")):
            plane(regs["a1"], regs["d1"] & 0xFFFF, regs["d2"] & 0xFFFF)
    # Player art: LoadPlayerArt ($00D486) copies 1 KiB from PlayerArtTable
    # entry +$30; frames are stored back to back (most shorter than 1 KiB,
    # the copy reads on into the next), so a block runs to the next one.
    starts = sorted({int.from_bytes(rom[0x016B80 + 4 * i:0x016B84 + 4 * i], "big")
                     for i in range(72)})
    for lo, hi in zip(starts, starts[1:] + [starts[-1] + 0x400]):
        mark(lo, min(hi, lo + 0x400), "player_art")
    # Between frame 64 ($01F920) and frame 65 ($0207E0) lie $EC0 bytes,
    # more than one 1 KiB copy reaches: rendered as 4bpp tiles they are
    # sprite art of the same kind (build/ PNG, not committed), so probably
    # unused player frames. Marked before the fill heuristic, whose zero
    # runs here are transparent pixels.
    mark(starts[0], starts[-1] + 0x400, "player_art_unref?")
    # Z80 driver images: the loader copies fixed lengths from these labels.
    z80 = [s for s in a.symbols.values() if s.name.startswith("Z80")]
    for s in z80:
        if s.size:
            mark(s.addr, s.addr + s.size, "z80_driver")
    # Palettes (sparse format, assets/palette.py): stage palette offsets
    # ($069004), level palette table ($07B016), and `lea X,a1` within 3
    # instructions before a palette load (direct, sub_00A592, or the RAM
    # vector $FFFF96 -> LoadPalette).
    from assets.palette import decode_sparse
    pals = {0x069004 + u16(0x069004 + 2 * i) for i in range(28)}
    pals |= {int.from_bytes(rom[0x07B016 + 4 * i:0x07B01A + 4 * i], "big") for i in range(7)}
    loads = {0x00CF3E, 0x00CF44, 0x00A592, 0xFFFF96, 0xFFFFFF96,
             0x07BE58}                      # sub_07BE58: jmp ($FFFF96)
    for k, ins in enumerate(insns):
        if ins.mnemonic in ("jsr", "bsr.w", "bsr.s", "jmp", "bra.w", "bra.s") and ins.operands and \
                (ins.operands[0].value & 0xFFFFFFFF) in loads | {s.addr for s in a.symbols.values()
                                                                  if s.name in ("LoadPalette", "LoadPaletteTarget")}:
            for prev in reversed(insns[max(0, k - 3):k]):
                o = prev.operands
                if prev.mnemonic == "lea" and len(o) == 2 and o[1].kind == "an" and o[1].reg == 1:
                    if o[0].kind in ("absl", "pcd"):
                        pals.add(o[0].value & 0xFFFFFF)
                    break
    for t, n in ((0x00DB74, 25),):           # off16 palette tables
        pals |= {t + u16(t + 2 * i) for i in range(n)}
    for p in pals:
        if 0x200 <= p < len(rom):
            try:
                _, used = decode_sparse(rom, p)
                mark(p, p + used, "palette")
            except Exception:
                pass
    # Counted copies: `lea X,aN`, a constant count in dM, then a dbf dM
    # loop whose body reads (aN)+: X is (count+1) * bytes read per pass.
    # Only straight-line code between the lea and the loop is followed.
    SZ = {"b": 1, "w": 2, "l": 4}
    by_addr = {ins.addr: k for k, ins in enumerate(insns)}
    for k, ins in enumerate(insns):
        o = ins.operands
        if ins.mnemonic != "lea" or len(o) != 2 or o[0].kind not in ("absl", "pcd") or o[1].kind != "an":
            continue
        src, an = o[0].value & 0xFFFFFF, o[1].reg
        if not 0x200 <= src < len(rom):
            continue
        counts = {}
        for j in range(k + 1, min(k + 12, len(insns))):
            c = insns[j]
            if c.addr != insns[j - 1].end:
                break
            co = c.operands
            if c.mnemonic.startswith("dbf") and co[1].value < c.addr:
                start = by_addr.get(co[1].value)
                n = counts.get(co[0].reg)
                if start is None or n is None:
                    break
                per = 0
                for b in insns[start:j]:
                    sfx = b.mnemonic.rsplit(".", 1)[-1]
                    if b.operands and b.operands[0].kind == "post" and b.operands[0].reg == an \
                            and sfx in SZ:
                        per += SZ[sfx]
                if per:
                    mark(src, src + (n + 1) * per, "copy_src")
                break
            if c.mnemonic in ("rts", "jmp", "bra.s", "bra.w", "jsr", "bsr.s", "bsr.w") or \
                    c.mnemonic.startswith(("b", "db")) and c.mnemonic not in ("bclr", "bset", "btst", "bchg"):
                if not c.mnemonic.startswith("dbf"):
                    break
            if len(co) == 2 and co[1].kind == "dn" and co[0].kind in ("imm", "quick") \
                    and c.mnemonic.split(".")[0] in ("moveq", "move"):
                counts[co[1].reg] = co[0].value & 0xFFFF
            elif len(co) == 2 and co[1].kind == "an" and co[1].reg == an:
                break
    # Byte maps (sub_00AE1E via RAM vector $FFFFC0, and loc_07C272): long
    # VDP command, words w-1, h-1, tile base, then w*h bytes. Starts: the
    # bank-7 lo16 tables that feed sub_07C156 / $07ABBA, and `lea X,a1`
    # followed by `move.l (a1)+,d0` or a call to sub_07C156.
    bstarts = set()
    for t in a.data_tables.values():
        if tuple(t.fields) == ("lo16",) and t.hi == 7:
            bstarts |= {0x070000 | u16(t.addr + 2 * i) for i in range(t.count)}
    for k, ins in enumerate(insns[:-1]):
        o = ins.operands
        if ins.mnemonic == "lea" and len(o) == 2 and o[0].kind in ("absl", "pcd") \
                and o[1].kind == "an" and o[1].reg == 1:
            nx = insns[k + 1]
            no = nx.operands
            if (nx.mnemonic == "move.l" and no and no[0].kind == "post" and no[0].reg == 1
                    and no[1].kind == "dn") or \
                    (nx.mnemonic.startswith(("jsr", "bsr")) and no and no[0].value == 0x07C156):
                bstarts.add(o[0].value & 0xFFFFFF)
    for b in bstarts:
        if 0x200 <= b < len(rom) - 10:
            w, h = u16(b + 4) + 1, u16(b + 6) + 1
            if w * h <= 0x2000:
                mark(b, b + 10 + w * h, "byte_map")
    # Animation-slot records (SetupAnimSlots $00F472, declared as data
    # tables starting addr32, u16, u8...): frame list at the record's last
    # long, frames 0..count (+$13, compared with bls at $00F154). With flag
    # bit 0 the source table entry (+$0C[+$10]) is a map block of w*h bytes
    # per frame (loc_00F224), frame values from the list.
    for t in a.data_tables.values():
        f = tuple(t.fields)
        if not (f[:2] == ("addr32", "u16") and f[-1] == "ptr32" and len(f) in (9, 12)):
            continue
        for k in range(t.count):
            r = t.addr + k * sum(analyse.FIELD_SIZE[x] for x in f)
            src, idx, flags, cnt = int.from_bytes(rom[r:r + 4], "big"), u16(r + 4), rom[r + 6], rom[r + 9]
            w, h = u16(r + 10), u16(r + 12)
            size = sum(analyse.FIELD_SIZE[x] for x in f)
            lst = int.from_bytes(rom[r + size - 4:r + size], "big")
            if not 0x200 <= lst < len(rom):
                continue
            mark(lst, lst + cnt + 1, "anim_frames")
            if lst in (0x010300, 0x010304):
                mark(0x010300, 0x010308, "anim_frames")
            if flags & 1 and 0x200 <= src < len(rom):
                blk = int.from_bytes(rom[src + 4 * idx:src + 4 * idx + 4], "big")
                if 0x200 <= blk < len(rom):
                    # $00F426-$00F462 swap the list between $010300 and
                    # $010304 at run time: count frames from both.
                    lists = [lst] + ([0x010300, 0x010304] if lst in (0x010300, 0x010304) else [])
                    nfr = max(max(rom[q:q + cnt + 1]) for q in lists) + 1
                    mark(blk, blk + nfr * w * h, "map_block")
    # Block definitions for sub_058F84 ($04A2F0 records: pointer, count,
    # plane flag): 8 bytes per 16x16 block, indexed by a decompressed map,
    # so each table runs to the next table (the last to the next known
    # object).
    ptrs = sorted({int.from_bytes(rom[0x04A2F0 + 8 * i:0x04A2F4 + 8 * i], "big") for i in range(8)})
    for lo, hi in zip(ptrs, ptrs[1:] + [None]):
        if hi is None:
            hi = lo
            while hi < len(rom) and cls[hi] is None:
                hi += 1
        mark(lo, hi, "block_defs")
    # Probable fill: long runs of one byte value.
    i = 0
    while i < len(rom):
        if cls[i] is None and rom[i] in (0x00, 0xFF):
            j = i
            while j < len(rom) and cls[j] is None and rom[j] == rom[i]:
                j += 1
            if j - i >= 16:
                mark(i, j, "fill?")
            i = j
        else:
            i += 1
    # Nemesis blocks nothing points to: strict check at each gap start
    # (also just after $FF/$00 filler). Probably unused content.
    changed = True
    while changed:
        changed = False
        for lo, hi in gaps(cls):
            p = lo
            while p < hi and rom[p] in (0x00, 0xFF):
                p += 1
            p += p & 1
            if p + 4 < hi and inv.nemesis_valid(p):
                from assets.compression import nemesis_decompress
                _, used = nemesis_decompress(rom, p)
                mark(p, p + used, "nemesis_unref")
                changed = True
    # Enigma blocks nothing points to: accepted only when the decode
    # consumes the gap exactly (start to the next classified byte).
    from assets.compression import enigma_decompress
    for lo, hi in gaps(cls):
        p = lo + (lo & 1)
        if hi - p >= 8:
            try:
                out, used = enigma_decompress(rom, p)
            except Exception:
                continue
            if p + used == hi and out:
                mark(p, hi, "enigma_unref")
    # Gaps beside sprite data that parse as a chain of frame mappings
    # ending exactly at the gap end: frames no animation reaches. Gaps of
    # 1-4 bytes there are alignment padding.
    def mapping_chain(lo, hi):
        p = lo
        while p < hi:
            c = rom[p]
            if c & 0x80:
                p += 6
            elif c <= 40:
                p += 6 + 5 * (c + 1)
            else:
                return False
        return p == hi
    for lo, hi in gaps(cls):
        if not any(cls[x] == "sprite_anim" for x in (lo - 1, hi) if 0 <= x < len(rom)):
            continue
        if hi - lo > 4 and mapping_chain(lo, hi):
            mark(lo, hi, "sprite_map_unref")
        elif hi - lo <= 4:
            mark(lo, hi, "pad?")
    # $04A11C-$04A2C0: $21xx tile words right after the unreferenced Nemesis
    # block at $049900 (probably its plane map; nothing reads it), then four
    # longs pointing at the $0064B6 plane maps (an unread duplicate table).
    mark(0x04A11C, 0x04A2C0, "plane_map_unref?")
    mark(0x04A2C0, 0x04A2D0, "ptr_table_unref")
    # Unreachable code: an even gap that decodes as instructions ending
    # exactly at the gap end with rts/bra/jmp, whose direct branch
    # targets are traced instructions or inside the gap itself.
    import m68k
    for lo, hi in gaps(cls):
        if lo & 1 or hi - lo < 2:
            continue
        p, ok, last = lo, True, None
        while p < hi:
            try:
                ins = m68k.decode(rom, p)
            except m68k.DecodeError:
                ok = False
                break
            if ins.target is not None and not (ins.target in a.instructions or lo <= ins.target < hi):
                ok = False
                break
            last, p = ins, ins.end
        prev = a.instructions.get(a.owner.get(lo - 2)) if lo >= 2 else None
        falls_into_code = hi in a.instructions and prev is not None and prev.end == lo \
            and prev.flow in ("return", "jump")
        if ok and p == hi and (last.flow in ("return", "jump") or falls_into_code):
            # second case: after an unconditional jump/return, running
            # into traced code (an instruction no path reaches)
            mark(lo, hi, "code_unref")
    # Two zero bytes between two Nemesis blocks: a trailing word the decoder
    # never reads (the compressor's padding).
    for lo, hi in gaps(cls):
        if hi - lo == 2 and rom[lo:hi] == b"\0\0" and cls[lo - 1] == "nemesis" == cls[hi]:
            mark(lo, hi, "nemesis_pad")
    # A single byte at an odd address before something already classified
    # is alignment padding (the next object starts at an even address).
    for lo, hi in gaps(cls):
        if hi - lo == 1 and lo & 1 and hi < len(rom) and cls[hi] is not None:
            mark(lo, hi, "pad")
    # Last: what is left but starts at a label that code or a table
    # references is "referenced data, format not decoded" (extent runs to
    # the next classified byte, so it is a bound, not a measured size).
    for lo, hi in gaps(cls):
        p = lo + (lo & 1)
        if p in a.data_refs:
            mark(lo, hi, "ref_data?")
        else:
            refs_in = [t for t in range(lo, hi) if t in a.data_refs]
            if refs_in:
                mark(refs_in[0], hi, "ref_data?")
    return a, cls, Labeller(a).names


def pointer_like(rom, a, cls):
    """Longs inside undecoded bytes (ref_data? and unclassified) whose value
    is the address of a known instruction, label or table. Such a value
    would be a raw pointer that padding does not move; an empty list means
    the undecoded bytes cannot hide one of these."""
    starts = set(a.instructions) | set(a.data_refs) | {t.addr for t in a.data_tables.values()} \
        | {s.addr for s in a.symbols.values() if s.addr < len(rom)}
    out = []
    for p in range(0, len(rom) - 3, 2):
        if cls[p] in (None, "ref_data?") and cls[p + 3] in (None, "ref_data?"):
            v = int.from_bytes(rom[p:p + 4], "big")
            if 0x200 <= v < len(rom) and v in starts:
                out.append((p, v))
    return out


def gaps(cls):
    out, i = [], 0
    while i < len(cls):
        if cls[i] is None:
            j = i
            while j < len(cls) and cls[j] is None:
                j += 1
            out.append((i, j))
            i = j
        else:
            i += 1
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--top", type=int, default=40)
    ap.add_argument("--json")
    args = ap.parse_args(argv)
    from common.rom import load_rom
    rom = load_rom().data
    a, cls, names = classify(rom)
    totals = {}
    for c in cls:
        totals[c or "unclassified"] = totals.get(c or "unclassified", 0) + 1
    for k, v in sorted(totals.items(), key=lambda kv: -kv[1]):
        print(f"{k:14s} {v:8,d}  {100 * v / len(rom):5.1f}%")
    pl = pointer_like(rom, a, cls)
    print(f"\npointer-like longs in undecoded bytes: {len(pl)}"
          + "".join(f"\n  ${p:06X}: ${v:06X}" for p, v in pl))
    g = sorted(gaps(cls), key=lambda r: r[0] - r[1])
    refs = sorted(a.data_refs)
    print(f"\n{len(g)} unclassified gaps; largest {args.top}:")
    rows = []
    import bisect
    for lo, hi in g[:args.top]:
        k = bisect.bisect_left(refs, lo)
        inside = []
        while k < len(refs) and refs[k] < hi:
            inside.append(refs[k])
            k += 1
        srcs = sorted({s for t in inside for s in a.data_refs[t]})
        rows.append({"start": lo, "end": hi, "size": hi - lo,
                     "labels": [names.get(t, f"${t:06X}") for t in inside],
                     "referenced_from": srcs})
        lab = ", ".join(names.get(t, hex(t)) for t in inside[:4]) + (" ..." if len(inside) > 4 else "")
        src = " ".join(f"${s:06X}" for s in srcs[:4]) + (" ..." if len(srcs) > 4 else "")
        print(f"  ${lo:06X}-${hi:06X} {hi - lo:7,d}  {lab:44s} from {src}")
    if args.json:
        Path(args.json).parent.mkdir(parents=True, exist_ok=True)
        Path(args.json).write_text(json.dumps({"totals": totals, "gaps": rows}, indent=1))


if __name__ == "__main__":
    main()
