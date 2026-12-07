//! The picture at an integer scale with replacement art from texture
//! packs (pack.rs). Geometry is the game's: every output pixel belongs to
//! one original pixel, whose layers, plane coordinates and priorities come
//! from the VDP (lib.rs `layers`); replacement art only supplies colours.
//!
//! Per plane pixel the first match wins: section, block, tile, original.
//! An asset whose scale equals the output scale is shown texel for texel
//! (no resampling); other scales are sampled nearest or bilinear inside
//! the asset (never across into a neighbour, so no bleeding). Sprites are
//! the original's (sprite replacement is not implemented yet).
//!
//! Layer order, bottom to top, as on the VDP: backdrop, then low-priority
//! B, A, sprites, then high-priority B, A, sprites; a replaced plane pixel
//! keeps the original pixel's priority and is blended by its alpha.

use crate::pack::{block_key, tile_key, Asset, Category, Packs, Plane};
use crate::{layers, plane_size, Line, H, MAX_W};
use coi_recomp::rt::M;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Nearest,
    Bilinear,
}

pub struct Options<'a> {
    pub scale: usize,
    pub filter: Filter,
    pub enabled: &'a dyn Fn(Category) -> bool,
}

/// What was drawn, for diagnostics and tests.
#[derive(Default, Debug, Clone, Copy)]
pub struct Stats {
    pub section_px: usize,
    pub block_px: usize,
    pub tile_px: usize,
    pub original_px: usize,
}

type Rgba = [f32; 4];

fn sample(a: &Asset, u: f32, v: f32, filter: Filter, out_scale: usize) -> Rgba {
    // u, v in original pixels within the asset
    let k = a.scale as f32;
    let (tx, ty) = (u * k, v * k);
    if filter == Filter::Nearest || a.scale == out_scale {
        let x = (tx.floor() as i64).clamp(0, a.img.w as i64 - 1) as usize;
        let y = (ty.floor() as i64).clamp(0, a.img.h as i64 - 1) as usize;
        let p = &a.img.px[(y * a.img.w + x) * 4..][..4];
        let al = p[3] as f32 / 255.0;
        return [p[0] as f32 * al, p[1] as f32 * al, p[2] as f32 * al, al];
    }
    a.img.sample(tx, ty)
}

fn rgb_f(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

struct Frame<'p> {
    pal: [u32; 64],
    stage: Option<u16>,
    in_level: bool,
    /// Per palette line, per channel: current / reference brightness.
    fade: [[f32; 3]; 4],
    tile_cache: HashMap<(u16, u8), Option<&'p Asset>>,
    block_cache: HashMap<[u16; 4], Option<&'p Asset>>,
}

pub fn render<'p>(m: &M, packs: &'p Packs, o: &Options, out: &mut Vec<u32>) -> (usize, usize, Stats) {
    let s = o.scale;
    let (ow, oh) = (MAX_W * s, H * s);
    out.clear();
    out.resize(ow * oh, 0);
    let v = &m.vdp;
    let game_state = m.ram.u16(0xF300);
    let in_level = matches!(game_state, 0x0C | 0x0E);
    let stage = in_level.then(|| m.ram.u16(0xFF42));
    let pal = crate::console_palette(&v.cram);
    let mut fade = [[1f32; 3]; 4];
    if let Some(r) = stage.and_then(|st| packs.reference_palettes.get(&st)) {
        for (line, f) in fade.iter_mut().enumerate() {
            for (ch, fc) in f.iter_mut().enumerate() {
                let sum = |p: &[u32; 64]| (1..16).map(|i| rgb_f(p[line * 16 + i])[ch]).sum::<f32>();
                let (cur, refr) = (sum(&pal), sum(r));
                if refr > 0.0 {
                    *fc = (cur / refr).clamp(0.0, 1.0);
                }
            }
        }
    }
    let mut fr: Frame<'p> = Frame { pal, stage, in_level, fade, tile_cache: HashMap::new(), block_cache: HashMap::new() };
    let mut st = Stats::default();
    let (pw, ph) = plane_size(v);
    let cam_x = m.ram.u16(0xFA84) as i64;
    let r = &v.reg;
    let a_base = (r[2] as usize & 0x38) << 10;
    let b_base = (r[4] as usize & 7) << 13;
    let win_base = (r[3] as usize & 0x3C) << 10;
    let word = |a: usize| u16::from_be_bytes([v.vram[a & 0xFFFE], v.vram[(a & 0xFFFE) + 1]]);
    let pattern = |t: u16| &v.vram[((t as usize & 0x7FF) * 32) & 0xFFFF..][..32];
    let sections_a: Vec<_> = packs.sections.iter().filter(|x| x.plane == Plane::A && Some(x.stage) == stage && (o.enabled)(x.asset.category)).collect();
    let empty = std::collections::HashSet::new();
    let animated = stage.and_then(|st| packs.animated_tiles.get(&st)).unwrap_or(&empty);
    let sections_b: Vec<_> = packs.sections.iter().filter(|x| x.plane == Plane::B && Some(x.stage) == stage && (o.enabled)(x.asset.category)).collect();

    for y in 0..H {
        let l: Box<Line> = layers(v, y);
        for x in 0..MAX_W {
            let bg = rgb_f(fr.pal[l.backdrop as usize]);
            if !l.display || x >= l.width || (l.blank_left && x < 8) {
                for i in 0..s {
                    for j in 0..s {
                        out[(y * s + j) * ow + x * s + i] = pack(bg);
                    }
                }
                continue;
            }
            // what each plane pixel is, independent of the sub-pixel
            let (bx, by) = l.b_xy[x];
            let (ax, ay) = l.a_xy[x];
            let b_entry = word(b_base + ((by as usize / 8) * (pw / 8) + bx as usize / 8) * 2);
            let a_entry = if l.a[x].window { word(win_base + ((y / 8) * 64 + x / 8) * 2) } else { word(a_base + ((ay as usize / 8) * (pw / 8) + ax as usize / 8) * 2) };
            let level_x = {
                let want = cam_x + x as i64;
                let d = (ax as i64 - want).rem_euclid(pw as i64);
                want + d - if d > pw as i64 / 2 { pw as i64 } else { 0 }
            };
            // block lookups (16x16 groups aligned in plane coordinates)
            let block_of = |fr: &mut Frame<'p>, base: usize, px: u16, py: u16, cat: Category| -> Option<&'p Asset> {
                let (cx, cy) = ((px as usize / 16) * 2, (py as usize / 16) * 2);
                let cell = |dx: usize, dy: usize| word(base + ((((cy + dy) % (ph / 8)) * (pw / 8)) + (cx + dx) % (pw / 8)) * 2);
                let g = [cell(0, 0), cell(1, 0), cell(0, 1), cell(1, 1)];
                let stage = fr.stage;
                *fr.block_cache.entry(g).or_insert_with(|| {
                    let cells = g.map(|e| (pattern(e), ((e >> 11) & 3) as u8, ((e >> 13) & 3) as u8));
                    Packs::pick(packs.blocks.get(&block_key(&cells)), stage, &|c| c == cat && (o.enabled)(c))
                })
            };
            let tile_of = |fr: &mut Frame<'p>, e: u16, cat: Category| -> Option<&'p Asset> {
                let stage = fr.stage;
                *fr.tile_cache.entry((e & 0x7FF, ((e >> 13) & 3) as u8)).or_insert_with(|| {
                    Packs::pick(packs.tiles.get(&tile_key(pattern(e), ((e >> 13) & 3) as u8)), stage, &|c| (c == cat || cat == Category::Hud && c == Category::Fonts) && (o.enabled)(c))
                })
            };
            let a_cat = if l.a[x].window { Category::Hud } else { Category::Foreground };
            let a_block = if l.a[x].window { None } else { block_of(&mut fr, a_base, ax, ay, Category::Foreground) };
            let a_tile = if a_block.is_none() { tile_of(&mut fr, a_entry, a_cat) } else { None };
            let b_block = block_of(&mut fr, b_base, bx, by, Category::Background);
            let b_tile = if b_block.is_none() { tile_of(&mut fr, b_entry, Category::Background) } else { None };
            let a_sec = if l.a[x].window || !fr.in_level || animated.contains(&(a_entry & 0x7FF)) {
                None
            } else {
                sections_a.iter().find(|sct| {
                    let (rx, ry, rw, rh) = sct.rect;
                    level_x >= rx as i64 && level_x < (rx + rw) as i64 && (ay as u32) >= ry && (ay as u32) < ry + rh
                })
            };
            let b_sec = if animated.contains(&(b_entry & 0x7FF)) { None } else { sections_b.iter().find(|sct| {
                let (rx, ry, rw, rh) = sct.rect;
                (bx as u32) >= rx && (bx as u32) < rx + rw && (by as u32) >= ry && (by as u32) < ry + rh
            }) };

            for j in 0..s {
                let fy = (j as f32 + 0.5) / s as f32;
                for i in 0..s {
                    let fx = (i as f32 + 0.5) / s as f32;
                    let plane_px = |p: crate::Px, entry: u16, sec: Option<&&crate::pack::Section>, blk: Option<&Asset>, til: Option<&Asset>, (px, py): (u16, u16), sec_x: i64, st: &mut Stats| -> Rgba {
                        let line = ((entry >> 13) & 3) as usize;
                        let orig = || if p.opaque() { let c = rgb_f(fr.pal[p.c as usize]); [c[0], c[1], c[2], 1.0] } else { [0.0; 4] };
                        let (mut c, asset) = if let Some(sc) = sec {
                            st.section_px += 1;
                            (sample(&sc.asset, (sec_x - sc.rect.0 as i64) as f32 + fx, (py as u32 - sc.rect.1) as f32 + fy, o.filter, s), Some(&sc.asset))
                        } else if let Some(b) = blk {
                            st.block_px += 1;
                            (sample(b, (px % 16) as f32 + fx, (py % 16) as f32 + fy, o.filter, s), Some(b))
                        } else if let Some(t) = til {
                            st.tile_px += 1;
                            let (mut u, mut w) = ((px % 8) as f32 + fx, (py % 8) as f32 + fy);
                            if entry & 0x0800 != 0 {
                                u = 8.0 - u;
                            }
                            if entry & 0x1000 != 0 {
                                w = 8.0 - w;
                            }
                            (sample(t, u, w, o.filter, s), Some(t))
                        } else {
                            st.original_px += 1;
                            (orig(), None)
                        };
                        if let Some(a) = asset {
                            if a.clip && !p.opaque() {
                                c = [0.0; 4];
                            }
                            for k in 0..3 {
                                c[k] *= fr.fade[line][k];
                            }
                        }
                        c
                    };
                    let b = plane_px(l.b[x], b_entry, b_sec, b_block, b_tile, (bx, by), bx as i64, &mut st);
                    let a_xy = if l.a[x].window { (x as u16, y as u16) } else { (ax, ay) };
                    let a = plane_px(l.a[x], a_entry, a_sec, a_block, a_tile, a_xy, level_x, &mut st);
                    let sp = l.s[x];
                    let spr: Rgba = if sp.opaque() { let c = rgb_f(fr.pal[sp.c as usize]); [c[0], c[1], c[2], 1.0] } else { [0.0; 4] };
                    let over = |under: [f32; 3], p: Rgba| [p[0] + under[0] * (1.0 - p[3]), p[1] + under[1] * (1.0 - p[3]), p[2] + under[2] * (1.0 - p[3])];
                    let mut c = bg;
                    for hi in [false, true] {
                        if l.b[x].pri == hi {
                            c = over(c, b);
                        }
                        if l.a[x].pri == hi {
                            c = over(c, a);
                        }
                        if sp.pri == hi {
                            c = over(c, spr);
                        }
                    }
                    out[(y * s + j) * ow + x * s + i] = pack(c);
                }
            }
        }
    }
    (ow, oh, st)
}

fn pack(c: [f32; 3]) -> u32 {
    let u = |v: f32| v.round().clamp(0.0, 255.0) as u32;
    (u(c[0]) << 16) | (u(c[1]) << 8) | u(c[2])
}
