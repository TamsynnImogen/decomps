"""Z80 sound driver listing: each loaded block reassembles (GNU z80asm) to
exactly the bytes LoadZ80Driver copies, and the trace has no problems."""

import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "disassembler"))


@pytest.fixture(scope="module")
def z80asm():
    local = ROOT / "build/toolchain/usr/bin/z80asm"
    t = str(local) if local.exists() else shutil.which("z80asm")
    if not t:
        pytest.skip("z80asm not installed")
    return t


def test_driver_reassembles(rom, z80asm, tmp_path):
    import z80_driver
    img, loaded = z80_driver.build_image(rom.data)
    syms, tables, data = z80_driver.load_z80_symbols()
    entries = [0, 0x38, 0x66] + [a for a, s in syms.items() if s.get("kind") == "code"]
    tr = z80_driver.Tracer(img, loaded, syms, tables, data).trace(entries)
    assert tr.problems == []
    text = z80_driver.render(tr)
    sections = text.split("; ---- block:")[1:]
    assert len(sections) == len(z80_driver.BLOCKS)
    for sec, (src, dst, n) in zip(sections, z80_driver.BLOCKS):
        # labels defined in other blocks: give them their addresses
        defined = {l.split(":")[0] for l in sec.splitlines() if l and not l[0] in "\t;" and l.endswith(":")}
        equ = [f"{name}: equ 0x{a:04x}" for a, name in tr.labels.items()
               if name not in defined and not (dst <= a < dst + n)]
        body = "\n".join(equ) + "\n" + "\n".join(sec.splitlines()[1:]) + "\n"
        f = tmp_path / f"b{dst:04x}.asm"
        f.write_text(body)
        out = tmp_path / f"b{dst:04x}.bin"
        r = subprocess.run([z80asm, "-o", str(out), str(f)], capture_output=True, text=True)
        assert r.returncode == 0, r.stderr[-1500:]
        assert out.read_bytes() == rom.data[src:src + n], f"block {dst:04x}"
