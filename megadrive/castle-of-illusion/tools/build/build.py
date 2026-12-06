#!/usr/bin/env python3
"""Regenerate the 68000 disassembly from the ROM, rebuild it with GNU as and
verify the result byte-for-byte against the original.

Steps:
  1. Analyse the ROM (tools/disassembler) using analysis/symbols.toml.
  2. Probe build: every instruction is followed by a size assertion, so any
     instruction GNU as would re-encode at a different size is found in one
     pass. Those are emitted as raw words.
  3. Final build, link at address 0, objcopy to a flat binary.
  4. Compare with the reference ROM. Any instruction inside a differing
     region (same-size re-encodings) is also demoted to raw words and the
     build repeats, up to a fixed number of rounds.

Outputs (all git-ignored, they contain ROM content):
  disassembly/m68k/generated/coi.s
  build/coi.bin, build/coi.map.json, build/disasm_report.json
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "disassembler")]

from common.rom import load_rom  # noqa: E402
import analyse  # noqa: E402
from emit_gas import Emitter  # noqa: E402
sys.path.insert(0, str(ROOT / "tools" / "binary_compare"))
from compare import compare, RegionMap, render  # noqa: E402

GEN_DIR = ROOT / "disassembly" / "m68k" / "generated"
BUILD = ROOT / "build"


def binutils(tool: str) -> str:
    prefix = os.environ.get("COI_BINUTILS_PREFIX")
    if prefix:
        return prefix + tool
    local = BUILD / "toolchain" / "usr" / "bin" / f"m68k-linux-gnu-{tool}"
    if local.exists():
        return str(local)
    return f"m68k-linux-gnu-{tool}"


def run(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def assemble(src: Path, obj: Path):
    return run([binutils("as"), "-m68000", "--register-prefix-optional",
                "-o", str(obj), str(src)])


def link_flat(obj: Path, elf: Path, out: Path):
    r = run([binutils("ld"), "-Ttext=0", "-e", "0", "-o", str(elf), str(obj)])
    if r.returncode:
        return r
    return run([binutils("objcopy"), "-O", "binary", "-j", ".text",
                str(elf), str(out)])


def build_map(a, labeller) -> list:
    """Labelled ROM regions for attributing differences."""
    names = sorted(labeller.names.items())
    regions = []
    for i, (addr, name) in enumerate(names):
        end = names[i + 1][0] if i + 1 < len(names) else len(a.rom)
        if addr in a.instructions:
            kind = "code"
        elif addr in a.tables:
            kind = "table"
        else:
            kind = "data"
        regions.append({"start": addr, "end": end, "name": name,
                        "kind": kind})
    if names and names[0][0] > 0:
        regions.insert(0, {"start": 0, "end": names[0][0],
                           "name": "header", "kind": "data"})
    return regions


def _function_levels(a):
    """Functions and bytes per understanding level (function_levels.py)."""
    import function_levels
    return function_levels.summary(function_levels.levels(a))


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom")
    ap.add_argument("--max-rounds", type=int, default=6)
    ap.add_argument("--quiet", action="store_true")
    args = ap.parse_args(argv)
    t0 = time.time()

    rom = load_rom(args.rom)
    a = analyse.Analyser(rom.data, *analyse.load_symbols(
        ROOT / "analysis" / "symbols.toml")).run()

    GEN_DIR.mkdir(parents=True, exist_ok=True)
    BUILD.mkdir(exist_ok=True)
    work = BUILD / "work"
    work.mkdir(exist_ok=True)

    # ---- probe for size changes
    probe_src = work / "probe.s"
    probe_src.write_text(Emitter(a, probe=True).emit())
    r = assemble(probe_src, work / "probe.o")
    if r.returncode:
        print(r.stderr[-4000:], file=sys.stderr)
        print("error: probe assembly failed", file=sys.stderr)
        return 2
    raw = {int(m, 16) for m in re.findall(r"SIZE ([0-9A-F]{6})", r.stderr)}
    size_changed = len(raw)

    # ---- build / compare / demote loop
    src = GEN_DIR / "coi.s"
    out = BUILD / "coi.bin"
    result = None
    rounds = 0
    same_size_demoted = 0
    for rounds in range(1, args.max_rounds + 1):
        em = Emitter(a, raw_insns=raw)
        src.write_text(em.emit())
        r = assemble(src, work / "coi.o")
        if r.returncode:
            print(r.stderr[-4000:], file=sys.stderr)
            return 2
        r = link_flat(work / "coi.o", work / "coi.elf", out)
        if r.returncode:
            print(r.stderr[-4000:], file=sys.stderr)
            return 2
        result = compare(rom.data, out.read_bytes())
        if result["identical"]:
            break
        new = set()
        for s, e in result["regions"]:
            for b in range(s, e):
                ia = a.owner.get(b)
                if ia is not None and ia not in raw:
                    new.add(ia)
        if not new:
            break
        same_size_demoted += len(new)
        raw |= new

    rmap_entries = build_map(a, em.L)
    code_ranges = []                     # exact instruction bytes, merged
    for b in sorted(a.owner):
        if code_ranges and code_ranges[-1][1] == b:
            code_ranges[-1][1] = b + 1
        else:
            code_ranges.append([b, b + 1])
    # "regions" are label spans (a label's region runs to the next label and
    # can include trailing data); "code" lists only bytes of traced
    # instructions.
    (BUILD / "coi.map.json").write_text(json.dumps(
        {"regions": rmap_entries, "code": code_ranges}, indent=0))

    # Classify every indirect jump/call site.
    import tomllib
    doc = tomllib.loads((ROOT / "analysis" / "symbols.toml").read_text())
    explained = {e["addr"]: e["note"] for e in doc.get("indirect_site", [])}
    indirect_report = {}
    for site in sorted(set(a.indirect)):
        tabs = [t for t in a.tables.values()
                if t.referenced_from == site or site in t.sites]
        if tabs:
            how = "table " + ", ".join(f"${t.addr:06X}" for t in tabs)
        elif site in explained:
            how = "explained: " + explained[site]
        else:
            how = "unresolved"
        indirect_report[f"{site:06X}"] = how

    code_bytes = len(a.owner)
    st = em.stats
    report = {
        "rom_sha256": rom.sha256,
        "identical": result["identical"],
        "matching_percent": result["matching_percent"],
        "rounds": rounds,
        "instructions": st["insn"],
        "instructions_symbolic": st["insn"] - st["insn_raw"],
        "instructions_raw": st["insn_raw"],
        "raw_due_to_size_change": size_changed,
        "raw_due_to_same_size_reencoding": same_size_demoted,
        "code_bytes": code_bytes,
        "code_percent": 100.0 * code_bytes / len(rom.data),
        "jump_table_bytes": st["table_bytes"],
        "unclassified_data_bytes": st["data_bytes"],
        "jump_tables": {"manual": sum(1 for t in a.tables.values()
                                      if t.source == "manual"),
                        "auto": sum(1 for t in a.tables.values()
                                    if t.source != "manual")},
        "indirect_flow": indirect_report,
        "unresolved_indirect_flow": [k for k, v in indirect_report.items()
                                     if v == "unresolved"],
        "analysis_problems": [[f"{p:06X}", m] for p, m in a.problems],
        "labels": len(em.L.names),
        "function_levels": _function_levels(a),
        "seconds": round(time.time() - t0, 2),
    }
    (BUILD / "disasm_report.json").write_text(json.dumps(report, indent=2))

    if not args.quiet:
        print(render(result, RegionMap(rmap_entries), 10))
        print(f"instructions       {report['instructions']} "
              f"({report['instructions_symbolic']} symbolic, "
              f"{report['instructions_raw']} raw: "
              f"{size_changed} size, {same_size_demoted} same-size)")
        print(f"code bytes         {code_bytes} "
              f"({report['code_percent']:.2f}% of ROM)")
        print(f"jump tables        {report['jump_tables']}")
        unresolved = [k for k, v in indirect_report.items() if v == "unresolved"]
        print(f"indirect sites     {len(indirect_report)} "
              f"({len(unresolved)} unresolved{': ' + ', '.join(unresolved) if unresolved else ''})")
        print(f"analysis problems  {len(a.problems)}")
        print(f"source             {src.relative_to(ROOT)}")
        print(f"time               {report['seconds']}s")
    return 0 if result["identical"] else 1


if __name__ == "__main__":
    sys.exit(main())
