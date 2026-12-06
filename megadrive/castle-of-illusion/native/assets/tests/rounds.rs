//! Static round reconstruction matches tools/assets/render_round.py
//! (execute=False) for every round and both planes (hashes of RGB rows in
//! tests/data/rounds_golden.txt). Needs the user's ROM; skips without it.
use coi_assets::{rom::Rom, rounds, sha256};
use std::path::Path;

#[test]
fn planes_match_python_static_renderer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rom = match Rom::locate(None, &[&root]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let mut n = 0;
    for line in include_str!("data/rounds_golden.txt").lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (lv, r): (usize, usize) = (f[0].parse().unwrap(), f[1].parse().unwrap());
        let plane = if f[2] == "a" { rounds::Plane::A } else { rounds::Plane::B };
        let s = rounds::build(&rom.data, lv, r).expect("build");
        let img = rounds::render_plane(&rom.data, &s, plane, 0);
        assert_eq!((img.width.to_string(), img.height.to_string()), (f[3].to_string(), f[4].to_string()), "{line}");
        let rgb: Vec<u8> = img.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        assert_eq!(sha256::hex(&sha256::sha256(&rgb)), f[5], "{lv}-{r} plane {}", f[2]);
        n += 1;
    }
    assert_eq!(n, 58);
}
