//! Every inventoried block decoded by the Rust ports must hash the same as
//! the Python tools' output (tests/data/golden.txt). Needs the user's ROM
//! ($COI_ROM or the project root); without it the test reports and passes.
use coi_assets::{compression, palette, rom::Rom, sha256};
use std::path::Path;

#[test]
fn matches_python_tools() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rom = match Rom::locate(None, &[&root]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let golden = include_str!("data/golden.txt");
    let mut n = 0;
    for line in golden.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let addr = usize::from_str_radix(f[0], 16).unwrap();
        let base = u16::from_str_radix(f[2], 16).unwrap();
        let (consumed, size): (usize, usize) = (f[3].parse().unwrap(), f[4].parse().unwrap());
        let (bytes, used) = match f[1] {
            "nemesis" => compression::nemesis(&rom.data, addr).unwrap(),
            "enigma" => {
                let (w, used) = compression::enigma(&rom.data, addr, base).unwrap();
                (w.iter().flat_map(|v| v.to_be_bytes()).collect(), used)
            }
            "palette" => {
                let (e, used) = palette::sparse(&rom.data, addr).unwrap();
                let mut m = std::collections::BTreeMap::new();
                for (i, c) in e {
                    m.insert(i, c);
                }
                (m.iter().flat_map(|(i, c)| [*i, (c >> 8) as u8, *c as u8]).collect(), used)
            }
            other => panic!("format {other}"),
        };
        assert_eq!((used, bytes.len()), (consumed, size), "{} at ${addr:06X}", f[1]);
        assert_eq!(sha256::hex(&sha256::sha256(&bytes)), f[5], "{} at ${addr:06X}", f[1]);
        n += 1;
    }
    assert_eq!(n, 261);
}
