//! Runs a recording from power-on with the sound CPU enabled and compares
//! the sound-chip writes (YM2612 and PSG, in order) with the original's
//! (NAME.sound from frame_snapshots.py).
//!
//! usage: coi-sound-check ROM RECORDING.snap [--frames N] [--dump A:B]
//! (CTX=n shows more context at a difference; COI_DEBUG_BOOT=1 reports
//! load lengths, native against original)

use coi_recomp::snapshot::Recording;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: coi-sound-check ROM RECORDING.snap [--frames N]");
        std::process::exit(2);
    }
    let rom = std::fs::read(&args[1]).expect("ROM");
    let snap = PathBuf::from(&args[2]);
    let frames: Option<usize> = args.iter().position(|a| a == "--frames").map(|i| args[i + 1].parse().unwrap());
    let rec = Recording::load(&snap).expect("recording");
    let reference = coi_recomp::sound_log::load(&snap.with_extension("sound")).expect("NAME.sound");
    let n = frames.unwrap_or(rec.snapshots.len() - 1).min(rec.snapshots.len() - 1);
    let got = coi_recomp::sound_log::run_power_on(&rom, &rec, n);
    let last_frame = rec.snapshots[n].frame;
    let refw: Vec<_> = reference.iter().filter(|w| w.0 <= last_frame).collect();
    let mut same = 0;
    while same < got.len() && same < refw.len() && (got[same].1, got[same].2) == (refw[same].1, refw[same].3) {
        same += 1;
    }
    println!("{}: {} writes natively, {} in the original up to frame {}", rec.name, got.len(), refw.len(), last_frame);
    println!("identical prefix: {same} writes");
    if same < got.len().min(refw.len()) {
        let show = |i: usize| {
            format!(
                "  #{i}: native vblank {} port {:03X} value {:02X} | original frame {} port {:03X} value {:02X}",
                got[i].0, got[i].1, got[i].2, refw[i].0, refw[i].1, refw[i].3
            )
        };
        for i in same.saturating_sub(3)..(same + 4).min(got.len().min(refw.len())) {
            println!("{}", show(i));
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--dump") {
        let (a, b) = args[i + 1].split_once(':').unwrap();
        let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
        for (j, w) in got.iter().enumerate().take(b.min(got.len())).skip(a) {
            println!("  native #{j}: vblank {} port {:03X} value {:02X}", w.0, w.1, w.2);
        }
    }
    // Register writes (address latch + data folded together) without the
    // timer registers $24-$27: the driver re-arms timers A and B from two
    // interrupt-like paths whose interleaving depends on exact timing.
    let music = |v: &mut dyn Iterator<Item = (i64, u16, u8)>| {
        let mut latch = [0u8; 2];
        let mut out = Vec::new();
        for (t, p, val) in v {
            if p == 0x200 {
                out.push((t, 0x200u16, 0u8, val));
            } else if p & 1 == 0 {
                latch[((p >> 1) & 1) as usize] = val;
            } else {
                let part = ((p >> 1) & 1) as usize;
                let r = latch[part];
                if part == 0 && (0x24..=0x27).contains(&r) {
                    continue;
                }
                out.push((t, part as u16, r, val));
            }
        }
        out
    };
    let ma = music(&mut got.iter().map(|w| (w.0 as i64, w.1, w.2)));
    let mb = music(&mut refw.iter().map(|w| (w.0 as i64, w.1, w.3)));
    let mut k = 0;
    while k < ma.len() && k < mb.len() && (ma[k].1, ma[k].2, ma[k].3) == (mb[k].1, mb[k].2, mb[k].3) {
        k += 1;
    }
    let drift = ma.iter().zip(&mb).take(k).map(|(a, b)| a.0 - b.0).fold((i64::MAX, i64::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
    println!("register writes without timers: {} native, {} original, identical prefix {k} (native VBlank - original frame: {}..{})", ma.len(), mb.len(), drift.0, drift.1);
    if k < ma.len().min(mb.len()) {
        for i in k.saturating_sub(2)..(k + 4).min(ma.len().min(mb.len())) {
            println!("  #{i}: native vb {} {:03X}:{:02X}={:02X} | original fr {} {:03X}:{:02X}={:02X}", ma[i].0, ma[i].1, ma[i].2, ma[i].3, mb[i].0, mb[i].1, mb[i].2, mb[i].3);
        }
    }
    // each chip's stream on its own
    for (name, psg) in [("YM2612", false), ("PSG", true)] {
        let a: Vec<_> = ma.iter().filter(|w| (w.1 == 0x200) == psg).collect();
        let b: Vec<_> = mb.iter().filter(|w| (w.1 == 0x200) == psg).collect();
        let mut k = 0;
        while k < a.len() && k < b.len() && (a[k].1, a[k].2, a[k].3) == (b[k].1, b[k].2, b[k].3) {
            k += 1;
        }
        println!("{name}: {} native, {} original, identical prefix {k}", a.len(), b.len());
        if k < a.len().min(b.len()) {
            for i in k.saturating_sub(2)..(k + std::env::var("CTX").map_or(3, |v| v.parse().unwrap())).min(a.len().min(b.len())) {
                println!("  #{i}: native fr {} {:03X}:{:02X}={:02X} | original fr {} {:03X}:{:02X}={:02X}", a[i].0, a[i].1, a[i].2, a[i].3, b[i].0, b[i].1, b[i].2, b[i].3);
            }
        }
    }
    let ma = coi_recomp::sound_log::registers(got.iter().map(|w| (w.0 as i64, w.1, w.2)));
    let mb = coi_recomp::sound_log::registers(refw.iter().map(|w| (w.0 as i64, w.1, w.3)));
    for (name, psg) in [("YM2612", false), ("PSG", true)] {
        let a: Vec<_> = ma.iter().copied().filter(|w| (w.1 == 0x200) == psg).collect();
        let b: Vec<_> = mb.iter().copied().filter(|w| (w.1 == 0x200) == psg).collect();
        let g = coi_recomp::sound_log::agree(&a, &b);
        println!(
            "{name} aligned: {} matched in order, {} only native, {} only original, frame drift {}..{}",
            g.matched, g.native_only, g.original_only, g.drift.0, g.drift.1
        );
    }
    // order-insensitive per-port tally: are the same writes made overall?
    let tally = |v: &mut dyn Iterator<Item = (u16, u8)>| {
        let mut m = std::collections::BTreeMap::new();
        for k in v {
            *m.entry(k).or_insert(0usize) += 1;
        }
        m
    };
    let a = tally(&mut got.iter().map(|w| (w.1, w.2)));
    let b = tally(&mut refw.iter().map(|w| (w.1, w.3)));
    let diff: usize = a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>().iter().map(|k| a.get(k).copied().unwrap_or(0).abs_diff(b.get(k).copied().unwrap_or(0))).sum();
    println!("multiset difference: {diff} writes");
}
