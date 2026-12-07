//! How many drawn sprite pixels are explained by the objects' frames
//! (colour match at the predicted place), using the object list of the
//! same frame or of the frame before.
//! usage: coi-sprite-check ROM REC.snap
use coi_present::sprites::{original, scan};
use coi_present::{console_palette, layers, H};
use coi_recomp::snapshot::{self, Recording};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let rec = Recording::load(a[2].as_ref()).unwrap();
    let mut m = coi_recomp::machine(rom);
    let mut prev = vec![];
    let (mut tot, mut same, mut before) = (0usize, 0usize, 0usize);
    for s in &rec.snapshots {
        snapshot::load(&mut m, s);
        let now = scan(&m);
        let pal = console_palette(&m.vdp.cram);
        let imgs = |list: &Vec<coi_present::sprites::ObjFrame>| list.iter().filter_map(|o| original(&m, &pal, o).map(|(i, org)| (i, org, o.vx - 128, o.vy - 128))).collect::<Vec<_>>();
        let (a_, b_) = (imgs(&now), imgs(&prev));
        for y in 0..H {
            let l = layers(&m.vdp, y);
            for x in 0..l.width {
                if !l.s[x].opaque() {
                    continue;
                }
                tot += 1;
                let c = pal[l.s[x].c as usize];
                let hit = |set: &Vec<(coi_present::export::Img, (i32, i32), i32, i32)>| set.iter().any(|(i, org, sx, sy)| {
                    let (ix, iy) = (x as i32 - sx + org.0, y as i32 - sy + org.1);
                    ix >= 0 && iy >= 0 && (ix as usize) < i.w && (iy as usize) < i.h && { let p = i.px[iy as usize * i.w + ix as usize]; p[3] != 0 && ((p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32) == c }
                });
                same += hit(&a_) as usize;
                before += hit(&b_) as usize;
            }
        }
        prev = now;
    }
    println!("{}: {tot} sprite pixels; explained by this frame's objects {:.2}%, by the previous frame's {:.2}%", rec.name, 100.0 * same as f64 / tot as f64, 100.0 * before as f64 / tot as f64);
}
