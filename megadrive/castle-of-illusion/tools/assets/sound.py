#!/usr/bin/env python3
"""Sound data parser: songs, sound effects, track sequences and FM voices.

Formats are read from the Z80 driver (addresses are Z80 addresses in the
driver as LoadZ80Driver $079EE0 loads it; see docs/sound.md):

* Z80 $8000-$FFFF is a 32 KiB window on the 68000 ROM. The bank comes
  from the mailbox defaults (Z80MailboxInit, $1C00): $1C00/$1C01 =
  $07,$00 selects ROM $070000 (sequence data, tables); $1C0D/$1C0E =
  $07,$80 selects ROM $078000 (music voices, sub_044B and sub_0C63).
* Bank header (rst $20 with c = 0, 2, 4, 6): priority table, $C8 effect
  table, music table, $A0 effect table.
* Song header (sub_0532): voice table, FM count (the first is a control
  track at $1C40), PSG count, tempo multiplier, unused byte, then 4-byte
  FM entries (pointer, transpose, volume) and 6-byte PSG entries (pointer,
  transpose, volume, modulation flag, envelope voice).
* Effect header (loc_05F0): voice table, tempo multiplier, track count,
  then 6-byte entries (flags, channel, pointer, transpose, volume).
* Sequence bytes (sub_01EB): $00-$7F duration; $80 rest, $81-$DF note,
  each optionally followed by a duration; $E0-$FF commands through
  TrackCommandTable ($09AD), parameter counts in CMD_LEN.
* Voice (sub_04B6, sub_0C63): 25 bytes, register order $B0, $30-$8C
  (DT/MUL, AR, D1R, D2R, SL/RR, operators 1 3 2 4), then 4 TL bytes.

    sound.py      print songs, effects, problems and byte coverage
"""

from __future__ import annotations

import argparse
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

SEQ_BANK = 0x070000          # $1C00/$1C01 defaults
VOICE_BANK = 0x078000        # $1C0D/$1C0E defaults
Z80_BLOCKS = ((0x0000, 0x0784B0, 0xEF0), (0x0F00, 0x0793A0, 0x880),
              (0x1900, 0x079C20, 0x2C0))
VOICE_SIZE = 25

# Parameter bytes after each command $E0-$FF (handler at TrackCommandTable
# entry; handlers return through TrackCmdReturnA/B, which skip one byte).
# None: channel dependent or control flow, handled in walk().
CMD_LEN = {
    0xE0: 1,  # pan/AMS/FMS bits into $B4 (sub_0C49)
    0xE1: 1,  # detune, ix+$10
    0xE2: 1,  # $1C19
    0xE3: 0,  # silence channel and stop track (end)
    0xE4: 5,  # PSG envelope parameters -> ix+$11..$15
    0xE5: None,  # FM: tie + detune (1); PSG: skipped (2)
    0xE6: 1,  # FM volume (attenuation) add
    0xE7: 0,  # tie next note
    0xE8: 1,  # note cut time, ix+$1E/$1F
    0xE9: 2,  # LFO ($22) then AMS/FMS bits into $B4
    0xEA: 2,  # timer A value ($1C05, $1C04)
    0xEB: 1,  # queue a sound command ($1C09)
    0xEC: 1,  # PSG volume add
    0xED: 1,  # 1: tie mode on, else off
    0xEE: 1,  # music divider ($1C16/$1C17)
    0xEF: 1,  # voice (FM) or envelope from voice (PSG)
    0xF0: 4,  # modulation: parameters read in place
    0xF1: 1,  # volume set
    0xF2: 0,  # stop track (end)
    0xF3: 1,  # PSG noise mode
    0xF4: 1,  # queue music ($1C0C)
    0xF5: 1,  # timer A add
    0xF6: None,  # jump (word)
    0xF7: None,  # loop: slot, count, target word
    0xF8: None,  # call (word)
    0xF9: None,  # return
    0xFA: 1,  # transpose set
    0xFB: 1,  # transpose add
    0xFC: 1,  # fade/pause control (may stop the track at run time)
    0xFD: None,  # if $1C08: clear and skip, else jump (word)
    0xFE: 4,  # FM3 special mode operator frequencies
    0xFF: 1,  # ix+$19 (volume base)
}


def z2rom(z: int, bank: int = SEQ_BANK) -> int:
    if z >= 0x8000:
        return bank + z - 0x8000
    for base, rom, n in Z80_BLOCKS:
        if base <= z < base + n:
            return rom + z - base
    raise ValueError(f"Z80 ${z:04X} is not loaded RAM or the bank window")


@dataclass
class Track:
    z80: int
    kind: str                    # "fm", "psg", "control"
    owner: str
    ranges: list = field(default_factory=list)   # (lo, hi) ROM
    voices: set = field(default_factory=set)
    notes: int = 0
    calls: set = field(default_factory=set)


class SoundBank:
    def __init__(self, rom: bytes):
        self.rom = rom
        self.ranges: list[tuple[int, int, str]] = []
        self.songs: dict[int, dict] = {}
        self.effects: dict[int, dict] = {}
        self.tracks: dict[tuple[int, str], Track] = {}
        self.problems: list[str] = []
        self.starts: set[int] = set()     # ROM addresses where an element starts
        self.inner: set[int] = set()      # ROM addresses inside an element
        self.stray: list[tuple[int, int, str]] = []   # jumps into headers
        self.parse()
        bad = self.starts & self.inner
        if bad:
            self.problems.append(f"{len(bad)} element starts fall inside another element, "
                                 f"first ${min(bad):06X}")

    def w(self, z, bank=SEQ_BANK):
        p = z2rom(z, bank)
        return self.rom[p] | self.rom[p + 1] << 8

    def b(self, z, bank=SEQ_BANK):
        return self.rom[z2rom(z, bank)]

    def mark(self, z, n, what, bank=SEQ_BANK):
        p = z2rom(z, bank)
        self.ranges.append((p, p + n, what))

    # ------------------------------------------------------------ headers
    def parse(self):
        prio, fx_c8, music, fx_a0 = (self.w(0x8000 + 2 * i) for i in range(4))
        self.mark(0x8000, 8, "bank header (4 table pointers)")
        self.tables = dict(priority=prio, music=music, fx_a0=fx_a0, fx_c8=fx_c8)
        # ids $81-$CF: one priority byte each (sub_087B)
        self.mark(prio, 0xCF - 0x81 + 1, "effect priority table ($81-$CF)")
        self.mark(music, 2 * 31, "music table ($81-$9F)")
        for i in range(31):
            p = self.w(music + 2 * i)
            if p:
                self.song(0x81 + i, p)
        self.mark(fx_a0, 2 * 39, "effect table ($A0-$C6)", bank=SEQ_BANK)
        for i in range(39):
            self.effect(0xA0 + i, self.w(fx_a0 + 2 * i))
        # $C7-$CF: loc_05E7 subtracts $C8, so only $C8 (index 0) is valid;
        # the table holds one entry.
        self.mark(fx_c8, 2, "effect table ($C8)")
        self.effect(0xC8, self.w(fx_c8))
        self.music_voices()

    def song(self, sid, z):
        voices = self.w(z)
        nfm, npsg, tempo, spare = (self.b(z + k) for k in (2, 3, 4, 5))
        self.mark(z, 6 + 4 * nfm + 6 * npsg, f"song ${sid:02X} header")
        s = dict(z80=z, voices=voices, fm=nfm, psg=npsg, tempo=tempo, spare=spare, tracks=[])
        p = z + 6
        for i in range(nfm):
            kind = "control" if i == 0 else "fm"
            s["tracks"].append(self.walk(self.w(p), kind, f"song ${sid:02X}"))
            p += 4
        for i in range(npsg):
            t = self.walk(self.w(p), "psg", f"song ${sid:02X}")
            t.voices.add(self.b(p + 5))
            s["tracks"].append(t)
            p += 6
        self.songs[sid] = s

    def effect(self, sid, z):
        voices = self.w(z)
        tempo, n = self.b(z + 2), self.b(z + 3)
        e = dict(z80=z, voices=voices, tempo=tempo, tracks=[], channels=[])
        if (z, "fxhdr") not in self.tracks:
            self.mark(z, 4 + 6 * n, f"effect ${sid:02X} header")
            self.tracks[(z, "fxhdr")] = None
        for i in range(n):
            q = z + 4 + 6 * i
            flags, ch = self.b(q), self.b(q + 1)
            kind = "psg" if ch & 0x80 else "fm"
            e["channels"].append(ch)
            e["tracks"].append(self.walk(self.w(q + 2), kind, f"effect ${sid:02X}", flags=flags))
        used = set().union(*(t.voices for t in e["tracks"] if t.kind == "fm")) if e["tracks"] else set()
        for v in sorted(used):
            if (voices + VOICE_SIZE * v, "voice") not in self.tracks:
                self.tracks[(voices + VOICE_SIZE * v, "voice")] = None
                self.mark(voices + VOICE_SIZE * v, VOICE_SIZE, f"effect ${sid:02X} voice {v}")
        self.effects[sid] = e

    def music_voices(self):
        used = set()
        for s in self.songs.values():
            for t in s["tracks"]:
                if t.kind in ("fm", "psg"):
                    used |= t.voices
        self.music_voice_count = max(used) + 1
        for v in range(self.music_voice_count):
            self.ranges.append((VOICE_BANK + VOICE_SIZE * v, VOICE_BANK + VOICE_SIZE * (v + 1),
                                f"music voice {v}" + ("" if v in used else " (unused)")))
        self.music_voices_used = used

    # ------------------------------------------------------------ tracks
    def element(self, a, b):
        """Record one sequence element (note, duration or command with its
        parameters) at Z80 [a, b)."""
        self.starts.add(z2rom(a))
        self.inner.update(z2rom(x) for x in range(a + 1, b))

    def follow(self, src, tgt, owner, todo):
        """Queue a jump/call/loop target unless it lands in a header: then
        the data is not a sequence there and the jump is reported."""
        r = z2rom(tgt)
        if any(lo <= r < hi for lo, hi, w in self.ranges if "header" in w):
            self.stray.append((src, tgt, owner))
        else:
            todo.append(tgt)

    def walk(self, z, kind, owner, flags=0x80) -> Track:
        key = (z, kind)
        if key in self.tracks:
            return self.tracks[key]
        t = Track(z, kind, owner)
        self.tracks[key] = t
        if flags & 0x20:
            self.problems.append(f"{owner}: track flags ${flags:02X} set bit 5 (note+detune form)")
        todo, seen = [z], set()
        while todo:
            p = todo.pop()
            if p in seen:
                continue
            seen.add(p)
            start = p
            while True:
                if p != start:
                    self.element(e0, p)
                e0 = p
                c = self.b(p)
                if c < 0xE0:
                    p += 1
                    if kind != "control" and c >= 0x80:
                        if c > 0x80:
                            t.notes += 1
                        if self.b(p) < 0x80:
                            p += 1
                    continue
                if c in (0xE3, 0xF2):
                    p += 1
                    break
                if c == 0xF9:
                    p += 1
                    break
                if c == 0xF6:
                    self.follow(p, self.w(p + 1), owner, todo)
                    p += 3
                    break
                if c == 0xF7:
                    self.follow(p, self.w(p + 3), owner, todo)
                    p += 5
                    continue
                if c == 0xF8:
                    tgt = self.w(p + 1)
                    t.calls.add(tgt)
                    self.follow(p, tgt, owner, todo)
                    p += 3
                    continue
                if c == 0xFD:
                    self.follow(p, self.w(p + 1), owner, todo)
                    p += 3
                    continue
                if c == 0xE5:
                    p += 3 if kind == "psg" else 2
                    continue
                if c == 0xEF:
                    t.voices.add(self.b(p + 1))
                p += 1 + CMD_LEN[c]
            self.element(e0, p)
            lo, hi = z2rom(start), z2rom(p - 1) + 1
            t.ranges.append((lo, hi))
            self.ranges.append((lo, hi, f"{owner} {kind} track ${z:04X}"))
        return t


def unreferenced_sequences(sb: SoundBank, lo=SEQ_BANK, hi=VOICE_BANK):
    """Gaps in the sequence bank that parse as an FM sequence filling the
    gap exactly (ending in a return/stop/jump at the last byte): unused
    sequence data. Walks a throwaway copy, so `sb` is unchanged."""
    out = []
    pos = lo
    for l, h in merged(sb.ranges) + [[hi, hi]]:
        if l > pos and pos < hi:
            probe = SoundBank.__new__(SoundBank)
            probe.__dict__.update(rom=sb.rom, ranges=list(sb.ranges), tracks={}, problems=[],
                                  starts=set(), inner=set(), stray=[])
            t = probe.walk(pos - SEQ_BANK + 0x8000, "fm", "probe")
            if merged([(a, b) for a, b in t.ranges]) == [[pos, min(l, hi)]]:
                out.append((pos, min(l, hi)))
        pos = max(pos, h)
    return out


def merged(ranges):
    out = []
    for lo, hi, *_ in sorted(ranges):
        if out and lo <= out[-1][1]:
            out[-1][1] = max(out[-1][1], hi)
        else:
            out.append([lo, hi])
    return out


def main(argv=None):
    from common.rom import load_rom
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.parse_args(argv)
    sb = SoundBank(load_rom().data)
    for sid, s in sorted(sb.songs.items()):
        print(f"song ${sid:02X} @${s['z80']:04X} fm={s['fm']} psg={s['psg']} tempo={s['tempo']} "
              f"notes={sum(t.notes for t in s['tracks'])}")
    for sid, e in sorted(sb.effects.items()):
        print(f"effect ${sid:02X} @${e['z80']:04X} ch={['%02X' % c for c in e['channels']]}")
    print("music voices:", sb.music_voice_count, "used:", sorted(sb.music_voices_used))
    for src, tgt, owner in sb.stray:
        print(f"stray jump: {owner} at ${src:04X} -> ${tgt:04X} (inside a header; not followed)")
    for p in sb.problems:
        print("problem:", p)
    for lo, hi in unreferenced_sequences(sb):
        print(f"unreferenced sequence ${lo:06X}-${hi:06X} (parses to the gap end exactly)")
    regions = [(SEQ_BANK, 0x0784B0, "sound banks"), (0x0793A0, 0x079C20, "Z80 $0F00 block"),
               (0x079C20, 0x079EE0, "Z80 $1900 block")]
    m = merged(sb.ranges)
    for lo, hi, name in regions:
        cov = sum(max(0, min(h, hi) - max(l, lo)) for l, h in m)
        print(f"{name}: ${lo:06X}-${hi:06X} {hi - lo} bytes, {cov} parsed")
        pos = lo
        for l, h in m:
            if h <= lo or l >= hi:
                continue
            if l > pos:
                print(f"   gap ${pos:06X}-${l:06X} ({l - pos})")
            pos = max(pos, h)
        if pos < hi:
            print(f"   gap ${pos:06X}-${hi:06X} ({hi - pos})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
