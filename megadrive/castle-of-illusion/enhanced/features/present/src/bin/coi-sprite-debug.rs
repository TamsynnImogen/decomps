//! Prints, at one frame of the stage 0-0 bot run, the sprite table and the
//! objects of the frame before with their expected pieces (debugging aid).
//! usage: coi-sprite-debug ROM FRAME
use coi_present::play::{drive, StageBot};
use coi_present::sprites::{mapping, place, sat_entries, scan};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&a[1]).unwrap();
    let at: u64 = a[2].parse().unwrap();
    let mut bot = StageBot::new();
    let mut prev = vec![];
    drive(rom, move |m, f| {
        if f == at {
            for e in sat_entries(&m.vdp.vram[..], &m.vdp.reg[..]) {
                println!("SAT rank {:2} y {:03X} size {:X} tile {:04X} x {:03X}", e.0, e.1, e.2, e.3, e.4);
            }
            for o in &prev {
                let o: &coi_present::sprites::ObjFrame = o;
                println!("obj slot {:04X} type {:02X} anim {} frame {} base {:04X} v ({:X},{:X}) key {}", o.slot, o.ty, o.anim, o.frame, o.base, o.vx, o.vy, o.key());
                if let Some(mp) = mapping(&m.rom, o.table as usize, o.anim, o.frame) {
                    for p in &mp.pieces {
                        let (dx, tile) = if mp.mirrored { (-(p.dx as i32 + p.w()), (p.tile ^ 0x800).wrapping_add(o.base)) } else { (p.dx as i32, p.tile.wrapping_add(o.base)) };
                        println!("   expect y {:03X} size {:X} tile {:04X} x {:03X}", (o.vy + p.dy as i32) & 0x3FF, p.size & 15, tile, (o.vx + dx) & 0x1FF);
                    }
                }
            }
            for p in place(m, &prev) {
                println!("placed {} rank {} matched {}/{}", p.key, p.rank, p.matched, p.expected);
            }
            return None;
        }
        if f + 3 >= at {
            let r = |a: u16| m.ram.u16(a);
            println!("frame {f}: player type {:04X} flags {:02X} table {:08X} anim {:02X} frame {:02X} x {:04X} y {:04X}; frames counter {} gs {:02X}", r(0xDC00), m.ram.u8(0xDC02), m.ram.u32(0xDC06), m.ram.u8(0xDC0A), m.ram.u8(0xDC0B), r(0xDC10), r(0xDC14), m.frames, r(0xF300));
        }
        prev = scan(m);
        Some(bot.step(m, f))
    });
}
