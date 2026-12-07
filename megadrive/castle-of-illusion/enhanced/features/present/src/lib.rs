//! Enhanced presentation built on the faithful machine's VDP state: the
//! picture's layers per pixel (planes, window, sprites, with priorities),
//! so an enhanced renderer can replace a layer (HD planes, wider views,
//! 24-bit palettes) while sprites, scrolling and priorities stay the
//! game's. The layer logic follows native/recomp/src/render.rs (the
//! faithful renderer, verified against the original's pictures); this copy
//! adds the per-layer output, and the faithful one stays untouched
//! (AGENTS.md rule 6).

pub mod hd;
pub mod export;
pub mod pack;
pub mod play;
pub mod enhance;
pub mod render_hd;
pub mod sprites;
pub mod validate;

use coi_recomp::vdp::Vdp;

pub const H: usize = 224;
pub const MAX_W: usize = 320;

/// One layer's pixel: colour index 0-63 (index 0 of a palette line is
/// transparent), the priority bit, and for plane A whether it came from
/// the window.
#[derive(Clone, Copy, Default, Debug)]
pub struct Px {
    pub c: u8,
    pub pri: bool,
    pub window: bool,
}

impl Px {
    pub fn opaque(self) -> bool {
        self.c & 15 != 0
    }
}

/// The layers of one line, and the scroll used per pixel.
pub struct Line {
    pub width: usize,
    pub b: [Px; MAX_W],
    pub a: [Px; MAX_W],
    pub s: [Px; MAX_W],
    /// For each sprite pixel, the position in the sprite link list (0 =
    /// first visited, frontmost) of the sprite that drew it.
    pub s_rank: [u8; MAX_W],
    /// Bit r set: the sprite at link rank r was drawn on this line (on
    /// it, within the per-line limit, not masked by an x = 0 sprite).
    pub s_drawn: u128,
    /// Plane coordinates of each pixel (x, y) for planes A and B.
    pub a_xy: [(u16, u16); MAX_W],
    pub b_xy: [(u16, u16); MAX_W],
    pub blank_left: bool,
    pub display: bool,
    pub backdrop: u8,
}

fn vram_w(v: &Vdp, a: usize) -> u16 {
    let a = a & 0xFFFE;
    u16::from_be_bytes([v.vram[a], v.vram[a + 1]])
}

fn tile_px(v: &Vdp, tile: usize, col: usize, row: usize) -> u8 {
    let b = v.vram[(tile * 32 + row * 4 + col / 2) & 0xFFFF];
    if col & 1 == 0 {
        b >> 4
    } else {
        b & 15
    }
}

fn name_px(v: &Vdp, entry: u16, px: usize, py: usize) -> Px {
    let (mut col, mut row) = (px & 7, py & 7);
    if entry & 0x0800 != 0 {
        col = 7 - col;
    }
    if entry & 0x1000 != 0 {
        row = 7 - row;
    }
    let p = tile_px(v, (entry & 0x7FF) as usize, col, row);
    Px { c: (((entry >> 13) & 3) as u8) << 4 | p, pri: entry & 0x8000 != 0, window: false }
}

/// Plane sizes in pixels (width, height) from register 16.
pub fn plane_size(v: &Vdp) -> (usize, usize) {
    let size = |s: u8| match s & 3 {
        0 => 32,
        1 => 64,
        _ => 128,
    };
    (size(v.reg[16]) * 8, size(v.reg[16] >> 4) * 8)
}

pub fn layers(v: &Vdp, y: usize) -> Box<Line> {
    let r = &v.reg;
    let h40 = r[12] & 0x81 != 0;
    let w = if h40 { 320 } else { 256 };
    let mut l = Box::new(Line {
        width: w,
        b: [Px::default(); MAX_W],
        a: [Px::default(); MAX_W],
        s: [Px::default(); MAX_W],
        s_rank: [0; MAX_W],
        s_drawn: 0,
        a_xy: [(0, 0); MAX_W],
        b_xy: [(0, 0); MAX_W],
        blank_left: r[0] & 0x20 != 0,
        display: r[1] & 0x40 != 0,
        backdrop: r[7] & 0x3F,
    });
    if !l.display {
        return l;
    }
    let (pw, ph) = plane_size(v);
    let a_base = ((r[2] as usize) & 0x38) << 10;
    let b_base = ((r[4] as usize) & 0x07) << 13;
    let win_base = if h40 { ((r[3] as usize) & 0x3C) << 10 } else { ((r[3] as usize) & 0x3E) << 10 };
    let win_w = if h40 { 64 } else { 32 };
    let hs_base = ((r[13] as usize) & 0x3F) << 10;
    let hs_addr = hs_base
        + match r[11] & 3 {
            0 => 0,
            1 => (y & 7) * 4,
            2 => (y & !7) * 4,
            _ => y * 4,
        };
    let hs_a = (vram_w(v, hs_addr) & 0x3FF) as usize;
    let hs_b = (vram_w(v, hs_addr + 2) & 0x3FF) as usize;
    let col_vs = r[11] & 4 != 0;
    let win_v = {
        let pos = (r[18] & 0x1F) as usize * 8;
        if r[18] & 0x80 != 0 {
            y >= pos
        } else {
            y < pos
        }
    };
    let win_hpos = (r[17] & 0x1F) as usize * 16;
    let win_right = r[17] & 0x80 != 0;
    let xy = |hs: usize, vs: usize, x: usize| ((x + pw * 4 - hs) % pw, (y + vs) % ph);
    for x in 0..w {
        let (va, vb) = if col_vs {
            let c = (x / 16) * 2;
            (v.vsram[c.min(39)] as usize, v.vsram[(c + 1).min(39)] as usize)
        } else {
            (v.vsram[0] as usize, v.vsram[1] as usize)
        };
        let (bx, by) = xy(hs_b, vb & 0x3FF, x);
        l.b_xy[x] = (bx as u16, by as u16);
        l.b[x] = name_px(v, vram_w(v, b_base + ((by / 8) * (pw / 8) + bx / 8) * 2), bx, by);
        let in_win = win_v || if win_right { x >= win_hpos } else { x < win_hpos };
        if in_win {
            let mut p = name_px(v, vram_w(v, win_base + ((y / 8) * win_w + x / 8) * 2), x, y);
            p.window = true;
            l.a[x] = p;
        } else {
            let (ax, ay) = xy(hs_a, va & 0x3FF, x);
            l.a_xy[x] = (ax as u16, ay as u16);
            l.a[x] = name_px(v, vram_w(v, a_base + ((ay / 8) * (pw / 8) + ax / 8) * 2), ax, ay);
        }
    }
    // sprites
    let mut drawn = [false; MAX_W];
    let sat = if h40 { ((r[5] as usize) & 0x7E) << 9 } else { ((r[5] as usize) & 0x7F) << 9 };
    let (max_sprites, max_line, max_dots) = if h40 { (80, 20, 320) } else { (64, 16, 256) };
    let (mut link, mut on_line, mut dots, mut masked) = (0usize, 0, 0, false);
    for rank in 0..max_sprites {
        let e = sat + link * 8;
        let sy = (vram_w(v, e) & 0x3FF) as i32 - 128;
        let sz = v.vram[(e + 2) & 0xFFFF];
        let next = (v.vram[(e + 3) & 0xFFFF] & 0x7F) as usize;
        let attr = vram_w(v, e + 4);
        let sx_raw = (vram_w(v, e + 6) & 0x1FF) as i32;
        let (sw, sh) = (((sz >> 2) & 3) as i32 + 1, (sz & 3) as i32 + 1);
        let yy = y as i32;
        if yy >= sy && yy < sy + sh * 8 {
            if on_line == max_line {
                break;
            }
            on_line += 1;
            if sx_raw == 0 && on_line > 1 {
                masked = true;
            }
            if !masked {
                l.s_drawn |= 1u128 << rank;
            }
            let sx = sx_raw - 128;
            let mut row = yy - sy;
            if attr & 0x1000 != 0 {
                row = sh * 8 - 1 - row;
            }
            for c in 0..sw * 8 {
                if dots >= max_dots {
                    break;
                }
                dots += 1;
                if masked {
                    continue;
                }
                let x = sx + c;
                if x < 0 || x >= w as i32 || drawn[x as usize] {
                    continue;
                }
                let cc = if attr & 0x0800 != 0 { sw * 8 - 1 - c } else { c };
                let tile = (attr & 0x7FF) as usize + (cc / 8) as usize * sh as usize + (row / 8) as usize;
                let p = tile_px(v, tile, (cc & 7) as usize, (row & 7) as usize);
                if p != 0 {
                    drawn[x as usize] = true;
                    l.s_rank[x as usize] = rank as u8;
                    l.s[x as usize] = Px { c: (((attr >> 13) & 3) as u8) << 4 | p, pri: attr & 0x8000 != 0, window: false };
                }
            }
        }
        link = next;
        if link == 0 || link >= max_sprites {
            break;
        }
    }
    l
}

/// The faithful picture of a line from its layers and a 64-entry palette
/// (0x00RRGGBB): same result as render::render_line with the console's
/// colours, used to check this copy against the faithful renderer.
pub fn compose(l: &Line, pal: &[u32; 64], out: &mut [u32]) {
    let bg = pal[l.backdrop as usize];
    for x in 0..MAX_W {
        if !l.display || x >= l.width || (l.blank_left && x < 8) {
            out[x] = bg;
            continue;
        }
        let order = [(l.s[x], true), (l.a[x], true), (l.b[x], true), (l.s[x], false), (l.a[x], false), (l.b[x], false)];
        out[x] = order.iter().find(|(p, hi)| p.pri == *hi && p.opaque()).map_or(bg, |(p, _)| pal[p.c as usize]);
    }
}

/// The console's colours (render::rgb) for a CRAM.
pub fn console_palette(cram: &[u16; 64]) -> [u32; 64] {
    let mut p = [0u32; 64];
    for (o, &c) in p.iter_mut().zip(cram) {
        *o = coi_recomp::render::rgb(c);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use coi_recomp::snapshot::{self, Recording};
    use std::path::Path;

    /// The layer copy composes to exactly the faithful renderer's picture.
    #[test]
    fn layers_compose_to_the_faithful_picture() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let Ok(rec) = Recording::load(&root.join("build/m7/frames/forest_run.snap")) else {
            eprintln!("skipped: no recording (make frame-snapshots)");
            return;
        };
        let rom = match std::fs::read(root.join("Castle of Illusion Starring Mickey Mouse (USA, Europe).md")) {
            Ok(r) => r,
            Err(_) => return,
        };
        let mut m = coi_recomp::machine(rom);
        for s in rec.snapshots.iter().step_by(97) {
            snapshot::load(&mut m, s);
            let pal = console_palette(&m.vdp.cram);
            for y in 0..H {
                let mut want = [0u32; MAX_W];
                coi_recomp::render::render_line(&m.vdp, y, &mut want);
                let mut got = [0u32; MAX_W];
                compose(&layers(&m.vdp, y), &pal, &mut got);
                assert_eq!(got, want, "frame {} line {y}", s.frame);
            }
        }
    }
}
