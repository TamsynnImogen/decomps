//! The renderer against the original's picture: for every picture stored
//! with the recordings (frame_snapshots.py --video), the frame drawn from
//! the snapshot taken in the same libretro frame must be identical at the
//! MD's colour depth. Skips without recordings.

use coi_recomp::render::{self, H, MAX_W};
use coi_recomp::snapshot::{self, Recording};
use std::path::Path;

/// Pictures where the original differs for a timing reason the renderer
/// does not model: (recording, frame, why).
const KNOWN: &[(&str, i32, &str)] = &[(
    "attract",
    4879,
    "10 pixels of a plane tile on lines 104-105: the frame's logic still ran when \
     those lines were displayed, so the original shows the tile before its update",
)];

#[test]
fn rendered_pictures_match_the_original() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/m7/frames");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.retain(|p: &std::path::PathBuf| p.extension().is_some_and(|e| e == "video"));
    files.sort();
    if files.is_empty() {
        eprintln!("skipped: no build/m7/frames/*.video (make frame-snapshots)");
        return;
    }
    let mut m = coi_recomp::machine(Vec::new());
    let mut out = vec![0u32; MAX_W * H];
    let (mut ok, mut known, mut bad) = (0, 0, Vec::new());
    for vf in &files {
        let rec = Recording::load(&vf.with_extension("snap")).unwrap();
        let by_frame: std::collections::HashMap<i32, &snapshot::Snapshot> =
            rec.snapshots.iter().map(|s| (s.frame, s)).collect();
        for (f, w, h, px) in snapshot::load_video(vf).unwrap() {
            let Some(s) = by_frame.get(&f) else { continue };
            snapshot::load(&mut m, s);
            let mut width = 0;
            for y in 0..h.min(H) {
                width = render::render_line(&m.vdp, y, &mut out[y * MAX_W..(y + 1) * MAX_W]);
            }
            let n = if width != w { w * h } else { snapshot::picture_diff(&out, w, h, &px) };
            if n == 0 {
                ok += 1;
            } else if KNOWN.iter().any(|k| k.0 == rec.name && k.1 == f) {
                known += 1;
            } else {
                bad.push(format!("{} frame {f}: {n} pixels differ", rec.name));
            }
        }
    }
    eprintln!("{ok} pictures identical, {known} known differences");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
