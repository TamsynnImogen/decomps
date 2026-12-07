//! Object sprites: the game's animation tables and frame mappings
//! (docs/sprites.md; tools/assets/sprites.py), the objects on screen, and
//! the stable key of a displayed frame used by sprite replacement.
//!
//! Key: `m{MAPPING:06X}{n|h}{BASE:04X}`: the ROM address of the frame's
//! mapping, n (normal) or h (the frame word's mirror bit), and the
//! object's tile base (+$04). Mapping and base fix every piece's tile,
//! flips, palette line and offset, so the key names exactly what the
//! original draws, whatever the colours (palette) or the animation that
//! shows it. Mickey's art is streamed per frame, but the art id is in the
//! mapping header, so the key covers it too. Keys are specific to this ROM
//! revision (USA/Europe), like every address in the project.

use crate::export::Img;
use coi_recomp::rt::M;
use std::collections::BTreeSet;

fn u16r(rom: &[u8], a: usize) -> u16 {
    u16::from_be_bytes([rom[a], rom[a + 1]])
}

fn rgba(c: u32) -> [u8; 4] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub dy: i8,
    pub size: u8,
    pub tile: u16,
    pub dx: i8,
}

impl Piece {
    pub fn w(&self) -> i32 {
        ((self.size >> 2 & 3) as i32 + 1) * 8
    }
    pub fn h(&self) -> i32 {
        ((self.size & 3) as i32 + 1) * 8
    }
}

pub struct Mapping {
    pub mirrored: bool,
    pub header: [u8; 5],
    pub pieces: Vec<Piece>,
    pub addr: usize,
}

/// Animation (count, delay, frame words) as sprites.py `animation`.
pub fn animation(rom: &[u8], table: usize, anim: u8) -> Option<(u8, u8, Vec<u16>)> {
    let off = table.checked_add(anim as usize)?;
    if off + 2 > rom.len() {
        return None;
    }
    let a = table + u16r(rom, off) as usize;
    if a + 2 > rom.len() {
        return None;
    }
    let (count, delay) = (rom[a], rom[a + 1]);
    if a + 2 + 2 * count as usize > rom.len() {
        return None;
    }
    Some((count, delay, (0..count as usize).map(|i| u16r(rom, a + 2 + 2 * i)).collect()))
}

/// The frame mapping at ROM address `mp` (byte n-1, five header bytes,
/// pieces), drawn mirrored or not.
pub fn mapping_at(rom: &[u8], mp: usize, mirrored: bool) -> Option<Mapping> {
    if mp + 6 > rom.len() {
        return None;
    }
    let n = rom[mp];
    let mut header = [0u8; 5];
    header.copy_from_slice(&rom[mp + 1..mp + 6]);
    let mut pieces = vec![];
    if n & 0x80 == 0 {
        if n > 40 || mp + 6 + 5 * (n as usize + 1) > rom.len() {
            return None;
        }
        for k in 0..=n as usize {
            let p = mp + 6 + 5 * k;
            pieces.push(Piece { dy: rom[p] as i8, size: rom[p + 1], tile: u16r(rom, p + 2), dx: rom[p + 4] as i8 });
        }
    }
    Some(Mapping { mirrored, header, pieces, addr: mp })
}

/// A frame key's parts: (mapping address, mirrored, tile base).
pub fn parse_key(k: &str) -> Option<(usize, bool, u16)> {
    let b = k.as_bytes();
    if b.len() != 12 || b[0] != b'm' || !matches!(b[7], b'n' | b'h') {
        return None;
    }
    Some((usize::from_str_radix(&k[1..7], 16).ok()?, b[7] == b'h', u16::from_str_radix(&k[8..12], 16).ok()?))
}

/// Size of a frame's image (the box of its pieces), as `place` and
/// `render_mapping` make it.
pub fn frame_size(mp: &Mapping) -> Option<(usize, usize)> {
    if mp.pieces.is_empty() {
        return None;
    }
    let xs = |p: &Piece| if mp.mirrored { -(p.dx as i32 + p.w()) } else { p.dx as i32 };
    let x0 = mp.pieces.iter().map(xs).min()?;
    let x1 = mp.pieces.iter().map(|p| xs(p) + p.w()).max()?;
    let y0 = mp.pieces.iter().map(|p| p.dy as i32).min()?;
    let y1 = mp.pieces.iter().map(|p| p.dy as i32 + p.h()).max()?;
    Some(((x1 - x0) as usize, (y1 - y0) as usize))
}

/// Mapping of one frame, as sprites.py `frame_mapping`.
pub fn mapping(rom: &[u8], table: usize, anim: u8, frame: u8) -> Option<Mapping> {
    let a = table + u16r(rom, table + anim as usize) as usize;
    let base = a + 2;
    let w = u16r(rom, base + 2 * frame as usize);
    mapping_at(rom, base + ((w.wrapping_sub(2)) & 0x7FFF) as usize, w & 0x8000 != 0)
}

/// RGBA image of a mapping frame and the origin (object position) in it;
/// sprites.py `render_frame` with transparency.
pub fn render_mapping(vram: &[u8], pal: &[u32; 64], mp: &Mapping, base: u16) -> Option<(Img, (i32, i32), BTreeSet<u8>)> {
    let ents: Vec<(i32, i32, &Piece, u16)> = mp
        .pieces
        .iter()
        .map(|p| {
            if mp.mirrored {
                (-(p.dx as i32 + p.w()), p.dy as i32, p, (p.tile ^ 0x0800).wrapping_add(base))
            } else {
                (p.dx as i32, p.dy as i32, p, p.tile.wrapping_add(base))
            }
        })
        .collect();
    if ents.is_empty() {
        return None;
    }
    let x0 = ents.iter().map(|e| e.0).min().unwrap();
    let y0 = ents.iter().map(|e| e.1).min().unwrap();
    let x1 = ents.iter().map(|e| e.0 + e.2.w()).max().unwrap();
    let y1 = ents.iter().map(|e| e.1 + e.2.h()).max().unwrap();
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if w > 512 || h > 512 {
        return None;
    }
    let mut img = Img::new(w, h);
    let mut lines = BTreeSet::new();
    for &(x, y, p, tw) in ents.iter().rev() {
        let (tile, line, hf, vf) = ((tw & 0x7FF) as i32, (tw >> 13 & 3) as u8, tw & 0x800 != 0, tw & 0x1000 != 0);
        lines.insert(line);
        let (cols, rows) = (p.w() / 8, p.h() / 8);
        for cx in 0..cols {
            for cy in 0..rows {
                let t = (tile + cx * rows + cy) as usize;
                let ox = x - x0 + 8 * if hf { cols - 1 - cx } else { cx };
                let oy = y - y0 + 8 * if vf { rows - 1 - cy } else { cy };
                for py in 0..8 {
                    let ty = if vf { 7 - py } else { py };
                    for px in 0..8 {
                        let tx = if hf { 7 - px } else { px };
                        let b = vram[(t * 32 + ty * 4 + tx / 2) & 0xFFFF];
                        let v = if tx % 2 == 0 { b >> 4 } else { b & 15 };
                        if v != 0 {
                            img.px[(oy as usize + py) * w + ox as usize + px] = rgba(pal[line as usize * 16 + v as usize]);
                        }
                    }
                }
            }
        }
    }
    img.px.iter().any(|p| p[3] != 0).then_some((img, (-x0, -y0), lines))
}


/// Silhouette hash of a frame image (which pixels are drawn), independent
/// of colours: FNV-1a 64 over width and height (32-bit big-endian) and one
/// byte per pixel (1 drawn, 0 not), rows top to bottom.
pub fn silhouette(w: usize, h: usize, drawn: impl Iterator<Item = bool>) -> u64 {
    crate::pack::fnv64((w as u32).to_be_bytes().into_iter().chain((h as u32).to_be_bytes()).chain(drawn.map(|d| d as u8)))
}

/// The silhouette of a placed object's frame with the art now in VRAM,
/// optionally mirrored left-right (to compare with the other mirror's art).
pub fn placed_silhouette(m: &M, p: &Placed, mirror: bool) -> Option<u64> {
    let mp = mapping(&m.rom, p.obj.table as usize, p.obj.anim, p.obj.frame)?;
    let (img, _, _) = render_mapping(&m.vdp.vram[..], &[0; 64], &mp, p.obj.base)?;
    Some(silhouette(img.w, img.h, (0..img.w * img.h).map(|i| {
        let (x, y) = (i % img.w, i / img.w);
        img.px[y * img.w + if mirror { img.w - 1 - x } else { x }][3] != 0
    })))
}

/// Object slots: the player, 48 at $FFD000, 15 at $FFDC40 (docs/objects.md).
pub fn slots() -> impl Iterator<Item = u16> {
    std::iter::once(0xDC00u16).chain((0..48).map(|k| 0xD000 + k * 0x40)).chain((0..15).map(|k| 0xDC40 + k * 0x40))
}

/// One displayed object's frame, as BuildObjectSprites places it.
#[derive(Clone, Debug)]
pub struct ObjFrame {
    pub slot: u16,
    pub ty: u16,
    pub table: u32,
    pub anim: u8,
    pub frame: u8,
    pub base: u16,
    pub mirrored: bool,
    pub mapping: u32,
    /// VDP position of the object origin ($80 = screen edge).
    pub vx: i32,
    pub vy: i32,
}

impl ObjFrame {
    pub fn key(&self) -> String {
        key(self.mapping, self.mirrored, self.base)
    }
}

pub fn key(mapping: u32, mirrored: bool, base: u16) -> String {
    format!("m{mapping:06X}{}{base:04X}", if mirrored { 'h' } else { 'n' })
}

/// The objects the game will draw from this frame's logic: flags +$02
/// bits 0/2 skip, position minus camera unless bit 3 (screen space), as
/// test_sprite_mappings_match_sprite_table checks against the game's
/// sprite table. The sprite table reaches VRAM in the next VBlank, so the
/// picture rendered after the *next* frame's logic shows these objects.
pub fn scan(m: &M) -> Vec<ObjFrame> {
    let rom = &m.rom;
    let (camx, camy) = (m.ram.u16(0xFA84) as i16 as i32, m.ram.u16(0xFA80) as i16 as i32);
    let mut out = vec![];
    for s in slots() {
        let ty = m.ram.u16(s);
        let flags = m.ram.u8(s + 2);
        if ty == 0 || flags & 0x05 != 0 {
            continue;
        }
        let table = m.ram.u32(s + 6) & 0xFFFFFF;
        let (anim, frame, base) = (m.ram.u8(s + 0xA), m.ram.u8(s + 0xB), m.ram.u16(s + 4));
        if table == 0 || table as usize + 0x200 > rom.len() || anim & 1 != 0 {
            continue;
        }
        // no check against the animation's frame count: BuildObjectSprites
        // ($001AB6) draws the stored frame index as it is, and a frozen
        // animation (+$02 bit 1) can hold an index past the end (Mickey's
        // one-frame jump animation $1C at frame 1, drawn from the word
        // after the list)
        if animation(rom, table as usize, anim).is_none() {
            continue;
        }
        let Some(mp) = mapping(rom, table as usize, anim, frame) else { continue };
        let (mut x, mut y) = (m.ram.u16(s + 0x10) as i16 as i32, m.ram.u16(s + 0x14) as i16 as i32);
        if flags & 8 == 0 {
            x += 0x80 - camx;
            y += 0x80 - camy;
        }
        out.push(ObjFrame { slot: s, ty, table, anim, frame, base, mirrored: mp.mirrored, mapping: mp.addr as u32, vx: x, vy: y });
    }
    out
}

/// The original image of an object's frame with this VRAM and palette:
/// (image, origin). Pixels are 0x00RRGGBB with alpha in bit 24 set.
pub fn original(m: &M, pal: &[u32; 64], o: &ObjFrame) -> Option<(Img, (i32, i32))> {
    let mp = mapping(&m.rom, o.table as usize, o.anim, o.frame)?;
    render_mapping(&m.vdp.vram[..], pal, &mp, o.base).map(|(i, org, _)| (i, org))
}

/// An object's frame where the VDP drew it this picture.
#[derive(Clone, Debug)]
pub struct Placed {
    pub obj: ObjFrame,
    pub key: String,
    /// The same frame with the other mirror bit: its image is this one
    /// flipped horizontally (every piece mirrors about the origin).
    pub flip_key: String,
    /// Top-left of the frame's image on screen, and its size (the size of
    /// the original image, which a replacement must match times its scale).
    pub x0: i32,
    pub y0: i32,
    pub w: usize,
    pub h: usize,
    /// Per image pixel: 0 = no piece, else 0x80 | priority << 2 | palette
    /// line of the frontmost piece covering it.
    pub cover: Vec<u8>,
    /// Position in the sprite link list of its frontmost piece (0 = front).
    pub rank: u8,
    /// The sprite-table rank of each matched piece and the screen lines it
    /// spans (first, last + 1).
    pub piece_ranks: Vec<(u8, i32, i32)>,
    /// Pieces found in the sprite table / pieces on screen.
    pub matched: usize,
    pub expected: usize,
}

impl Placed {
    /// Whether the VDP drew this object on screen line `y`: some matched
    /// piece spanning the line was drawn (sprite masking and the per-line
    /// limit hide pieces, e.g. behind the HUD). Lines no matched piece
    /// spans (gaps in the frame) count as drawn.
    pub fn drawn_on(&self, y: i32, drawn: u128) -> bool {
        let mut spans = false;
        for &(r, y0, y1) in &self.piece_ranks {
            if y >= y0 && y < y1 {
                spans = true;
                if drawn & (1u128 << r) != 0 {
                    return true;
                }
            }
        }
        !spans
    }

    pub fn cover_at(&self, x: i32, y: i32) -> u8 {
        let (ix, iy) = (x - self.x0, y - self.y0);
        if ix < 0 || iy < 0 || ix as usize >= self.w || iy as usize >= self.h {
            0
        } else {
            self.cover[iy as usize * self.w + ix as usize]
        }
    }
}

/// The sprite table as the VDP walks it: (link rank, y, size, tile word, x).
pub fn sat_entries(vram: &[u8], reg: &[u8]) -> Vec<(u8, u16, u8, u16, u16)> {
    let h40 = reg[12] & 0x81 != 0;
    let sat = if h40 { ((reg[5] as usize) & 0x7E) << 9 } else { ((reg[5] as usize) & 0x7F) << 9 };
    let max = if h40 { 80 } else { 64 };
    let w = |a: usize| u16::from_be_bytes([vram[a & 0xFFFF], vram[(a + 1) & 0xFFFF]]);
    let mut out = vec![];
    let mut link = 0usize;
    for rank in 0..max {
        let e = sat + link * 8;
        out.push((rank as u8, w(e) & 0x3FF, vram[(e + 2) & 0xFFFF] & 0x0F, w(e + 4), w(e + 6) & 0x1FF));
        link = (vram[(e + 3) & 0xFFFF] & 0x7F) as usize;
        if link == 0 || link >= max {
            break;
        }
    }
    out
}

/// Where the objects of the previous frame's logic (`scan` then) were
/// drawn in this picture: each object's pieces (sprites.py
/// `sprite_entries`) are found in the sprite table, which gives the draw
/// order. Objects with no piece in the table are not on screen.
pub fn place(m: &M, objs: &[ObjFrame]) -> Vec<Placed> {
    let sat = sat_entries(&m.vdp.vram[..], &m.vdp.reg[..]);
    let mut used = vec![false; sat.len()];
    let mut out = vec![];
    for o in objs {
        let Some(mp) = mapping(&m.rom, o.table as usize, o.anim, o.frame) else { continue };
        if mp.pieces.is_empty() {
            continue;
        }
        let ents: Vec<(i32, i32, &Piece, u16)> = mp
            .pieces
            .iter()
            .map(|p| if mp.mirrored { (-(p.dx as i32 + p.w()), p.dy as i32, p, (p.tile ^ 0x0800).wrapping_add(o.base)) } else { (p.dx as i32, p.dy as i32, p, p.tile.wrapping_add(o.base)) })
            .collect();
        let x0 = ents.iter().map(|e| e.0).min().unwrap();
        let y0 = ents.iter().map(|e| e.1).min().unwrap();
        let w = (ents.iter().map(|e| e.0 + e.2.w()).max().unwrap() - x0) as usize;
        let h = (ents.iter().map(|e| e.1 + e.2.h()).max().unwrap() - y0) as usize;
        if w > 512 || h > 512 {
            continue;
        }
        let (mut rank, mut matched, mut expected) = (u8::MAX, 0, 0);
        let mut piece_ranks = vec![];
        for &(dx, dy, p, tile) in &ents {
            let (x, y) = (o.vx + dx, o.vy + dy);
            if !(0x60..0x180).contains(&y) || !(0x60..0x1E0).contains(&x) {
                continue;
            }
            expected += 1;
            let want = ((y & 0x3FF) as u16, p.size & 0x0F, tile, (x & 0x1FF) as u16);
            if let Some(i) = sat.iter().enumerate().position(|(i, e)| !used[i] && (e.1, e.2, e.3, e.4) == want) {
                used[i] = true;
                matched += 1;
                rank = rank.min(sat[i].0);
                piece_ranks.push((sat[i].0, y - 128, y - 128 + p.h()));
            }
        }
        if matched == 0 {
            continue;
        }
        let mut cover = vec![0u8; w * h];
        for &(dx, dy, p, tile) in ents.iter().rev() {
            let v = 0x80 | ((tile >> 15) as u8) << 2 | ((tile >> 13) & 3) as u8;
            for yy in 0..p.h() {
                for xx in 0..p.w() {
                    cover[(dy - y0 + yy) as usize * w + (dx - x0 + xx) as usize] = v;
                }
            }
        }
        out.push(Placed {
            key: key(mp.addr as u32, mp.mirrored, o.base),
            flip_key: key(mp.addr as u32, !mp.mirrored, o.base),
            obj: o.clone(),
            x0: o.vx - 128 + x0,
            y0: o.vy - 128 + y0,
            w,
            h,
            cover,
            rank,
            piece_ranks,
            matched,
            expected,
        });
    }
    out.sort_by_key(|p| p.rank);
    out
}
