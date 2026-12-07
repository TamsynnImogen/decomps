//! The game's sound driver on the Z80 interpreter (coi-sound) against the
//! original: the attract recording (power-on, title, intro, demo play) is
//! run from reset with the sound system enabled, and the YM2612 and PSG
//! register writes are compared with the original's (NAME.sound,
//! `make frame-snapshots`).
//!
//! The streams are not expected to be identical: the translated 68000 code
//! is not cycle-timed, so a command reaches the driver at an estimated
//! point within its frame, and the driver's two timer paths can interleave
//! differently. The thresholds below are the measured agreement (see
//! docs/native-engine-architecture.md, "Sound"), kept as a regression check.
//! Skips without the ROM, the generated code or the recording.

use coi_recomp::snapshot::Recording;
use coi_recomp::sound_log::{agree, load, registers, run_power_on};
use std::path::Path;

#[test]
fn sound_writes_match_the_original() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !coi_recomp::HAVE_TRANSLATION {
        eprintln!("skipped: no translated code (make recomp)");
        return;
    }
    let rom = match coi_assets::rom::Rom::locate(None, &[&root]) {
        Ok(r) => r.data,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let snap = root.join("build/m7/frames/attract.snap");
    let (Ok(rec), Ok(reference)) = (Recording::load(&snap), load(&snap.with_extension("sound"))) else {
        eprintln!("skipped: no build/m7/frames/attract.snap/.sound (make frame-snapshots)");
        return;
    };
    let n = rec.snapshots.len() - 1;
    let got = run_power_on(&rom, &rec, n);
    let last = rec.snapshots[n].frame;
    let a = registers(got.iter().map(|w| (w.0 as i64, w.1, w.2)));
    let b = registers(reference.iter().filter(|w| w.0 <= last).map(|w| (w.0 as i64, w.1, w.3)));
    for (name, psg) in [("YM2612", false), ("PSG", true)] {
        let x: Vec<_> = a.iter().copied().filter(|w| (w.1 == 0x200) == psg).collect();
        let y: Vec<_> = b.iter().copied().filter(|w| (w.1 == 0x200) == psg).collect();
        let g = agree(&x, &y);
        let share = g.matched as f64 / y.len() as f64;
        eprintln!("{name}: {} of {} original writes matched in order ({:.1}%), frame drift {:?}", g.matched, y.len(), share * 100.0, g.drift);
        assert!(y.len() > 50_000, "{name}: recording too short");
        assert!(share > 0.93, "{name}: only {:.1}% of writes matched", share * 100.0);
        assert!(g.drift.0 >= -6 && g.drift.1 <= 6, "{name}: writes drift {:?} frames", g.drift);
        assert!(x.len().abs_diff(y.len()) < y.len() / 200, "{name}: {} native vs {} original writes", x.len(), y.len());
    }
}
