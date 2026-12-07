#!/usr/bin/env python3
"""Play the same scripted input on the native game (native/frontend, `coi
--headless`) and on the reference core from power-on, then compare the
pictures at chosen frames and the sound of the whole run.

    native_vs_reference.py [--frames N] [--script S] [--shot F ...]

S uses the native frontend's syntax ("FIRST+COUNT:BTN+BTN,..."); frame
numbers count frames of time from power-on, load frames included, on both
sides (native/recomp/src/rt.rs, `end_frame`). Native frame F's VBlank reads
the buttons scripted for F; the reference core is given them for its
frame F.

Pictures: pixels compared at the console's 3-bit colour levels; must be
identical. Sound: not expected to be identical (the native YM2612/PSG model
is not bit-exact, and the translated 68000 code is not cycle-timed), so
the report gives measures of agreement: loudness envelope correlation
(50 ms windows), log-spectrum correlation (0.5 s windows) and level per
band, after resampling the native sound to the reference rate.

Needs numpy. Writes NAME.wav / PPM files under build/m7/compare (game
content: never commit). Run with a Python that has numpy, e.g. python3.
"""

import argparse
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
from libretro_host import LibretroHost  # noqa: E402

ROM = ROOT / "Castle of Illusion Starring Mickey Mouse (USA, Europe).md"
COI = ROOT / "native/target/release/coi"
DEFAULT_SCRIPT = ("1000+10:START,1200+10:START,1400+10:START,1600+10:START,"
                  "1800+10:START,2000+10:START,2200+10:START,2600+1400:RIGHT")


def parse_script(s):
    out = []
    for item in filter(None, s.split(",")):
        when, keys = item.split(":")
        f, n = when.split("+")
        out.append((int(f), int(n), keys.split("+")))
    return out


def read_wav(path):
    w = wave.open(str(path))
    d = np.frombuffer(w.readframes(w.getnframes()), dtype="<i2").reshape(-1, 2).astype(float)
    return w.getframerate(), d


def read_ppm(path):
    d = Path(path).read_bytes()
    # P6\n320 224\n255\n
    parts = d.split(b"\n", 3)
    w, h = map(int, parts[1].split())
    return np.frombuffer(parts[3], dtype=np.uint8).reshape(h, w, 3)


def reference_rgb(host):
    data, w, h, pitch = host.frame
    a = np.frombuffer(data, dtype="<u2").reshape(h, pitch // 2)[:, :w].astype(int)
    return np.stack([(a >> 11) << 3, ((a >> 5) & 63) << 2, (a & 31) << 3], axis=2)


def sound_report(native, ref):
    ra, A = native
    rb, B = ref
    a, b = A.mean(axis=1), B.mean(axis=1)
    t = np.arange(int(len(a) * rb / ra)) * ra / rb
    a = np.interp(t, np.arange(len(a)), a)
    n = min(len(a), len(b))
    a, b = a[:n], b[:n]
    win = int(rb * 0.05)

    def env(x):
        return np.sqrt((x[: len(x) // win * win].reshape(-1, win) ** 2).mean(axis=1))

    ea, eb = env(a), env(b)
    print(f"sound: native {len(A) / ra:.2f} s, reference {len(B) / rb:.2f} s; "
          f"peaks {int(np.abs(A).max())} / {int(np.abs(B).max())}")
    print(f"  loudness envelope (50 ms) correlation {np.corrcoef(ea, eb)[0, 1]:.3f}, "
          f"level native/reference {ea.mean() / eb.mean():.2f}")
    seg = int(rb * 0.5)
    cs = []
    for i in range(0, n - seg, seg):
        fa = np.abs(np.fft.rfft(a[i:i + seg] * np.hanning(seg)))[: seg // 4]
        fb = np.abs(np.fft.rfft(b[i:i + seg] * np.hanning(seg)))[: seg // 4]
        if fa.std() > 0 and fb.std() > 0:
            cs.append(np.corrcoef(np.log1p(fa), np.log1p(fb))[0, 1])
    cs = np.array(cs)
    print(f"  log spectrum (0.5 s windows, 0-11 kHz) correlation: median {np.median(cs):.3f}, "
          f"10th percentile {np.percentile(cs, 10):.3f}, min {cs.min():.3f} ({len(cs)} windows)")
    fa, fb = np.abs(np.fft.rfft(a)), np.abs(np.fft.rfft(b))
    fr = np.fft.rfftfreq(n, 1 / rb)
    for lo, hi in ((0, 1000), (1000, 4000), (4000, 11000)):
        m = (fr >= lo) & (fr < hi)
        print(f"  band {lo:5d}-{hi:5d} Hz level native/reference "
              f"{np.sqrt((fa[m] ** 2).sum() / (fb[m] ** 2).sum()):.2f}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--frames", type=int, default=4000)
    ap.add_argument("--script", default=DEFAULT_SCRIPT)
    ap.add_argument("--shot", type=int, action="append", default=None,
                    help="compare the pictures at this frame (repeatable)")
    ap.add_argument("--out", default=str(ROOT / "build/m7/compare"))
    args = ap.parse_args()
    shots = args.shot or [args.frames // 2, args.frames - 100]
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    cmd = [str(COI), "--headless", "--frames", str(args.frames), "--script", args.script,
           "--wav", str(out / "native.wav")]
    for f in shots:
        cmd += ["--shot", f"{f}:{out / f'native_{f}.ppm'}"]
    subprocess.run(cmd, cwd=ROOT, check=True)

    host = LibretroHost(str(ROM))
    script = parse_script(args.script)
    host.audio_capture = []
    pictures = {}
    for f in range(1, args.frames + 1):
        host.run(1, [k for s, c, ks in script if s <= f < s + c for k in ks])
        if f in shots:
            pictures[f] = reference_rgb(host)
    fps, rate = host.av_info()
    with wave.open(str(out / "reference.wav"), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(int(round(rate)))
        w.writeframes(b"".join(host.audio_capture))

    ok = True
    for f in shots:
        a = read_ppm(out / f"native_{f}.ppm").astype(int) >> 5
        b = pictures[f] >> 5
        d = int((a != b).any(axis=2).sum())
        print(f"picture at frame {f}: {d} differing pixels")
        ok &= d == 0
    sound_report(read_wav(out / "native.wav"), read_wav(out / "reference.wav"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
