"""Text decoding (docs/text.md, tools/assets/text.py)."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "assets"))


def test_every_text_byte_decodes(rom):
    import text
    pages = text.pages(rom.data)
    msgs = text.messages(rom.data)
    assert len(pages) == 35 and len(msgs) == 19
    for p in pages + msgs:
        assert not any("{" in l for l in p["lines"]), p
    body = " ".join(l.strip() for p in pages for l in p["lines"])
    assert "YOU MUST FIND THE SEVEN GEMS OF THE" in body
    assert "MINNIE'S BEAUTY" in body
    cr = text.credits(rom.data, pages)
    assert len(cr) == 14 and cr[0]["title"] == "GAME DESIGNER AND COORDINATOR"
    assert msgs[4]["lines"][0].strip() == "HERE IS THE RED GEM."
