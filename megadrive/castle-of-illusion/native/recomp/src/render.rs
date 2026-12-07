//! The picture: planes A and B, the window and sprites drawn from the VDP
//! state (vdp.rs), line by line, with the line interrupt (HBlank,
//! $00D4C6) taken between lines when the game enables it (the raster
//! scene of GameState $10 rewrites the vertical scroll per line).
//!
//! What is drawn follows the documented VDP display rules as implemented
//! by Genesis Plus GX (mode 5): scroll modes, plane sizes, window region,
//! sprite link list with per-line limits and masking, priority between the
//! six layers. Not implemented, because the game does not enable them
//! (checked when drawing): interlace, shadow/highlight, mode 4.

use crate::rt::M;
use crate::vdp::Vdp;

pub const MAX_W: usize = 320;
pub const H: usize = 224;

/// MD colour (----BBB-GGG-RRR-) to 0x00RRGGBB, each 3-bit level expanded
/// as Genesis Plus GX does for 8-bit output.
pub fn rgb(c: u16) -> u32 {
    let e = |l: u32| (l << 5) | (l << 2) | (l >> 1);
    let r = e((c as u32 >> 1) & 7);
    let g = e((c as u32 >> 5) & 7);
    let b = e((c as u32 >> 9) & 7);
    (r << 16) | (g << 8) | b
}

/// Draws one frame into `out` (`MAX_W` x `H`, 0x00RRGGBB) and returns the
/// active width (320 in H40, 256 in H32; the rest is filled with the
/// background colour). Takes line interrupts as it goes: call it where the
/// game waits for VBlank (`M` is about to execute `pc`).
pub fn render_frame(m: &mut M, out: &mut [u32], pc: u32) -> usize {
    let mut hcount = m.vdp.reg[10] as i32;
    let mut width = MAX_W;
    for y in 0..H {
        width = render_line(&m.vdp, y, &mut out[y * MAX_W..(y + 1) * MAX_W]);
        // line interrupt counter (reloaded when it expires)
        if hcount == 0 {
            hcount = m.vdp.reg[10] as i32;
            if m.vdp.reg[0] & 0x10 != 0 {
                m.interrupt(4, pc);
            }
        } else {
            hcount -= 1;
        }
    }
    width
}

#[derive(Clone, Copy, Default)]
struct Px {
    /// colour index 0-63 (0 within a palette line = transparent)
    c: u8,
    pri: bool,
}

impl Px {
    fn opaque(self) -> bool {
        self.c & 15 != 0
    }
}

fn vram_w(v: &Vdp, a: usize) -> u16 {
    let a = a & 0xFFFE;
    u16::from_be_bytes([v.vram[a], v.vram[a + 1]])
}

/// Pixel (0-15) of a tile at (col, row) within the tile.
fn tile_px(v: &Vdp, tile: usize, col: usize, row: usize) -> u8 {
    let b = v.vram[(tile * 32 + row * 4 + col / 2) & 0xFFFF];
    if col & 1 == 0 { b >> 4 } else { b & 15 }
}

/// A name table entry's pixel at plane coordinates (px, py).
fn name_px(v: &Vdp, entry: u16, px: usize, py: usize) -> Px {
    let (mut col, mut row) = (px & 7, py & 7);
    if entry & 0x0800 != 0 {
        col = 7 - col;
    }
    if entry & 0x1000 != 0 {
        row = 7 - row;
    }
    let p = tile_px(v, (entry & 0x7FF) as usize, col, row);
    Px { c: (((entry >> 13) & 3) as u8) << 4 | p, pri: entry & 0x8000 != 0 }
}

pub fn render_line(v: &Vdp, y: usize, out: &mut [u32]) -> usize {
    let r = &v.reg;
    let h40 = r[12] & 0x81 != 0;
    let w = if h40 { 320 } else { 256 };
    debug_assert!(r[12] & 0x08 == 0, "shadow/highlight not implemented");
    debug_assert!(r[12] & 0x06 == 0, "interlace not implemented");
    let bg = rgb(v.cram[(r[7] & 0x3F) as usize]);
    if r[1] & 0x40 == 0 {
        out.fill(bg);
        return w;
    }
    // plane geometry
    let size = |s: u8| match s & 3 {
        0 => 32,
        1 => 64,
        _ => 128, // 2 is invalid; 3 = 128
    };
    let pw = size(r[16]);
    let ph = size(r[16] >> 4);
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
    // window region
    let win_v = {
        let pos = (r[18] & 0x1F) as usize * 8;
        if r[18] & 0x80 != 0 { y >= pos } else { y < pos }
    };
    let win_hpos = (r[17] & 0x1F) as usize * 16;
    let win_right = r[17] & 0x80 != 0;

    let plane = |base: usize, hs: usize, vs: usize, x: usize| -> Px {
        let px = (x + (pw * 8) * 4 - hs) % (pw * 8);
        let py = (y + vs) % (ph * 8);
        let entry = vram_w(v, base + ((py / 8) * pw + px / 8) * 2);
        name_px(v, entry, px, py)
    };

    let mut lb = [Px::default(); MAX_W];
    let mut la = [Px::default(); MAX_W];
    for x in 0..w {
        let (va, vb) = if col_vs {
            let c = (x / 16) * 2;
            (v.vsram[c.min(39)] as usize, v.vsram[(c + 1).min(39)] as usize)
        } else {
            (v.vsram[0] as usize, v.vsram[1] as usize)
        };
        lb[x] = plane(b_base, hs_b, vb & 0x3FF, x);
        let in_win = win_v || if win_right { x >= win_hpos } else { x < win_hpos };
        la[x] = if in_win {
            let entry = vram_w(v, win_base + ((y / 8) * win_w + x / 8) * 2);
            name_px(v, entry, x, y)
        } else {
            plane(a_base, hs_a, va & 0x3FF, x)
        };
    }

    // sprites
    let mut ls = [Px::default(); MAX_W];
    let mut drawn = [false; MAX_W];
    let sat = if h40 { ((r[5] as usize) & 0x7E) << 9 } else { ((r[5] as usize) & 0x7F) << 9 };
    let (max_sprites, max_line, max_dots) = if h40 { (80, 20, 320) } else { (64, 16, 256) };
    let mut link = 0usize;
    let (mut on_line, mut dots) = (0, 0);
    let mut masked = false;
    for _ in 0..max_sprites {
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
                    ls[x as usize] = Px { c: (((attr >> 13) & 3) as u8) << 4 | p, pri: attr & 0x8000 != 0 };
                }
            }
        }
        link = next;
        if link == 0 || link >= max_sprites {
            break;
        }
    }

    let blank_left = r[0] & 0x20 != 0;
    for x in 0..MAX_W {
        if x >= w || (blank_left && x < 8) {
            out[x] = bg;
            continue;
        }
        let order = [
            (ls[x], true),
            (la[x], true),
            (lb[x], true),
            (ls[x], false),
            (la[x], false),
            (lb[x], false),
        ];
        let mut c = None;
        for (p, high) in order {
            if p.pri == high && p.opaque() {
                c = Some(p.c);
                break;
            }
        }
        out[x] = c.map_or(bg, |i| rgb(v.cram[i as usize]));
    }
    w
}
