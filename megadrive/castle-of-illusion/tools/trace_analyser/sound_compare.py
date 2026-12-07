#!/usr/bin/env python3
"""Compare the sequencer model (tools/assets/sound_sequencer.py) with the
chip writes the game makes (sound_log.py).

From the log: the music clock is the timer A reload (register $27 written
with bit 4 set, sub_00AD); each key-on (register $28 with operator bits
set) is taken with its channel, its timer-A tick and the channel's
frequency word at that moment ($A4+ch high, $A0+ch low).

From the model: key-ons (untied notes) with their music update and
frequency. Update u falls on timer-A tick t0 + (sum of the divider $1C17
in force after each earlier update); $EE changes the divider during an
update, effective for the wait that follows. t0 is fitted from the first
key-on.

    sound_compare.py --index 0 --seconds 30
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets"), str(ROOT / "tools" / "trace_analyser")]


def log_keyons(writes):
    """[(timer A tick, channel, freq)] for FM key-ons in a capture."""
    latch = [0, 0]
    freq_hi = {}
    freq = {}
    tick = 0
    out = []
    for _, chip, port, val in writes:
        if chip != "fm":
            continue
        if port in (0, 2):
            latch[port >> 1] = val
            continue
        reg, bank = latch[port >> 1], port >> 1
        if bank == 0 and reg == 0x27 and val & 0x10:
            tick += 1
        elif bank == 0 and reg == 0x28 and val & 0xF0:
            ch = val & 7
            out.append((tick, ch, freq.get(ch)))
        elif 0xA4 <= reg <= 0xA6:
            freq_hi[(bank, reg & 3)] = val
        elif 0xA0 <= reg <= 0xA2:
            ch = (reg & 3) | (bank << 2)
            freq[ch] = freq_hi.get((bank, reg & 3), 0) << 8 | val
    return out


def log_tones(writes):
    """[(timer A tick, latch byte, data byte)]: PSG tone writes (a tone
    latch byte followed by a data byte), with the timer-A tick."""
    latch = [0, 0]
    tick = 0
    out = []
    pending = None
    for _, chip, port, val in writes:
        if chip == "fm":
            if port in (0, 2):
                latch[port >> 1] = val
            elif port == 1 and latch[0] == 0x27 and val & 0x10:
                tick += 1
            continue
        if val & 0x90 == 0x80:
            pending = val
        elif not val & 0x80 and pending is not None:
            out.append((tick, pending, val))
            pending = None
        else:
            pending = None
    return out


def update_ticks(changes, n, initial=1):
    """Timer-A tick of each music update, relative to update 0."""
    div, k, out, t = initial, 0, [], 0
    for u in range(n):
        out.append(t)
        while k < len(changes) and changes[k][0] == u:
            div = changes[k][1]
            k += 1
        t += div
    return out


def compare(writes, song_id, rom):
    from sound_sequencer import Sequencer
    log = log_keyons(writes)
    if not log:
        return dict(log=0)
    seq = Sequencer(rom, song_id)
    span = log[-1][0] + 1
    notes = [n for n in seq.run(span) if not n.tied]
    tick_of = update_ticks(seq.divider_changes, seq.update + 1)
    first = notes[0]
    t0 = next(t for t, ch, f in log if ch == first.channel) - tick_of[first.update]
    model = sorted((t0 + tick_of[n.update], n.channel, n.freq) for n in notes)
    model = [m for m in model if m[0] <= log[-1][0]]
    logs = sorted(log)
    last_tick = log[-1][0]
    # Model writes before the capture began are dropped (song $81 is the
    # options-screen music: selecting entry 0 does not restart it, so its
    # capture starts mid-song and t0 is negative).
    mt = sorted((t0 + tick_of[u], a, b) for u, a, b in seq.tones if 0 < t0 + tick_of[u] <= last_tick)
    lt = [x for x in log_tones(writes) if x[0] <= last_tick]
    psg_first = next((i for i, (a, b) in enumerate(zip(mt, lt)) if a != b), None)
    same = sum(1 for a, b in zip(model, logs) if a == b)
    first_diff = next((i for i, (a, b) in enumerate(zip(model, logs)) if a != b), None)
    return dict(log=len(logs), model=len(model), matching_prefix=first_diff if first_diff is not None else min(len(model), len(logs)),
                equal=same, t0=t0, diverged=seq.diverged,
                psg_log=len(lt), psg_model=len(mt), psg_prefix=psg_first if psg_first is not None else min(len(mt), len(lt)),
                psg_diff=None if psg_first is None else (mt[psg_first], lt[psg_first]),
                diff=None if first_diff is None else (model[first_diff], logs[first_diff]))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--index", type=int, action="append")
    ap.add_argument("--seconds", type=float, default=30)
    args = ap.parse_args(argv)
    import sound_log
    from common.rom import load_rom
    rom = load_rom().data
    ids = rom[sound_log.SOUND_TEST_IDS:sound_log.SOUND_TEST_IDS + 25]
    host = None
    for i in args.index or range(25):
        w, host = sound_log.capture(i, int(args.seconds * 60), host)
        r = compare(w, ids[i], rom)
        print(f"{i:2d} ${ids[i]:02X}: {r}", flush=True)


if __name__ == "__main__":
    main()
