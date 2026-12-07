#!/usr/bin/env python3
"""Music sequencer model: the notes the Z80 driver plays, from the song
data alone (docs/sound.md, "Sequencer model").

Reproduces the driver's note-level behaviour for FM and PSG music tracks
(sub_014B / sub_01EB / loc_03D2 / loc_0DAF):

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
* the control track (first FM entry) reads every byte below $E0 as a
  duration (sub_097C);
* flow: $F6 jump, $F7 loop (slot counters at ix+$28), $F8 call / $F9
  return, $FD jump unless $1C08 (assumed clear: it jumps), $F2/$E3 stop;
  $FA/$FB transpose, $E1 detune; other commands are skipped with their
  parameter counts. $EE (divider) on any track changes the update rate.

* the key-on frequency includes the octave renormalisation of sub_03F9
  and a first modulation step that lands in the key-on update ($F0).

* PSG tracks: the tone (table $08C1 + detune, then modulation, sub_0385)
  written on every update (loc_0DD0) except the first update of a rest
  without envelope flag (sub_0EB7; $EF sets ix+8 bit 7 on PSG) and the
  update where the note cut ($E8, ix+30/31) expires (loc_0ECE).

Not modelled: volumes and envelopes, voices, pan, FM frequency writes
after the key-on, key-off timing, PSG noise, sound effects taking over
channels.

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
PSG_TABLE = 0x08C1                     # PSG periods, one word per semitone
PSG_CHANNELS = (0x80, 0xA0, 0xC0)      # table $05E1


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
    is_psg: bool = False
    env8: int = 0                 # ix+8: PSG envelope voice (bit 7 after $EF)
    rest_silent: bool = False     # bit 4: this element is a rest with no write
    m_wait: int = 0               # modulation counters ix+36..39, offset ix+34
    m_speed: int = 0
    m_step: int = 0
    m_count: int = 0
    m_off: int = 0
    cut: int = 0                  # ix+31: note cut time ($E8 n * tempo)
    cut_left: int = 0             # ix+30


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
        base = z + 6 + 4 * s["fm"]
        for i in range(s["psg"]):
            e = base + 6 * i
            tr = b(e + 2)
            self.tracks.append(TrackState(ptr=w(e), channel=PSG_CHANNELS[i], transpose=tr - 256 if tr > 127 else tr,
                                          tempo=self.tempo, is_psg=True, env8=b(e + 5)))
        self.psg_freqs = [w(PSG_TABLE + 2 * i) for i in range(70)]
        self.tones: list[tuple] = []      # (update, latch byte, data byte) PSG tone writes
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
                elif c == 0xE5 and not t.is_control and not t.is_psg:
                    tied = True
                    t.detune = b(p) - 256 if b(p) > 127 else b(p)
                elif c == 0xEF and t.is_psg:
                    t.env8 = 0x80                   # TrkVoice, PSG branch
                elif c == 0xE7:
                    tied = True
                elif c == 0xED:
                    t.tie_mode = tied = b(p) == 1
                elif c == 0xE8:
                    t.cut = t.cut_left = (b(p) * t.tempo) & 0xFF
                elif c == 0xEE:
                    self.divider_changes.append((self.update, b(p)))
                n = (2 if t.is_psg else 1) if c == 0xE5 else CMD_LEN[c]   # $E5: 1 on FM, 2 on PSG
                if n is None:
                    raise NotImplementedError(f"command ${c:02X} at ${t.ptr - 1:04X}")
                t.ptr = p + n
        if t.is_control:
            # sub_097C: on the control track every byte below $E0 is a
            # duration (loc_0982 -> loc_0298), $80-$DF included.
            t.dur = (c * t.tempo) & 0xFF
            t.timer = t.dur
            return "dur", tied
        kind = "dur" if c < 0x80 else "rest" if c == 0x80 else "note"
        if kind == "note":
            n = c - 0x81 + t.transpose
            t.freq = self.psg_freqs[n] if t.is_psg else self.freqs[n % 12] | (n // 12) << 11
        # sub_0EB7: a rest sets bit 4 (nothing written this update) unless
        # tied or, on PSG, the envelope flag ix+8 bit 7 is set
        t.rest_silent = kind == "rest" and not tied and not (t.is_psg and t.env8 & 0x80)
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
        if not tied:
            t.cut_left = t.cut            # $02AF: ix+30 = ix+31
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

    def mod_restart(self, t: TrackState):
        """sub_033D."""
        p0, p1, p2, p3 = t.mod
        t.m_wait, t.m_speed, t.m_step, t.m_count, t.m_off = p0, p1, p2, p3 >> 1, 0

    def mod_apply(self, t: TrackState, hl: int) -> int:
        """sub_0385: one modulation update on the frequency hl. (The
        count reload reads the parameters through iy, which the driver
        only sets in the speed branch; the model uses the track's own.)"""
        if not t.mod:
            return hl
        t.m_wait = (t.m_wait - 1) & 0xFF
        if t.m_wait:
            return hl
        t.m_wait = 1
        t.m_speed = (t.m_speed - 1) & 0xFF
        if t.m_speed == 0:
            t.m_speed = t.mod[1]
            st = t.m_step - 256 if t.m_step > 127 else t.m_step
            t.m_off = (t.m_off + st) & 0xFFFF
        out = (hl + t.m_off) & 0xFFFF
        t.m_count = (t.m_count - 1) & 0xFF
        if t.m_count == 0:
            t.m_count = t.mod[3]
            t.m_step = (-t.m_step) & 0xFF
        return out

    def psg_write(self, t: TrackState):
        """loc_0DD0: tone of a PSG track as the two bytes written."""
        hl = self.mod_apply(t, (t.freq + t.detune) & 0xFFFF)
        l, h = hl & 0xFF, hl >> 8
        x = (l & 0xF0) | h
        self.tones.append((self.update, (l & 0x0F) | t.channel, ((x >> 4) | (x << 4)) & 0xFF))

    def step(self):
        """One music update (control track first, then FM tracks)."""
        for t in self.tracks:
            if not t.alive:
                continue
            t.timer = (t.timer - 1) & 0xFF
            if t.timer:
                if t.is_psg:
                    # loc_0DC4: note cut counts down; when it expires the
                    # channel is silenced (loc_0ECE) and no tone is written
                    if t.cut_left:
                        t.cut_left -= 1
                        if t.cut_left == 0:
                            continue
                    self.psg_write(t)          # every other sustained update
                continue
            r = self._element(t)
            if r is None or t.is_control:
                continue
            kind, tied = r
            if t.is_psg:
                if t.rest_silent:
                    continue
                if t.mod and not tied:
                    self.mod_restart(t)
                self.psg_write(t)
                continue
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
