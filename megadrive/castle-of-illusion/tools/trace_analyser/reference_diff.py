#!/usr/bin/env python3
"""Compare a run against a reference recording, frame by frame
(docs/build-and-verify.md, "Reference runs").

    reference_diff.py REFERENCE OTHER [--fields player,cam,...] [--frames N]

Both files use the recording format of reference_runs.py (gzip or plain
JSON lines; the first line is a header). OTHER is typically written by
the native engine replaying the same scenario. For each field it reports
the first frame where the two differ and how many frames differ. Exit
status 1 if any compared field differs.

Fields: gs stage fc seed cam score power tries items inv player objs,
or player.x / player.y / player.vx / player.vy / player.state for parts
of the player record ([type, flags, state, anim, x, y, vx, vy]).
"""

from __future__ import annotations

import argparse
import gzip
import json
import sys

PLAYER_PARTS = {"type": 0, "flags": 1, "state": 2, "anim": 3, "x": 4, "y": 5, "vx": 6, "vy": 7}


def read(path):
    opener = gzip.open if str(path).endswith(".gz") else open
    with opener(path, "rt") as f:
        lines = f.read().splitlines()
    return json.loads(lines[0]), [json.loads(x) for x in lines[1:]]


def value(rec, field):
    if field.startswith("player."):
        return rec["player"][PLAYER_PARTS[field[7:]]]
    return rec.get(field)


def compare(ref, other, fields, frames=None):
    """{field: (first differing frame or None, count of differing frames)}"""
    n = min(len(ref), len(other))
    if frames is not None:
        n = min(n, frames)
    out = {}
    for fld in fields:
        first, count = None, 0
        for i in range(n):
            if value(ref[i], fld) != value(other[i], fld):
                count += 1
                if first is None:
                    first = i
        out[fld] = (first, count)
    return out, n


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("reference")
    ap.add_argument("other")
    ap.add_argument("--fields", default="player.x,player.y,player.vx,player.vy,player.state,cam")
    ap.add_argument("--frames", type=int)
    args = ap.parse_args(argv)
    _, ref = read(args.reference)
    _, oth = read(args.other)
    res, n = compare(ref, oth, args.fields.split(","), args.frames)
    bad = False
    for fld, (first, count) in res.items():
        if first is None:
            print(f"{fld:14s} identical over {n} frames")
        else:
            bad = True
            print(f"{fld:14s} {count} of {n} frames differ; first at frame {first}: "
                  f"{value(ref[first], fld)} vs {value(oth[first], fld)}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
