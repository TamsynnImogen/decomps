#!/usr/bin/env python3
"""Story and credits text (docs/text.md).

    text.py                      print every page
    text.py --out extracted/text write pages.json (git-ignored)

The game's text is 35 pages behind the pointer table TextPages
($057D76). PrintTextPage ($0590BC: d3 = page, d2 = lines - 1, d0 = VRAM
address, d6 = tile attribute) writes 37 characters per line straight to
the VDP, each as tile (code + $10) | d6; PrintTextPage4 ($0590B6) prints 4
lines with attribute $2000 (palette line 1). Story scenes print 4-line
pages; the credits ($008B98) print, for each of the 14 byte pairs at
CreditsOrder ($058978), a 1-line title page and a 2-line names page.

The between-level and practice screens (bank $07) print TextRecords
with PrintTextRecord ($07C156 -> $07C272): long VDP address, word
columns-1, word rows-1, word added to each signed byte (tile attribute
and offset: $6010/$E010 with codes as above, $8000 with codes stored
+$10), then columns x rows bytes; rows are two cells apart. The 19
records (MESSAGES) are every one the code refers to: $07A588, $07A6AE,
$07A81A, $07A822, the gem table at $07AACE (8 entries) and the door table at
$07AB68 (10 entries naming 7 records).

Character codes (font tiles $10+ in VRAM, read in the emulator during
the opening scene): $00-$09 digits, $0A-$23 A-Z, $24 ?, $25 !, $26 .,
$27 ,, $28 open quote, $29 close quote, $2A -, $2B :, $2C ;, $2D ',
$2E x (multiplication sign), $2F middle dot, $FF space (tile $0F).
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools")]

from common.rom import load_rom  # noqa: E402

TEXT_PAGES = 0x057D76
PAGE_COUNT = 35
CREDITS_ORDER = 0x058978
CREDITS_PAIRS = 14            # $008C76: cmpi.b #$E
LINE = 37                     # $0590D2: moveq #36,d1 (dbf)
MESSAGES = (0x07C472, 0x07C4B4, 0x07C4F6, 0x07C510, 0x07C548, 0x07C59A, 0x07C604,
            0x07C66A, 0x07C6E4, 0x07C75C, 0x07C7C2, 0x07C840, 0x07C88A, 0x07C8D4,
            0x07C902, 0x07C92A, 0x07C978, 0x07C9C4, 0x07CA0E)
PUNCT = "?!.,“”-:;'×·"


def char(c: int) -> str:
    if c < 10:
        return str(c)
    if c < 0x24:
        return chr(c - 10 + ord("A"))
    if c < 0x30:
        return PUNCT[c - 0x24]
    if c == 0xFF:
        return " "
    return f"{{{c:02X}}}"


def page_ptrs(d):
    return [int.from_bytes(d[TEXT_PAGES + 4 * i:TEXT_PAGES + 4 * i + 4], "big") for i in range(PAGE_COUNT)]


def page_lines(d) -> dict[int, int]:
    """Lines printed per page, from the callers: credits titles 1, credits
    names 2, every other page 4 (PrintTextPage4)."""
    n = {}
    for k in range(CREDITS_PAIRS):
        n[d[CREDITS_ORDER + 2 * k]] = 1
        n[d[CREDITS_ORDER + 2 * k + 1]] = 2
    return {i: n.get(i, 4) for i in range(PAGE_COUNT)}


def pages(d):
    lines = page_lines(d)
    out = []
    for i, p in enumerate(page_ptrs(d)):
        raw = d[p:p + LINE * lines[i]]
        text = ["".join(char(c) for c in raw[k:k + LINE]) for k in range(0, len(raw), LINE)]
        out.append(dict(page=i, rom=f"${p:06X}", lines=text))
    return out


def messages(d):
    out = []
    for a in MESSAGES:
        cmd = int.from_bytes(d[a:a + 4], "big")
        c, r, attr = (int.from_bytes(d[a + 4 + 2 * i:a + 6 + 2 * i], "big") for i in range(3))
        sub = (attr & 0x7FF) - 0x10
        body = d[a + 10:a + 10 + (c + 1) * (r + 1)]
        lines = ["".join(char(0xFF if b == 0xFF else (b + sub) & 0xFF) for b in body[k * (c + 1):(k + 1) * (c + 1)])
                 for k in range(r + 1)]
        out.append(dict(rom=f"${a:06X}", vram=f"${(cmd >> 16 & 0x3FFF) | (cmd & 3) << 14:04X}",
                        attribute=f"${attr:04X}", lines=lines))
    return out


def credits(d, pg):
    return [dict(title=pg[d[CREDITS_ORDER + 2 * k]]["lines"][0].strip(),
                 names=[l.strip() for l in pg[d[CREDITS_ORDER + 2 * k + 1]]["lines"] if l.strip()])
            for k in range(CREDITS_PAIRS)]


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out")
    ap.add_argument("--rom")
    args = ap.parse_args(argv)
    rom = load_rom(args.rom)
    pg = pages(rom.data)
    if args.out:
        out = Path(args.out)
        out.mkdir(parents=True, exist_ok=True)
        (out / "pages.json").write_text(json.dumps(dict(rom_sha256=rom.sha256, pages=pg,
                                                        credits=credits(rom.data, pg),
                                                        messages=messages(rom.data)),
                                                   indent=1, ensure_ascii=False) + "\n")
        print(f"wrote {out / 'pages.json'}")
        return
    for p in pg:
        body = " / ".join(l.strip() for l in p["lines"] if l.strip())
        print(f"{p['page']:2d} {p['rom']} {body}")
    for m in messages(rom.data):
        print(m["rom"], " / ".join(l.strip() for l in m["lines"] if l.strip()))


if __name__ == "__main__":
    main()
