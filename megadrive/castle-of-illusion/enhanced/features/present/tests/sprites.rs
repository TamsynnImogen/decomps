//! Sprite replacement end to end, during real play: the stage 0-0 bot
//! (pad input only) runs, jumping, through the start of the stage; every
//! frame each displayed object is replaced by its own original image at
//! 4x. The HD picture must equal the classic picture, and every sprite
//! pixel the VDP draws must belong to an object (so it can be replaced).
//! Covers draw order, priorities, mirroring, and frames the game draws
//! past an animation's list (Mickey's frozen jump frame).

use coi_present::hd::HdImage;
use coi_present::pack::{Asset, Category, Packs};
use coi_present::play::{drive, StageBot};
use coi_present::render_hd::{render, Filter, Options};
use coi_present::sprites::{mapping, place, render_mapping, scan};
use coi_present::{compose, console_palette, layers, H, MAX_W};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

#[test]
fn objects_replaced_by_their_originals_give_the_classic_picture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let Ok(rom) = std::fs::read(root.join("Castle of Illusion Starring Mickey Mouse (USA, Europe).md")) else {
        eprintln!("skipped: no ROM");
        return;
    };
    let res = Rc::new(RefCell::new((0usize, 0usize, 0usize, 0usize)));
    let r2 = res.clone();
    let mut bot = StageBot::new();
    let mut prev = vec![];
    drive(rom, move |m, f| {
        if f > 2700 {
            return None;
        }
        if f >= 2280 && f % 2 == 0 && m.ram.u16(0xF300) == 0x0E {
            let pal = console_palette(&m.vdp.cram);
            let mut packs = Packs::default();
            for p in place(m, &prev) {
                let mp = mapping(&m.rom, p.obj.table as usize, p.obj.anim, p.obj.frame).unwrap();
                if let Some((img, _, _)) = render_mapping(&m.vdp.vram[..], &pal, &mp, p.obj.base) {
                    let big = img.enlarge(4);
                    let hd = HdImage { w: big.w, h: big.h, px: big.px.iter().flatten().copied().collect() };
                    packs.sprites.entry(p.key.clone()).or_default().push(Asset { img: hd, scale: 4, stages: None, category: Category::Objects, clip: false, outside_levels: false, silhouette: None });
                }
            }
            let mut o = Options::new(4, Filter::Nearest, &|_| true);
            o.sprites = Some(&prev);
            let mut out = vec![];
            let (_, _, st) = render(m, &packs, &o, &mut out);
            let mut line = [0u32; MAX_W];
            let mut bad = 0;
            for y in 0..H {
                compose(&layers(&m.vdp, y), &pal, &mut line);
                for x in 0..MAX_W * 4 {
                    bad += (out[y * 4 * MAX_W * 4 + x] != line[x / 4]) as usize;
                }
            }
            let mut r = r2.borrow_mut();
            r.0 += 1;
            r.1 += bad;
            r.2 += st.unowned_sprite_px;
            r.3 += st.sprites.iter().filter(|u| u.key == "m021E33n0040").count();
        }
        prev = scan(m);
        Some(bot.step(m, f))
    });
    let (frames, bad, unowned, jump) = *res.borrow();
    assert!(frames > 150, "{frames} frames checked");
    assert!(jump > 0, "the frozen jump frame was never drawn");
    assert_eq!((bad, unowned), (0, 0), "{frames} frames");
}
