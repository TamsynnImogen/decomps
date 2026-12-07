//! Translated routines against the ROM routines, call by call.
//!
//! build/m7/NAME.ROUTINE.cases (tools/trace_analyser/routine_cases.py)
//! holds real game RAM states from the reference runs and the RAM the ROM
//! routine leaves on each, executed on an emulated 68000. Every case
//! whose path is fully translated must produce exactly that RAM; cases
//! that reach an untranslated path are counted and listed, not compared.
//! Needs the user's ROM and the generated case files; without them the
//! test reports and passes.

use coi_assets::rom::Rom;
use coi_gameplay::state::{Game, Ram, RAM_SIZE};
use std::path::{Path, PathBuf};

struct Case {
    frame: u32,
    input: Vec<u8>,
    output: Vec<u8>,
}

fn be32(d: &[u8], p: &mut usize) -> u32 {
    let v = u32::from_be_bytes(d[*p..*p + 4].try_into().unwrap());
    *p += 4;
    v
}

fn apply(d: &[u8], p: &mut usize, ram: &mut [u8]) {
    let n = be32(d, p) as usize;
    for i in 0..n {
        let q = *p + 3 * i;
        let off = u16::from_be_bytes([d[q], d[q + 1]]) as usize;
        ram[off] = d[q + 2];
    }
    *p += 3 * n;
}

fn load(path: &Path) -> Option<Vec<Case>> {
    let d = std::fs::read(path).ok()?;
    assert_eq!(&d[..4], b"COIC", "{}", path.display());
    let mut p = 4;
    assert_eq!(be32(&d, &mut p), 1, "case file version");
    let (_entry, _a0, n) = (be32(&d, &mut p), be32(&d, &mut p), be32(&d, &mut p));
    let mut input = d[p..p + RAM_SIZE].to_vec();
    p += RAM_SIZE;
    let mut cases = Vec::new();
    for _ in 0..n {
        let frame = be32(&d, &mut p);
        apply(&d, &mut p, &mut input);
        let mut output = input.clone();
        apply(&d, &mut p, &mut output);
        cases.push(Case { frame, input: input.clone(), output });
    }
    Some(cases)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Runs `routine` on every case of every case file; reports untranslated
/// paths and panics listing the first mismatching cases.
fn check(routine: &str, run: impl Fn(&mut Game)) {
    let root = root();
    let rom = match Rom::locate(None, &[&root]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let suffix = format!(".{routine}.cases");
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("build/m7"))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.retain(|p| p.to_string_lossy().ends_with(&suffix));
    files.sort();
    if files.is_empty() {
        eprintln!("skipped: no build/m7/*{suffix} (make routine-cases)");
        return;
    }
    let mut failures = Vec::new();
    let (mut total_ok, mut total_skipped, mut total) = (0, 0, 0);
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().trim_end_matches(&suffix).to_string();
        let cases = load(path).expect("readable case file");
        let (mut ok, mut skipped) = (0, std::collections::BTreeMap::<&str, Vec<u32>>::new());
        for c in &cases {
            let mut g = Game::new(Ram::from_bytes(&c.input), &rom.data);
            run(&mut g);
            if let Some(why) = g.untranslated {
                skipped.entry(why).or_default().push(c.frame);
                continue;
            }
            let diffs: Vec<String> = (0..RAM_SIZE)
                .filter(|&i| g.ram.0[i] != c.output[i])
                .map(|i| format!("${:04X}: in {:02X} rom {:02X} rust {:02X}", i, c.input[i], c.output[i], g.ram.0[i]))
                .collect();
            if diffs.is_empty() {
                ok += 1;
            } else {
                failures.push(format!("{name} frame {}: {}", c.frame, diffs.join(", ")));
            }
        }
        let n_skipped: usize = skipped.values().map(Vec::len).sum();
        (total_ok, total_skipped, total) = (total_ok + ok, total_skipped + n_skipped, total + cases.len());
        if n_skipped > 0 || ok + n_skipped < cases.len() {
            eprintln!("{name}: {ok}/{} identical, {n_skipped} untranslated", cases.len());
        }
        for (why, frames) in &skipped {
            eprintln!("  untranslated {why}: {} cases, first frame {}", frames.len(), frames[0]);
        }
    }
    eprintln!("{routine}: {total_ok}/{total} cases identical, {total_skipped} untranslated, {} files", files.len());
    assert!(failures.is_empty(), "{} differing cases; first:\n{}", failures.len(),
            failures.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn player_handler_body_matches_rom() {
    check("player_body", |g| {
        coi_gameplay::player::player_handler_body(g);
    });
}
