"""Shared pytest fixtures.

Tests that need the proprietary ROM or the m68k toolchain skip (not fail)
when those are unavailable, so the suite runs on a clean checkout.
"""

import os
import shutil
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
for p in ("tools", "tools/disassembler", "tools/binary_compare",
          "tools/rom_inspector", "tools/build"):
    sys.path.insert(0, str(ROOT / p))


@pytest.fixture(scope="session")
def rom():
    from common.rom import load_rom, RomError
    try:
        return load_rom()
    except RomError as e:
        pytest.skip(f"ROM unavailable: {e}")


def _tool(name):
    prefix = os.environ.get("COI_BINUTILS_PREFIX")     # same rule as build.py
    if prefix:
        return prefix + name if Path(prefix + name).exists() else None
    local = ROOT / "build/toolchain/usr/bin" / f"m68k-linux-gnu-{name}"
    if local.exists():
        return str(local)
    return shutil.which(f"m68k-linux-gnu-{name}")


@pytest.fixture(scope="session")
def gas():
    t = _tool("as")
    if not t:
        pytest.skip("m68k GNU as not installed (tools/build/setup_toolchain.sh)")
    return t


@pytest.fixture(scope="session")
def objcopy():
    t = _tool("objcopy")
    if not t:
        pytest.skip("m68k objcopy not installed")
    return t
