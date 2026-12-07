//! The picture at an integer scale with replacement art from texture
//! packs (pack.rs). Geometry is the game's: every output pixel belongs to
//! one original pixel, whose layers, plane coordinates and priorities come
//! from the VDP (lib.rs `layers`); replacement art only supplies colours.
//!
//! Planes: per pixel the first match wins: section, block, tile, original.
//! An asset whose scale equals the output scale is shown texel for texel
//! (no resampling); other scales are sampled nearest or bilinear inside
//! the asset (never across into a neighbour, so no bleeding).
//!
//! Sprites (docs/hd-graphics.md, "Sprite replacement"): the objects of
//! the previous frame's logic (`sprites::scan`, what the sprite table in
//! VRAM shows) are found in the sprite table (`sprites::place`), which
//! gives each one's draw order, box on screen, and per-pixel priority and
//! palette line. A replaced object's original pixels are hidden and its
//! replacement drawn in its box, in the game's sprite order; sprites the
//! game draws that no replaced object owns stay the original's.
//!
//! Layer order, bottom to top, as on the VDP: backdrop, then low-priority
//! B, A, sprites, then high-priority B, A, sprites; a replaced pixel keeps
//! the original pixel's priority and is blended by its alpha.
//!
//! Fallback: where nothing replaced is visible in an output pixel, the
//! original enlarged (Classic) or the Enhanced picture (enhance.rs).

use crate::pack::{block_key, tile_key, Asset, Category, Packs, Plane, Section};
use crate::sprites::{place, ObjFrame, Placed};
use crate::{compose, layers, plane_size, Line, H, MAX_W};
use coi_recomp::rt::M;
use coi_recomp::vdp::Vdp;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Nearest,
    Bilinear,
}

/// What shows where no replacement is visible.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fallback {
    Original,
    Enhanced,
}

pub struct Options<'a> {
    pub scale: usize,
    pub filter: Filter,
    pub enabled: &'a (dyn Fn(Category) -> bool + Sync),
    /// The objects of the previous frame's logic (`sprites::scan`); None:
    /// sprites are drawn as the original's.
    pub sprites: Option<&'a [ObjFrame]>,
    pub fallback: Fallback,
    /// Worker threads (0: one per available core).
    pub threads: usize,
}

impl<'a> Options<'a> {
    pub fn new(scale: usize, filter: Filter, enabled: &'a (dyn Fn(Category) -> bool + Sync)) -> Options<'a> {
        Options { scale, filter, enabled, sprites: None, fallback: Fallback::Original, threads: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpriteStatus {
    /// Drawn from the pack.
    Replaced,
    /// Drawn from the pack's other-mirror frame, flipped.
    Flipped,
    /// No asset for this frame (or its mirror) in any pack.
    Missing,
    /// An asset exists but its category is switched off.
    Disabled,
    /// The asset's size is not the original's times its scale.
    WrongSize,
    /// The asset was made for other art than VRAM holds for this frame
    /// now (its silhouette differs).
    OtherArt,
}

#[derive(Clone, Debug)]
pub struct SpriteUse {
    pub obj: ObjFrame,
    pub key: String,
    pub slot: u16,
    pub ty: u16,
    pub w: usize,
    pub h: usize,
    pub status: SpriteStatus,
    pub category: Option<Category>,
}

/// What was drawn (counted per output pixel), for diagnostics and tests.
#[derive(Default, Debug, Clone)]
pub struct Stats {
    pub section_px: usize,
    pub block_px: usize,
    pub tile_px: usize,
    pub original_px: usize,
    pub sprite_hd_px: usize,
    pub sprite_original_px: usize,
    pub enhanced_px: usize,
    /// Sprite pixels (1x) drawn by sprite-table entries that no object
    /// slot accounts for: these cannot be replaced.
    pub unowned_sprite_px: usize,
    pub sprites: Vec<SpriteUse>,
    /// Plane cells drawn from the original (nothing replaced): (plane 0 =
    /// B, 1 = A, 2 = window, name-table entry without priority and flips).
    pub original_cells: HashSet<(u8, u16)>,
}

impl Stats {
    fn add(&mut self, o: &Stats) {
        self.section_px += o.section_px;
        self.block_px += o.block_px;
        self.tile_px += o.tile_px;
        self.original_px += o.original_px;
        self.sprite_hd_px += o.sprite_hd_px;
        self.sprite_original_px += o.sprite_original_px;
        self.enhanced_px += o.enhanced_px;
        self.unowned_sprite_px += o.unowned_sprite_px;
        self.original_cells.extend(o.original_cells.iter().copied());
    }
}

type Rgba = [f32; 4];

fn sample(a: &Asset, u: f32, v: f32, filter: Filter, out_scale: usize) -> Rgba {
    // u, v in original pixels within the asset
    let k = a.scale as f32;
    let (tx, ty) = (u * k, v * k);
    if filter == Filter::Nearest || a.scale == out_scale {
        // tx, ty >= 0, so truncation is floor (and no libm call)
        let x = (tx.max(0.0) as usize).min(a.img.w - 1);
        let y = (ty.max(0.0) as usize).min(a.img.h - 1);
        let p = &a.img.px[(y * a.img.w + x) * 4..][..4];
        let al = p[3] as f32 / 255.0;
        return [p[0] as f32 * al, p[1] as f32 * al, p[2] as f32 * al, al];
    }
    a.img.sample(tx, ty)
}

fn rgb_f(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

/// Per-thread lookup caches.
struct Frame<'p> {
    tile_cache: HashMap<(u16, u8), Option<&'p Asset>>,
    block_cache: HashMap<[u16; 4], Option<&'p Asset>>,
}

/// A placed object and the replacement drawn for it (asset, flipped).
struct Spr<'p> {
    p: Placed,
    asset: Option<(&'p Asset, bool)>,
    /// Priority << 2 | line where no piece covers a pixel of the box.
    default_cover: u8,
}

/// Everything shared by the rows of one picture.
struct Ctx<'a, 'p> {
    vdp: &'a Vdp,
    packs: &'p Packs,
    o: &'a Options<'a>,
    pal: [u32; 64],
    stage: Option<u16>,
    in_level: bool,
    /// Per palette line, per channel: current / reference brightness.
    fade: [[f32; 3]; 4],
    /// Per colour, while its line fades: current / reference luminance of
    /// that colour (negative: use the line's `fade`). The game's fade
    /// ($07C2FE: each component times step / 64, truncated) turns dark
    /// colours black long before bright ones, so a plane pixel is faded
    /// like the original colour it replaces.
    colour_fade: [f32; 64],
    pw: usize,
    ph: usize,
    cam_x: i64,
    a_base: usize,
    b_base: usize,
    win_base: usize,
    sections_a: Vec<&'p Section>,
    sections_b: Vec<&'p Section>,
    animated: Option<&'p HashSet<u16>>,
    sprites: Vec<Spr<'p>>,
    /// Sprite link rank -> index in `sprites` of the object drawn by it.
    owner: [Option<u16>; 128],
    /// At scale 4 the classic picture (enhanced pixels made on demand),
    /// else the enhanced picture; None without the enhanced fallback.
    enhanced: Option<Vec<u32>>,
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
    let mut colour_fade = [-1f32; 64];
    if let Some(r) = stage.and_then(|st| packs.reference_palettes.get(&st)) {
        let lum = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        for (i, cf) in colour_fade.iter_mut().enumerate() {
            let line = i / 16;
            let fading = fade[line].iter().sum::<f32>() < 3.0 * 0.97;
            let (cur, refr) = (lum(rgb_f(pal[i])), lum(rgb_f(r[i])));
            if fading && i % 16 != 0 && refr > 0.0 {
                *cf = (cur / refr).clamp(0.0, 1.0);
            }
        }
    }
    let prof = std::env::var_os("COI_RENDER_PROFILE").is_some();
    let t0 = std::time::Instant::now();
    let threads = std::env::var("COI_RENDER_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(if o.threads == 0 { std::thread::available_parallelism().map_or(4, |n| n.get()) } else { o.threads }).clamp(1, H);
    // the original layers of every line
    let mut lines: Vec<Option<Box<Line>>> = (0..H).map(|_| None).collect();
    std::thread::scope(|sc| {
        let per = H.div_ceil(threads);
        for (k, chunk) in lines.chunks_mut(per).enumerate() {
            sc.spawn(move || {
                for (i, l) in chunk.iter_mut().enumerate() {
                    *l = Some(layers(v, k * per + i));
                }
            });
        }
    });
    let lines: Vec<Box<Line>> = lines.into_iter().map(|l| l.unwrap()).collect();
    let t_lines = t0.elapsed();
    let enhanced = (o.fallback == Fallback::Enhanced).then(|| {
        let mut classic = vec![0u32; MAX_W * H];
        for (y, l) in lines.iter().enumerate() {
            compose(l, &pal, &mut classic[y * MAX_W..][..MAX_W]);
        }
        if s == 4 {
            classic
        } else {
            crate::enhance::enhance(&classic, MAX_W, H, s)
        }
    });
    let mut st = Stats::default();
    // sprites
    let mut sprites = vec![];
    if let Some(objs) = o.sprites {
        for p in place(m, objs) {
            let find = |k: &str| Packs::pick(packs.sprites.get(k), stage, &|_| true);
            let (status, asset, category) = match find(&p.key).map(|a| (a, false)).or_else(|| find(&p.flip_key).map(|a| (a, true))) {
                None => (SpriteStatus::Missing, None, None),
                Some((a, _)) if a.img.w != p.w * a.scale || a.img.h != p.h * a.scale => (SpriteStatus::WrongSize, None, Some(a.category)),
                Some((a, flip)) if a.silhouette.is_some_and(|s| crate::sprites::placed_silhouette(m, &p, flip) != Some(s)) => (SpriteStatus::OtherArt, None, Some(a.category)),
                Some((a, _)) if !(o.enabled)(a.category) => (SpriteStatus::Disabled, None, Some(a.category)),
                Some((a, flip)) => (if flip { SpriteStatus::Flipped } else { SpriteStatus::Replaced }, Some((a, flip)), Some(a.category)),
            };
            st.sprites.push(SpriteUse { obj: p.obj.clone(), key: p.key.clone(), slot: p.obj.slot, ty: p.obj.ty, w: p.w, h: p.h, status, category });
            let mut counts = [0usize; 8];
            for &c in &p.cover {
                if c != 0 {
                    counts[(c & 7) as usize] += 1;
                }
            }
            let default_cover = (0..8).max_by_key(|&i| counts[i]).unwrap() as u8;
            sprites.push(Spr { p, asset, default_cover });
        }
    }
    let mut owner = [None; 128];
    {
        let sat = crate::sprites::sat_entries(&v.vram[..], &v.reg[..]);
        // ranks of each placed object's pieces, as place() matched them
        let mut used = vec![false; sat.len()];
        for (i, sp) in sprites.iter().enumerate() {
            let mp = crate::sprites::mapping(&m.rom, sp.p.obj.table as usize, sp.p.obj.anim, sp.p.obj.frame);
            for pc in mp.iter().flat_map(|mp| mp.pieces.iter().map(move |pc| (mp.mirrored, pc))) {
                let (mir, pc) = pc;
                let (dx, tile) = if mir { (-(pc.dx as i32 + pc.w()), (pc.tile ^ 0x0800).wrapping_add(sp.p.obj.base)) } else { (pc.dx as i32, pc.tile.wrapping_add(sp.p.obj.base)) };
                let want = (((sp.p.obj.vy + pc.dy as i32) & 0x3FF) as u16, pc.size & 0x0F, tile, ((sp.p.obj.vx + dx) & 0x1FF) as u16);
                if let Some(j) = sat.iter().enumerate().position(|(j, e)| !used[j] && (e.1, e.2, e.3, e.4) == want) {
                    used[j] = true;
                    owner[sat[j].0 as usize] = Some(i as u16);
                }
            }
        }
    }
    let t_sprites = t0.elapsed();
    let (pw, ph) = plane_size(v);
    let r = &v.reg;
    let ctx = Ctx {
        vdp: &m.vdp,
        packs,
        o,
        pal,
        stage,
        in_level,
        fade,
        colour_fade,
        pw,
        ph,
        cam_x: m.ram.u16(0xFA84) as i64,
        a_base: (r[2] as usize & 0x38) << 10,
        b_base: (r[4] as usize & 7) << 13,
        win_base: (r[3] as usize & 0x3C) << 10,
        sections_a: packs.sections.iter().filter(|x| x.plane == Plane::A && Some(x.stage) == stage && (o.enabled)(x.asset.category)).collect(),
        sections_b: packs.sections.iter().filter(|x| x.plane == Plane::B && Some(x.stage) == stage && (o.enabled)(x.asset.category)).collect(),
        animated: stage.and_then(|st| packs.animated_tiles.get(&st)),
        sprites,
        owner,
        enhanced,
    };
    let per = H.div_ceil(threads);
    let parts: Vec<Stats> = std::thread::scope(|sc| {
        let hs: Vec<_> = out
            .chunks_mut(ow * s * per)
            .enumerate()
            .map(|(k, chunk)| {
                let (ctx, lines) = (&ctx, &lines);
                sc.spawn(move || {
                    let mut fr = Frame { tile_cache: HashMap::new(), block_cache: HashMap::new() };
                    let mut st = Stats::default();
                    for (i, rows) in chunk.chunks_mut(ow * s).enumerate() {
                        let y = k * per + i;
                        row(ctx, &mut fr, &mut st, y, &lines[y], rows);
                    }
                    st
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for p in &parts {
        st.add(p);
    }
    if prof {
        eprintln!("render: layers {:?}, sprites+enhanced {:?}, rows {:?}", t_lines, t_sprites - t_lines, t0.elapsed() - t_sprites);
    }
    (ow, oh, st)
}

#[derive(Clone, Copy)]
enum Cand {
    Hd(usize),
    Orig(u32, bool),
}

fn row<'p>(c: &Ctx<'_, 'p>, fr: &mut Frame<'p>, st: &mut Stats, y: usize, l: &Line, out: &mut [u32]) {
    let (o, packs, v) = (c.o, c.packs, c.vdp);
    let s = o.scale;
    let ow = MAX_W * s;
    let word = |a: usize| u16::from_be_bytes([v.vram[a & 0xFFFE], v.vram[(a & 0xFFFE) + 1]]);
    let pattern = |t: u16| &v.vram[((t as usize & 0x7FF) * 32) & 0xFFFF..][..32];
    let (pw, ph) = (c.pw, c.ph);
    let animated = |t: u16| c.animated.is_some_and(|a| a.contains(&(t & 0x7FF)));
    // replaced objects on this line, front first
    let row_spr: Vec<usize> = (0..c.sprites.len()).filter(|&i| {
        let sp = &c.sprites[i];
        sp.asset.is_some() && (y as i32) >= sp.p.y0 && (y as i32) < sp.p.y0 + sp.p.h as i32
    }).collect();
    for x in 0..MAX_W {
        let bg = rgb_f(c.pal[l.backdrop as usize]);
        if !l.display || x >= l.width || (l.blank_left && x < 8) {
            for j in 0..s {
                for i in 0..s {
                    out[j * ow + x * s + i] = pack(bg);
                }
            }
            continue;
        }
        let (bx, by) = l.b_xy[x];
        let (ax, ay) = l.a_xy[x];
        let b_entry = word(c.b_base + ((by as usize / 8) * (pw / 8) + bx as usize / 8) * 2);
        let a_entry = if l.a[x].window { word(c.win_base + ((y / 8) * 64 + x / 8) * 2) } else { word(c.a_base + ((ay as usize / 8) * (pw / 8) + ax as usize / 8) * 2) };
        let level_x = {
            let want = c.cam_x + x as i64;
            let d = (ax as i64 - want).rem_euclid(pw as i64);
            want + d - if d > pw as i64 / 2 { pw as i64 } else { 0 }
        };
        let stage = c.stage;
        let block_of = |fr: &mut Frame<'p>, base: usize, px: u16, py: u16, cat: Category| -> Option<&'p Asset> {
            let (cx, cy) = ((px as usize / 16) * 2, (py as usize / 16) * 2);
            let cell = |dx: usize, dy: usize| word(base + ((((cy + dy) % (ph / 8)) * (pw / 8)) + (cx + dx) % (pw / 8)) * 2);
            let g = [cell(0, 0), cell(1, 0), cell(0, 1), cell(1, 1)];
            *fr.block_cache.entry(g).or_insert_with(|| {
                let cells = g.map(|e| (pattern(e), ((e >> 11) & 3) as u8, ((e >> 13) & 3) as u8));
                Packs::pick(packs.blocks.get(&block_key(&cells)), stage, &|k| k == cat && (o.enabled)(k))
            })
        };
        let tile_of = |fr: &mut Frame<'p>, e: u16, cat: Category| -> Option<&'p Asset> {
            *fr.tile_cache.entry((e & 0x7FF, ((e >> 13) & 3) as u8)).or_insert_with(|| {
                Packs::pick(packs.tiles.get(&tile_key(pattern(e), ((e >> 13) & 3) as u8)), stage, &|k| (k == cat || cat == Category::Hud && k == Category::Fonts) && (o.enabled)(k))
            })
        };
        let a_sec = if l.a[x].window || !c.in_level || animated(a_entry) {
            None
        } else {
            c.sections_a.iter().copied().find(|sct| {
                let (rx, ry, rw, rh) = sct.rect;
                level_x >= rx as i64 && level_x < (rx + rw) as i64 && (ay as u32) >= ry && (ay as u32) < ry + rh
            })
        };
        let b_sec = if animated(b_entry) {
            None
        } else {
            c.sections_b.iter().copied().find(|sct| {
                let (rx, ry, rw, rh) = sct.rect;
                (bx as u32) >= rx && (bx as u32) < rx + rw && (by as u32) >= ry && (by as u32) < ry + rh
            })
        };
        // blocks and tiles only where no section covers the pixel
        let a_cat = if l.a[x].window { Category::Hud } else { Category::Foreground };
        let a_block = if l.a[x].window || a_sec.is_some() { None } else { block_of(fr, c.a_base, ax, ay, Category::Foreground) };
        let a_tile = if a_block.is_none() && a_sec.is_none() { tile_of(fr, a_entry, a_cat) } else { None };
        let b_block = if b_sec.is_some() { None } else { block_of(fr, c.b_base, bx, by, Category::Background) };
        let b_tile = if b_block.is_none() && b_sec.is_none() { tile_of(fr, b_entry, Category::Background) } else { None };
        // sprite candidates, front first
        let mut cands: [(u8, Cand); 12] = [(0, Cand::Orig(0, false)); 12];
        let mut n = 0;
        for &i in &row_spr {
            let p = &c.sprites[i].p;
            if (x as i32) >= p.x0 && (x as i32) < p.x0 + p.w as i32 && n < cands.len() - 1 && p.drawn_on(y as i32, l.s_drawn) {
                cands[n] = (p.rank, Cand::Hd(i));
                n += 1;
            }
        }
        let sp = l.s[x];
        let orig_owner = if sp.opaque() { c.owner[l.s_rank[x] as usize] } else { None };
        if sp.opaque() && orig_owner.is_none() {
            st.unowned_sprite_px += 1;
        }
        if sp.opaque() && !orig_owner.is_some_and(|i| c.sprites[i as usize].asset.is_some()) {
            cands[n] = (l.s_rank[x], Cand::Orig(c.pal[sp.c as usize], sp.pri));
            n += 1;
        }
        cands[..n].sort_by_key(|k| k.0);

        for j in 0..s {
            let fy = (j as f32 + 0.5) / s as f32;
            for i in 0..s {
                let fx = (i as f32 + 0.5) / s as f32;
                let plane_px = |p: crate::Px, entry: u16, sec: Option<&Section>, blk: Option<&Asset>, til: Option<&Asset>, (px, py): (u16, u16), sec_x: i64, st: &mut Stats| -> (Rgba, bool) {
                    let line = ((entry >> 13) & 3) as usize;
                    let (mut col, asset) = if let Some(sc) = sec {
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
                        (if p.opaque() { let k = rgb_f(c.pal[p.c as usize]); [k[0], k[1], k[2], 1.0] } else { [0.0; 4] }, None)
                    };
                    if let Some(a) = asset {
                        if a.clip && !p.opaque() {
                            col = [0.0; 4];
                        }
                        let cf = if p.opaque() { c.colour_fade[p.c as usize & 63] } else { -1.0 };
                        for k in 0..3 {
                            col[k] *= if cf >= 0.0 { cf } else { c.fade[line][k] };
                        }
                    }
                    (col, asset.is_some())
                };
                // sprites, front to back
                let (mut spr, mut spr_hd, mut spr_pri) = ([0f32; 4], 0f32, false);
                let mut first = true;
                for &(_, cand) in &cands[..n] {
                    let (t, hd, pri) = match cand {
                        Cand::Orig(col, pri) => {
                            let k = rgb_f(col);
                            ([k[0], k[1], k[2], 1.0], false, pri)
                        }
                        Cand::Hd(k) => {
                            let sp = &c.sprites[k];
                            let (asset, flip) = sp.asset.unwrap();
                            let mut u = (x as i32 - sp.p.x0) as f32 + fx;
                            if flip {
                                u = sp.p.w as f32 - u;
                            }
                            let mut t = sample(asset, u, (y as i32 - sp.p.y0) as f32 + fy, o.filter, s);
                            if t[3] <= 0.0 {
                                continue;
                            }
                            let cv = match sp.p.cover_at(x as i32, y as i32) {
                                0 => sp.default_cover,
                                v => v,
                            };
                            for ch in 0..3 {
                                t[ch] *= c.fade[(cv & 3) as usize][ch];
                            }
                            (t, true, cv & 4 != 0)
                        }
                    };
                    if first {
                        spr_pri = pri;
                        first = false;
                    }
                    let k = 1.0 - spr[3];
                    for ch in 0..4 {
                        spr[ch] += t[ch] * k;
                    }
                    if hd {
                        spr_hd += t[3] * k;
                    }
                    if spr[3] >= 0.999 {
                        break;
                    }
                }
                if spr[3] > 0.0 {
                    if spr_hd > 0.0 {
                        st.sprite_hd_px += 1;
                    } else {
                        st.sprite_original_px += 1;
                    }
                }
                // compose front to back, stopping at the first opaque
                // layer; `seen` = visible weight of replaced art
                let (mut col, mut cov, mut seen) = ([0f32; 3], 0f32, 0f32);
                let mut add = |p: Rgba, hd: f32| -> bool {
                    let k = 1.0 - cov;
                    for ch in 0..3 {
                        col[ch] += p[ch] * k;
                    }
                    seen += hd * k;
                    cov += p[3] * k;
                    cov >= 0.999
                };
                let a_xy = if l.a[x].window { (x as u16, y as u16) } else { (ax, ay) };
                let first = i == 0 && j == 0;
                'layers: for hi in [true, false] {
                    if spr_pri == hi && spr[3] > 0.0 && add(spr, spr_hd) {
                        break 'layers;
                    }
                    if l.a[x].pri == hi {
                        let a = plane_px(l.a[x], a_entry, a_sec, a_block, a_tile, a_xy, level_x, st);
                        if first && !a.1 && l.a[x].opaque() {
                            st.original_cells.insert((if l.a[x].window { 2 } else { 1 }, a_entry & 0x67FF));
                        }
                        if add(a.0, if a.1 { a.0[3] } else { 0.0 }) {
                            break 'layers;
                        }
                    }
                    if l.b[x].pri == hi {
                        let b = plane_px(l.b[x], b_entry, b_sec, b_block, b_tile, (bx, by), bx as i64, st);
                        if first && !b.1 && l.b[x].opaque() {
                            st.original_cells.insert((0, b_entry & 0x67FF));
                        }
                        if add(b.0, if b.1 { b.0[3] } else { 0.0 }) {
                            break 'layers;
                        }
                    }
                }
                for ch in 0..3 {
                    col[ch] += bg[ch] * (1.0 - cov);
                }
                let at = j * ow + x * s + i;
                out[at] = match &c.enhanced {
                    Some(e) if seen < 0.004 => {
                        st.enhanced_px += 1;
                        if s == 4 {
                            crate::enhance::enhanced_at(e, MAX_W, H, x * 4 + i, y * 4 + j)
                        } else {
                            e[(y * s + j) * ow + x * s + i]
                        }
                    }
                    _ => pack(col),
                };
            }
        }
    }
}

fn pack(c: [f32; 3]) -> u32 {
    // round half up on a clamped (non-negative) value: same as round()
    let u = |v: f32| (v.clamp(0.0, 255.0) + 0.5) as u32;
    (u(c[0]) << 16) | (u(c[1]) << 8) | u(c[2])
}
