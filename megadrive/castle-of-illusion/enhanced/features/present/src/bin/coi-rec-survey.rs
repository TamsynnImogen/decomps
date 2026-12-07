//! Lists the segments of recordings (game state, stage, level/round) by
//! loading every snapshot into the machine.
//! usage: coi-rec-survey ROM REC.snap ...
use coi_recomp::snapshot::{self, Recording};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let mut m = coi_recomp::machine(rom);
    for p in &a[2..] {
        let r = Recording::load(p.as_ref()).unwrap();
        let mut seg: Option<(i32, i32, (u16, u16, u16, u16, u16))> = None;
        let mut out = vec![];
        for s in &r.snapshots {
            snapshot::load(&mut m, s);
            let k = (m.ram.u16(0xF300), m.ram.u16(0xFF42), m.ram.u16(0xFF44), m.ram.u16(0xFF46), m.ram.u16(0xF40A));
            match &mut seg {
                Some((_, last, kk)) if *kk == k => *last = s.frame,
                _ => {
                    if let Some(x) = seg.take() { out.push(x) }
                    seg = Some((s.frame, s.frame, k));
                }
            }
        }
        out.extend(seg);
        println!("{} ({} snapshots):", r.name, r.snapshots.len());
        for (f0, f1, (gs, st, lv, rd, demo)) in out.iter().filter(|x| x.1 - x.0 >= 5) {
            println!("  {f0:5}-{f1:5} state ${gs:02X} stage {st:2} level {lv} round {rd} demo {demo}");
        }
    }
}
