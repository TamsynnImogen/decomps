#!/usr/bin/env python3
"""Compare a rebuilt image against the reference ROM.

Reports sizes, hashes, the first differing offset, contiguous differing
regions, the matching percentage and (with --map) which labelled region each
difference falls in.

Usage:
    compare.py REFERENCE CANDIDATE [--map build/coi.map.json] [--json]
               [--max-regions N]
Exit status: 0 identical, 1 different, 2 usage/IO error.
"""

from __future__ import annotations

import argparse
import bisect
import hashlib
import json
import sys
import zlib
from pathlib import Path


def _hashes(b: bytes) -> dict:
    return {"sha256": hashlib.sha256(b).hexdigest(),
            "sha1": hashlib.sha1(b).hexdigest(),
            "crc32": f"{zlib.crc32(b) & 0xFFFFFFFF:08x}"}


def diff_regions(ref: bytes, cand: bytes, merge_gap: int = 0):
    """Contiguous [start, end) regions where bytes differ (over the common
    length), plus a trailing region if the sizes differ. Regions separated
    by at most `merge_gap` equal bytes are merged."""
    n = min(len(ref), len(cand))
    regions = []
    i = 0
    while i < n:
        if ref[i] != cand[i]:
            j = i + 1
            while j < n and ref[j] != cand[j]:
                j += 1
            if regions and i - regions[-1][1] <= merge_gap:
                regions[-1][1] = j
            else:
                regions.append([i, j])
            i = j
        else:
            i += 1
    if len(ref) != len(cand):
        regions.append([n, max(len(ref), len(cand))])
    return [tuple(r) for r in regions]


def compare(ref: bytes, cand: bytes) -> dict:
    regions = diff_regions(ref, cand)
    n = max(len(ref), len(cand))
    common = min(len(ref), len(cand))
    differing = sum(1 for i in range(common) if ref[i] != cand[i])
    differing += n - common
    return {
        "reference": {"size": len(ref), **_hashes(ref)},
        "candidate": {"size": len(cand), **_hashes(cand)},
        "identical": ref == cand,
        "size_match": len(ref) == len(cand),
        "first_difference": regions[0][0] if regions else None,
        "differing_bytes": differing,
        "matching_percent": 100.0 * (n - differing) / n if n else 100.0,
        "regions": regions,
    }


class RegionMap:
    """Sorted list of labelled ranges: [{start, end, name, kind}, ...]."""

    def __init__(self, entries):
        self.entries = sorted(entries, key=lambda e: e["start"])
        self.starts = [e["start"] for e in self.entries]

    @classmethod
    def load(cls, path):
        return cls(json.loads(Path(path).read_text())["regions"])

    def lookup(self, addr):
        i = bisect.bisect_right(self.starts, addr) - 1
        if i >= 0 and addr < self.entries[i]["end"]:
            return self.entries[i]
        return None

    def overlapping(self, start, end):
        out = []
        i = max(0, bisect.bisect_right(self.starts, start) - 1)
        while i < len(self.entries) and self.entries[i]["start"] < end:
            e = self.entries[i]
            if e["end"] > start:
                out.append(e)
            i += 1
        return out


def render(result: dict, rmap: RegionMap | None, max_regions: int) -> str:
    r, c = result["reference"], result["candidate"]
    out = [f"reference  {r['size']:>8} bytes  sha256 {r['sha256']}",
           f"candidate  {c['size']:>8} bytes  sha256 {c['sha256']}"]
    if result["identical"]:
        out.append("IDENTICAL (100.000% match)")
        return "\n".join(out)
    out.append(f"DIFFERENT: {result['differing_bytes']} bytes differ, "
               f"{result['matching_percent']:.3f}% match, "
               f"{len(result['regions'])} region(s)")
    if not result["size_match"]:
        out.append("size mismatch")
    out.append(f"first difference at ${result['first_difference']:06X}")
    for start, end in result["regions"][:max_regions]:
        line = f"  ${start:06X}-${end - 1:06X} ({end - start} bytes)"
        if rmap:
            names = [f"{e['name']}[{e['kind']}]"
                     for e in rmap.overlapping(start, end)[:4]]
            if names:
                line += "  in " + ", ".join(names)
        out.append(line)
    extra = len(result["regions"]) - max_regions
    if extra > 0:
        out.append(f"  ... {extra} more region(s)")
    return "\n".join(out)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("reference")
    ap.add_argument("candidate")
    ap.add_argument("--map")
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--max-regions", type=int, default=20)
    args = ap.parse_args(argv)
    try:
        ref = Path(args.reference).read_bytes()
        cand = Path(args.candidate).read_bytes()
    except OSError as e:
        print(f"error: {e}", file=sys.stderr)
        return 2
    result = compare(ref, cand)
    rmap = RegionMap.load(args.map) if args.map else None
    if args.json:
        if rmap:
            result["region_owners"] = [
                [e["name"] for e in rmap.overlapping(s, e2)]
                for s, e2 in result["regions"]]
        print(json.dumps(result, indent=2))
    else:
        print(render(result, rmap, args.max_regions))
    return 0 if result["identical"] else 1


if __name__ == "__main__":
    sys.exit(main())
