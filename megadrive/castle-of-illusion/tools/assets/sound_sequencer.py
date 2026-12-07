#!/usr/bin/env python3
"""Music sequencer model: the notes the Z80 driver plays, from the song
data alone (docs/sound.md, "Sequencer model").

Reproduces, per FM music track, the driver's note-level behaviour
(sub_014B / sub_01EB / loc_03D2):

* one music update per call; a track's duration counter (ix+11) counts
  down and the next element is read when it reaches 0 (first update reads
  the first element);
* note $81-$DF: semitone n = byte - $81 + transpose; FM frequency word =
  table $095D[n % 12] | (n // 12) << 11, plus the detune (ix+16);
* duration: a following byte below $80 sets it (times the song's tempo
  multiplier, 8-bit wrap, sub_02C5), else the previous one is reused; a
  bare duration byte re-strikes the previous note (nothing while no note
  has set a frequency, loc_03D2); rest $80 = no key-on;
* key-on (register $28) unless tied: bit 1 = tie mode ($ED 1) at the
  start of each element, set by $E7 (tie) and $E5 (tie + detune);
* flow: $F6 jump, $F7 loop (slot counters at ix+$28), $F8 call / $F9
  return, $FD jump unless $1C08 (assumed clear: it jumps), $F2/$E3 stop;
  $FA/$FB transpose, $E1 detune; other commands are skipped with their
  parameter counts. $EE (divider) on any track changes the update rate.

* the key-on frequency includes the octave renormalisation of sub_03F9
  and a first modulation step that lands in the key-on update ($F0).

Not modelled (they change the sound, not which notes start when):
volume, voices, pan, modulation after the key-on, note cut (key-off
timing), PSG tracks, sound effects taking over channels.

    sound_sequencer.py SONG_ID [--updates N]    print the note events
"""

from __future__ import annotations

import argparse
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "assets")]

from sound import SoundBank, z2rom, CMD_LEN  # noqa: E402

FM_CHANNELS = (0, 1, 4, 5, 6, 2)      # table $05D3 after the control track
FREQ_TABLE = 0x095D                    # 12 words, Z80 RAM


@dataclass
class Note:
    update: int          # music update at which it starts
    channel: int         # YM2612 channel code as in register $28
    freq: int            # block << 11 | fnum (register $A4/$A0 pair)
    tied: bool           # no key-on


@dataclass
class TrackState:
    ptr: int
    channel: int
    transpose: int
    tempo: int
    is_control: bool = False
    timer: int = 1
    dur: int = 0
    detune: int = 0
    tie_mode: bool = False
    freq: int = 0
    stack: list = field(default_factory=list)
    loops: dict = field(default_factory=dict)
    alive: bool = True
    mod: tuple | None = None      # $F0 parameters (wait, speed, step, count)


class Sequencer:
    def __init__(self, rom: bytes, song_id: int):
        self.rom = rom
        sb = SoundBank(rom)
        s = sb.songs[song_id]
        self.divider_changes: list[tuple[int, int]] = []
        z = s["z80"]
        self.tempo = s["tempo"]
        b = lambda a: rom[z2rom(a)]
        w = lambda a: rom[z2rom(a)] | rom[z2rom(a + 1)] << 8
        self.b, self.w = b, w
        self.freqs = [w(FREQ_TABLE + 2 * i) for i in range(12)]
        self.tracks = []
        for i in range(s["fm"]):
            e = z + 6 + 4 * i
            ch = None if i == 0 else FM_CHANNELS[i - 1]
            tr = b(e + 2)
            self.tracks.append(TrackState(ptr=w(e), channel=ch, transpose=tr - 256 if tr > 127 else tr,
                                          tempo=self.tempo, is_control=(i == 0)))
        self.notes: list[Note] = []
        self.update = 0
        self.diverged: list[tuple] = []   # (update, channel, Z80 address) where modelling stopped

    def _element(self, t: TrackState):
        """sub_01EB: read commands up to the next note/rest/duration."""
        b, w = self.b, self.w
        tied = t.tie_mode
        while True:
            c = b(t.ptr)
            t.ptr += 1
            if c < 0xE0:
                break
            p = t.ptr
            if c == 0xF6:                       # jump
                t.ptr = w(p)
            elif c == 0xF7:                     # loop slot count word
                slot, cnt = b(p), b(p + 1)
                k = t.loops.get(slot, 0) or cnt
                k -= 1
                t.loops[slot] = k
                t.ptr = w(p + 2) if k else p + 4
            elif c == 0xF8:                     # call
                t.stack.append(p + 2)
                t.ptr = w(p)
            elif c == 0xF9:                     # return
                if not t.stack:
                    # Only after a stray jump (song $90's control track,
                    # docs/sound.md): the driver would pop bytes from the
                    # track block's RAM, which this model does not hold.
                    self.diverged.append((self.update, t.channel, t.ptr - 1))
                    t.alive = False
                    return None
                t.ptr = t.stack.pop()
            elif c == 0xFD:                     # jump unless $1C08 (clear)
                t.ptr = w(p)
            elif c == 0xF0:                     # modulation, read in place
                t.mod = tuple(b(p + k) for k in range(4))
                t.ptr = p + 4
                continue
            elif c in (0xF2, 0xE3):             # stop
                t.alive = False
                return None
            else:
                if c == 0xFA:
                    t.transpose = b(p) - 256 if b(p) > 127 else b(p)
                elif c == 0xFB:
                    t.transpose += b(p) - 256 if b(p) > 127 else b(p)
                elif c == 0xE1:
                    t.detune = b(p) - 256 if b(p) > 127 else b(p)
                elif c == 0xE5 and not t.is_control:
                    tied = True
                    t.detune = b(p) - 256 if b(p) > 127 else b(p)
                elif c == 0xE7:
                    tied = True
                elif c == 0xED:
                    t.tie_mode = tied = b(p) == 1
                elif c == 0xEE:
                    self.divider_changes.append((self.update, b(p)))
                n = 1 if c == 0xE5 else CMD_LEN[c]      # $E5: 1 parameter on FM
                if n is None:
                    raise NotImplementedError(f"command ${c:02X} at ${t.ptr - 1:04X}")
                t.ptr = p + n
        kind = "dur" if c < 0x80 else "rest" if c == 0x80 else "note"
        if kind == "note":
            n = c - 0x81 + t.transpose
            t.freq = self.freqs[n % 12] | (n // 12) << 11
        if kind == "dur":
            d = c
        else:
            nxt = b(t.ptr)
            if nxt < 0x80:
                t.ptr += 1
                d = nxt
            else:
                d = None
        if d is not None:
            t.dur = (d * t.tempo) & 0xFF
        t.timer = t.dur
        return kind, tied

    @staticmethod
    def normalise(f: int) -> int:
        """sub_03F9 after adding the detune: keep the F-number in
        $283..$508 by moving a block down ($FA85) or up ($57C)."""
        fnum = f & 0x7FF
        if fnum < 0x283:
            return (f + 0xFA85) & 0xFFFF
        if fnum > 0x508:
            return (f + 0x57C) & 0xFFFF
        return f

    def keyon_freq(self, t: TrackState, tied: bool) -> int:
        """Frequency written before the key-on: base + detune, normalised,
        plus the first modulation step when it lands in this update
        (sub_033D restarts modulation on an untied note, sub_0385 runs in
        the same update: wait and speed both 1)."""
        f = self.normalise((t.freq + t.detune) & 0xFFFF)
        if t.mod and not tied:
            wait, speed, step, _ = t.mod
            if wait == 1 and speed == 1:
                f = (f + (step - 256 if step > 127 else step)) & 0xFFFF
        return f

    def step(self):
        """One music update (control track first, then FM tracks)."""
        for t in self.tracks:
            if not t.alive:
                continue
            t.timer = (t.timer - 1) & 0xFF
            if t.timer:
                continue
            r = self._element(t)
            if r is None or t.is_control:
                continue
            kind, tied = r
            if kind != "rest" and t.freq:       # loc_03D2: no key-on while the frequency is 0
                self.notes.append(Note(self.update, t.channel, self.keyon_freq(t, tied), tied))
        self.update += 1

    def run(self, updates: int):
        for _ in range(updates):
            self.step()
        return self.notes


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("song", type=lambda s: int(s, 16))
    ap.add_argument("--updates", type=int, default=200)
    args = ap.parse_args(argv)
    from common.rom import load_rom
    seq = Sequencer(load_rom().data, args.song)
    for n in seq.run(args.updates):
        print(f"{n.update:5d} ch{n.channel} ${n.freq:04X}{' tie' if n.tied else ''}")


if __name__ == "__main__":
    main()
