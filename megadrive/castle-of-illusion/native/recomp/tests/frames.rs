//! The translated game against the original, frame by frame: every
//! recording in build/m7/frames (tools/trace_analyser/frame_snapshots.py,
//! `make frame-snapshots`) is replayed from its first snapshot with the
//! recorded input, and every later snapshot must match (registers, work
//! RAM, VRAM, CRAM, VSRAM, VDP registers; timing-only RAM and Z80 RAM
//! excepted, see coi_recomp::snapshot). Skips without the ROM, the
//! generated code (`make recomp`) or the recordings.

use coi_recomp::replay::replay_with;
use coi_recomp::snapshot::Recording;
use std::path::{Path, PathBuf};

fn setup() -> Option<(Vec<u8>, Vec<PathBuf>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !coi_recomp::HAVE_TRANSLATION {
        eprintln!("skipped: no translated code (make recomp)");
        return None;
    }
    let rom = match coi_assets::rom::Rom::locate(None, &[&root]) {
        Ok(r) => r.data,
        Err(e) => {
            eprintln!("skipped: {e}");
            return None;
        }
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("build/m7/frames"))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e == "snap"));
    files.sort();
    if files.is_empty() {
        eprintln!("skipped: no build/m7/frames/*.snap (make frame-snapshots)");
        return None;
    }
    Some((rom, files))
}

fn check(native_player: bool, regs: bool) {
    let Some((rom, files)) = setup() else { return };
    let mut bad = Vec::new();
    let (mut frames, mut timing) = (0, 0);
    for f in &files {
        let rec = Recording::load(f).unwrap();
        let o = replay_with(&rom, &rec, 0, None, native_player, regs);
        frames += o.matched;
        timing += o.timing_only_frames;
        if let Some(e) = o.error {
            bad.push(format!("{}: error after {} frames: {e}", rec.name, o.matched));
        } else if let Some((k, fr, d)) = o.first_diff {
            bad.push(format!("{}: snapshot {k} (frame {fr}) differs:\n  {}", rec.name, d.join("\n  ")));
        } else if o.matched != o.total {
            bad.push(format!("{}: only {}/{} frames reached", rec.name, o.matched, o.total));
        }
    }
    eprintln!("{} recordings, {frames} frames identical ({timing} with timing-only differences)", files.len());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn translated_game_matches_every_recorded_frame() {
    check(false, true);
}

/// With the hand-translated player (coi_gameplay::player) in place of the
/// generated PlayerHandler. Registers are not compared: the hand
/// translation does not reproduce the values the routine leaves in them
/// (nothing in the recordings reads them; RAM and video stay identical).
#[test]
fn native_player_matches_every_recorded_frame() {
    check(true, false);
}

/// The attract recording starts at power-on: run the translated game from
/// reset (boot, SEGA screen, intro, demos) and compare every snapshot,
/// including the first.
#[test]
fn power_on_reproduces_the_attract_recording() {
    let Some((rom, files)) = setup() else { return };
    let Some(f) = files.iter().find(|p| p.file_stem().is_some_and(|s| s == "attract")) else {
        eprintln!("skipped: no attract.snap");
        return;
    };
    let rec = Recording::load(f).unwrap();
    let o = coi_recomp::replay::replay_full(&rom, &rec, 0, None, false, true, true);
    assert!(o.error.is_none(), "{:?}", o.error);
    assert!(o.first_diff.is_none(), "{:?}", o.first_diff);
    assert_eq!(o.matched, rec.snapshots.len());
}
