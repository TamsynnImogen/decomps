//! End-to-end geometry check: a template pack (the original art enlarged,
//! as coi-hd-export writes it) must render exactly the classic picture
//! enlarged, whether used as blocks or as sections, at 2x and 4x and at a
//! frame other than the one exported (animation, scrolling). Any error in
//! keys, plane coordinates, level coordinates, flips, priorities, window
//! or animated-tile handling shows up as differing pixels.

use coi_present::export::{export, Style};
use coi_present::pack::Packs;
use coi_present::play::{parse_script, play_to, FOREST_SCRIPT};
use coi_present::render_hd::{render, Filter, Options};
use coi_present::{compose, console_palette, layers, H, MAX_W};
use std::path::Path;

fn classic(m: &coi_recomp::rt::M, s: usize) -> Vec<u32> {
    let pal = console_palette(&m.vdp.cram);
    let mut out = vec![0; MAX_W * s * H * s];
    let mut line = [0u32; MAX_W];
    for y in 0..H {
        compose(&layers(&m.vdp, y), &pal, &mut line);
        for j in 0..s {
            for x in 0..MAX_W * s {
                out[(y * s + j) * MAX_W * s + x] = line[x / s];
            }
        }
    }
    out
}

#[test]
fn template_packs_render_the_classic_picture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let Ok(rom) = std::fs::read(root.join("Castle of Illusion Starring Mickey Mouse (USA, Europe).md")) else {
        eprintln!("skipped: no ROM");
        return;
    };
    let script = parse_script(FOREST_SCRIPT);
    let m = play_to(rom.clone(), 3000, &script);
    let still: Vec<_> = script.iter().filter(|s| s.0 < 3000).map(|&(f, n, b)| (f, n.min(3000 - f), b)).collect();
    let changes = coi_present::play::watch(rom.clone(), 3000, 3512, &still);
    assert!(changes.frames_watched >= 500);
    let other = play_to(rom, 3600, &script);
    let dir = std::env::temp_dir().join(format!("coi-templates-{}", std::process::id()));
    for scale in [2, 4] {
        let pack = dir.join(format!("x{scale}"));
        export(&m, &changes, &pack, scale, Style::Nearest).unwrap();
        // the same art as sections instead of blocks
        let sec = dir.join(format!("x{scale}s"));
        std::fs::create_dir_all(&sec).unwrap();
        let mut man: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pack.join("manifest.json")).unwrap()).unwrap();
        let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(pack.join("metadata.json")).unwrap()).unwrap();
        man["blocks"] = serde_json::json!([]);
        man["sections"] = meta["section_manifest_entries"].clone();
        for d in ["sections", "tiles"] {
            std::os::unix::fs::symlink(pack.join(d), sec.join(d)).unwrap();
        }
        std::fs::write(sec.join("manifest.json"), man.to_string()).unwrap();
        for p in [&pack, &sec] {
            let packs = Packs::load(&[p.clone()]);
            assert!(packs.problems.is_empty(), "{:?}", packs.problems);
            for state in [&m, &other] {
                let mut out = Vec::new();
                let (_, _, st) = render(state, &packs, &Options { scale, filter: Filter::Nearest, enabled: &|_| true }, &mut out);
                assert!(st.original_px * 10 < st.block_px + st.section_px, "art was not used: {st:?}");
                let want = classic(state, scale);
                let differ = out.iter().zip(&want).filter(|(a, b)| a != b).count();
                assert_eq!(differ, 0, "{} at {scale}x: {differ} pixels differ", p.display());
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
