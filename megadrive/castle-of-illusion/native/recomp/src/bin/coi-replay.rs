//! coi-replay NAME.snap [--from K] [--frames N] [--native-player]
//! Replays a recording of the original on the translated code and reports
//! the first difference (tools/trace_analyser/frame_snapshots.py makes the
//! recordings).
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut path = None;
    let (mut from, mut frames, mut native, mut regs, mut power_on) = (0usize, None, false, true, false);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--from" => {
                i += 1;
                from = args[i].parse().unwrap()
            }
            "--frames" => {
                i += 1;
                frames = Some(args[i].parse().unwrap())
            }
            "--native-player" => native = true,
            "--no-regs" => regs = false,
            "--power-on" => power_on = true,
            p => path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let path = path.expect("usage: coi-replay NAME.snap [--from K] [--frames N] [--native-player] [--no-regs]");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rom = coi_assets_rom(&root);
    let rec = coi_recomp::snapshot::Recording::load(&path).unwrap();
    let t = std::time::Instant::now();
    let o = coi_recomp::replay::replay_full(&rom, &rec, from, frames, native, regs, power_on);
    println!(
        "{}: {}/{} frames identical ({} compared, {} with timing-only differences) in {:.2?}",
        rec.name, o.matched, o.total, o.compared, o.timing_only_frames, t.elapsed()
    );
    if let Some((k, f, d)) = o.first_diff {
        println!("first difference at snapshot {k} (libretro frame {f}):");
        for l in d {
            println!("  {l}");
        }
    }
    if let Some(e) = o.error {
        println!("error: {e}");
    }
}

fn coi_assets_rom(root: &std::path::Path) -> Vec<u8> {
    coi_assets::rom::Rom::locate(None, &[root]).expect("ROM").data
}
