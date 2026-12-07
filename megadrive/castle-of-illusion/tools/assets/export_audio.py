#!/usr/bin/env python3
"""Export every song and sound effect as WAV, rendered by the game's own
sound driver in the emulator (docs/sound.md, "Audio export").

    export_audio.py [--out extracted/audio] [--song-seconds 60]
                    [--fx-max-seconds 15] [--only 81 A0 ...]

From the options screen with nothing playing, each id is started the way
PlaySound does it, by writing it to the Z80 mailbox (songs $1C0C, effects
$1C0A) in a save state, and the emulator's audio output is recorded:

* songs ($81-$9F, every id the music table defines): --song-seconds, or
  until 3 s of silence for songs that end (jingles);
* effects ($A0-$C6 and $C8): until 1 s of silence, at most
  --fx-max-seconds.

WAV: 16-bit stereo at the core's rate (44,100 Hz). Leading silence before
the first non-zero sample is trimmed and recorded in the manifest. Same
ROM and core in -> identical files out. The output is the game's audio:
keep it local (extracted/ is git-ignored).

Not exported: loop points (the songs are recorded for a fixed time), and
the stray behaviour of song $90 is recorded as the game plays it.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "trace_analyser"), str(ROOT / "tools" / "assets")]

SONG_MAILBOX = 0x1C0C
FX_MAILBOX = 0x1C0A


def wav_bytes(pcm: bytes, rate: int) -> bytes:
    return (b"RIFF" + struct.pack("<I", 36 + len(pcm)) + b"WAVEfmt " +
            struct.pack("<IHHIIHH", 16, 1, 2, rate, rate * 4, 4, 16) + b"data" + struct.pack("<I", len(pcm)) + pcm)


def quiet(chunk: bytes, level=64) -> bool:
    s = struct.unpack(f"<{len(chunk) // 2}h", chunk)
    return max(map(abs, s), default=0) < level


def record(h, base, mailbox, sid, max_frames, silence_frames):
    st = bytearray(base)
    st[h.z80_state_offset + mailbox] = sid
    h.load_state(bytes(st))
    h.audio_capture = []
    started, still = False, 0
    for f in range(max_frames):
        n = len(h.audio_capture)
        h.run(1, set())
        frame = b"".join(h.audio_capture[n:])
        if quiet(frame):
            still += 1
            if started and silence_frames and still >= silence_frames:
                break
        else:
            started, still = True, 0
    pcm = b"".join(h.audio_capture)
    h.audio_capture = None
    samples = struct.unpack(f"<{len(pcm) // 2}h", pcm)
    first = next((i for i, v in enumerate(samples) if abs(v) >= 64), len(samples)) & ~1
    return pcm[first * 2:], first // 2, f + 1


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", default=str(ROOT / "extracted" / "audio"))
    ap.add_argument("--song-seconds", type=float, default=60)
    ap.add_argument("--fx-max-seconds", type=float, default=15)
    ap.add_argument("--only", nargs="*", default=[])
    args = ap.parse_args(argv)
    from libretro_host import LibretroHost
    from common.rom import load_rom
    from sound import SoundBank
    from sound_runtime_check import options_screen
    rom = load_rom()
    sb = SoundBank(rom.data)
    h = LibretroHost(str(rom.path), workdir=str(ROOT / "build" / "emu"))
    h.calibrate_ram_order()
    options_screen(h)
    h.z80_ram()                       # locate Z80 RAM in the save state
    base = h.save_state()
    fps, rate = h.av_info()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    only = {int(x, 16) for x in args.only}
    manifest = []
    jobs = [("song", s, SONG_MAILBOX, int(args.song_seconds * 60), 180) for s in sorted(sb.songs)] + \
           [("effect", s, FX_MAILBOX, int(args.fx_max_seconds * 60), 60) for s in sorted(sb.effects)]
    for kind, sid, mb, frames, silence in jobs:
        if only and sid not in only:
            continue
        pcm, lead, ran = record(h, base, mb, sid, frames, silence)
        name = f"{kind}_{sid:02X}.wav"
        data = wav_bytes(pcm, int(rate))
        (out / name).write_bytes(data)
        manifest.append(dict(id=f"${sid:02X}", kind=kind, file=name, seconds=round(len(pcm) / 4 / rate, 3),
                             leading_silence_samples=lead, frames_run=ran,
                             sha256=hashlib.sha256(data).hexdigest()))
        print(f"{kind} ${sid:02X}: {len(pcm) / 4 / rate:6.2f} s -> {name}")
    (out / "manifest.json").write_text(json.dumps(dict(rom_sha256=rom.sha256, sample_rate=rate,
                                                       start="Z80 mailbox from the options screen",
                                                       sounds=manifest), indent=1) + "\n")


if __name__ == "__main__":
    main()
