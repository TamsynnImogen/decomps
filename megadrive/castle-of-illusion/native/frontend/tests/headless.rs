//! Run the viewer headless for a few frames and check its screenshot.
//! Needs the user's ROM (project root or $COI_ROM); skips without it.
use std::path::Path;
use std::process::Command;

#[test]
fn viewer_renders_a_round() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if coi_assets::rom::Rom::locate(None, &[&root]).is_err() {
        eprintln!("skipped: no ROM");
        return;
    }
    let shot = std::env::temp_dir().join(format!("coi-viewer-{}.ppm", std::process::id()));
    let st = Command::new(env!("CARGO_BIN_EXE_coi"))
        .current_dir(&root)
        .args(["--viewer", "--headless", "--level", "1", "--round", "0", "--frames", "120", "--hold-right", "--screenshot"])
        .arg(&shot)
        .status()
        .expect("run coi");
    assert!(st.success());
    let d = std::fs::read(&shot).unwrap();
    std::fs::remove_file(&shot).ok();
    assert!(d.starts_with(b"P6\n320 224\n255\n"));
    let px = &d[15..];
    assert_eq!(px.len(), 320 * 224 * 3);
    let distinct: std::collections::HashSet<&[u8]> = px.chunks(3).collect();
    assert!(distinct.len() > 8, "only {} colours", distinct.len());
}

/// Play the translated game headless from power-on to the intro's first
/// story screen, frame 900 counting load frames (needs the ROM and the
/// generated code; skips without either).
#[test]
fn game_reaches_the_intro_story() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if coi_assets::rom::Rom::locate(None, &[&root]).is_err() || !coi_recomp::HAVE_TRANSLATION {
        eprintln!("skipped: no ROM or no translated code (make recomp)");
        return;
    }
    let shot = std::env::temp_dir().join(format!("coi-game-{}.ppm", std::process::id()));
    let st = Command::new(env!("CARGO_BIN_EXE_coi"))
        .current_dir(&root)
        .args(["--headless", "--frames", "900", "--screenshot"])
        .arg(&shot)
        .status()
        .expect("run coi");
    assert!(st.success());
    let d = std::fs::read(&shot).unwrap();
    std::fs::remove_file(&shot).ok();
    let px = &d[15..];
    assert_eq!(px.len(), 320 * 224 * 3);
    let distinct: std::collections::HashSet<&[u8]> = px.chunks(3).collect();
    assert!(distinct.len() > 16, "only {} colours", distinct.len());
}
