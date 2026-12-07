//! Sprite replacement end to end: on every snapshot of a recording, each
//! displayed object is replaced by its own original image at 4x (as a
//! sprite pack would hold it); the HD picture must equal the classic one.
//! With --flip the image is stored under the other mirror's key, flipped,
//! to check the flip fallback the same way.
//! usage: coi-sprite-identity ROM REC.snap [--flip] [--every N]
use coi_present::hd::HdImage;
use coi_present::pack::{Asset, Category, Packs};
use coi_present::render_hd::{render, Filter, Options, SpriteStatus};
use coi_present::sprites::{mapping, place, render_mapping, scan};
use coi_present::{compose, console_palette, layers, H, MAX_W};
use coi_recomp::snapshot::{self, Recording};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let flip = a.iter().any(|x| x == "--flip");
    let every: usize = a.iter().position(|x| x == "--every").map_or(1, |i| a[i + 1].parse().unwrap());
    let rom = std::fs::read(&a[1]).unwrap();
    let rec = Recording::load(a[2].as_ref()).unwrap();
    let mut m = coi_recomp::machine(rom);
    let (mut frames, mut bad_frames, mut bad_px, mut objects, mut replaced) = (0, 0, 0usize, 0, 0);
    let mut first_bad = None;
    for i in (1..rec.snapshots.len()).step_by(every) {
        snapshot::load(&mut m, &rec.snapshots[i - 1]);
        let objs = scan(&m);
        snapshot::load(&mut m, &rec.snapshots[i]);
        let pal = console_palette(&m.vdp.cram);
        let mut packs = Packs::default();
        for p in place(&m, &objs) {
            let Some(mp) = mapping(&m.rom, p.obj.table as usize, p.obj.anim, p.obj.frame) else { continue };
            let Some((img, _, _)) = render_mapping(&m.vdp.vram[..], &pal, &mp, p.obj.base) else { continue };
            let mut big = img.enlarge(4);
            if flip {
                for y in 0..big.h {
                    big.px[y * big.w..][..big.w].reverse();
                }
            }
            let hd = HdImage { w: big.w, h: big.h, px: big.px.iter().flatten().copied().collect() };
            let k = if flip { p.flip_key.clone() } else { p.key.clone() };
            packs.sprites.entry(k).or_default().push(Asset { img: hd, scale: 4, stages: None, category: Category::Objects, clip: false, outside_levels: false, silhouette: None });
        }
        let mut o = Options::new(4, Filter::Nearest, &|_| true);
        o.sprites = Some(&objs);
        let mut out = vec![];
        let (_, _, st) = render(&m, &packs, &o, &mut out);
        objects += st.sprites.len();
        replaced += st.sprites.iter().filter(|u| matches!(u.status, SpriteStatus::Replaced | SpriteStatus::Flipped)).count();
        let mut line = [0u32; MAX_W];
        let mut bad = 0;
        for y in 0..H {
            compose(&layers(&m.vdp, y), &pal, &mut line);
            for yy in 0..4 {
                for x in 0..MAX_W * 4 {
                    bad += (out[(y * 4 + yy) * MAX_W * 4 + x] != line[x / 4]) as usize;
                }
            }
        }
        frames += 1;
        if bad > 0 && first_bad.is_none() {
            let (mut x0, mut y0, mut x1, mut y1) = (9999, 9999, 0, 0);
            for y in 0..H {
                compose(&layers(&m.vdp, y), &pal, &mut line);
                for x in 0..MAX_W {
                    if out[(y * 4) * MAX_W * 4 + x * 4] != line[x] {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                }
            }
            println!("snapshot {i}: differing 1x box ({x0},{y0})-({x1},{y1})");
            for u in &st.sprites {
                println!("  {} slot {:04X} type {:02X} {:?} at v ({},{}) size {}x{}", u.key, u.slot, u.ty, u.status, u.obj.vx - 128, u.obj.vy - 128, u.w, u.h);
            }
            for p in place(&m, &objs) {
                println!("  placed {} box ({},{}) {}x{} rank {} matched {}/{}", p.key, p.x0, p.y0, p.w, p.h, p.rank, p.matched, p.expected);
            }
        }
        if bad > 0 {
            bad_frames += 1;
            bad_px += bad;
            first_bad.get_or_insert(i);
        }
    }
    println!("{}{}: {frames} pictures, {objects} placed objects ({replaced} replaced); pictures differing from classic {bad_frames} ({bad_px} output pixels), first at snapshot {first_bad:?}", rec.name, if flip { " (flip)" } else { "" });
    if bad_frames > 0 {
        std::process::exit(1);
    }
}
