//! Reference packages for replacement art (docs/hd-texture-packs.md):
//! from an in-level machine state, every block of the stage's two planes,
//! every window (HUD) tile, and the planes cut into sections; as a valid
//! texture pack of nearest-neighbour enlargements at a chosen scale (the
//! artwork slots, to be painted over), plus reference guides kept apart
//! in reference/, and metadata.json.

use crate::pack::{block_key, fnv64, tile_key};
use crate::{console_palette, plane_size};
use coi_recomp::rt::M;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub const SECTION_W: u32 = 512;
pub const SECTION_H: u32 = 256;

/// RGBA image at 1x.
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

impl Img {
    pub fn new(w: usize, h: usize) -> Img {
        Img { w, h, px: vec![[0; 4]; w * h] }
    }
    pub fn enlarge(&self, k: usize) -> Img {
        let mut o = Img::new(self.w * k, self.h * k);
        for y in 0..o.h {
            for x in 0..o.w {
                o.px[y * o.w + x] = self.px[(y / k) * self.w + x / k];
            }
        }
        o
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let f = std::fs::File::create(path)?;
        let mut e = png::Encoder::new(std::io::BufWriter::new(f), self.w as u32, self.h as u32);
        e.set_color(png::ColorType::Rgba);
        let mut w = e.write_header().map_err(std::io::Error::other)?;
        w.write_image_data(&self.px.concat()).map_err(std::io::Error::other)
    }
}

pub struct PlaneData {
    pub name: &'static str,
    /// Block definitions: 4 name-table words (TL, TR, BL, BR).
    pub defs: Vec<[u16; 4]>,
    pub map: Vec<u8>,
    pub width: usize,
    pub rows: usize,
}

/// The stage's planes as the game holds them: block definitions at
/// $FF0000 (A) / $FF0800 (B), maps from the plane state blocks
/// ($FFFA80 / $FFFAC0: +8 map pointer, +$C rows, +$E width in blocks).
pub fn planes(m: &M) -> Vec<PlaneData> {
    let mut out = Vec::new();
    for (name, defs_at, state) in [("A", 0x0000u16, 0xFA80u16), ("B", 0x0800, 0xFAC0)] {
        let defs = (0..256).map(|b| [0, 1, 2, 3].map(|k| m.ram.u16(defs_at + (b * 8 + k * 2) as u16))).collect();
        let ptr = ((m.ram.u16(state + 8) as u32) << 16 | m.ram.u16(state + 10) as u32) & 0xFFFF;
        let rows = m.ram.u16(state + 0xC) as usize;
        let width = m.ram.u16(state + 0xE) as usize;
        let map = (0..rows * width).map(|i| m.ram.u8((ptr as usize + i) as u16)).collect();
        out.push(PlaneData { name, defs, map, width, rows });
    }
    out
}

pub fn pattern(m: &M, e: u16) -> &[u8] {
    &m.vdp.vram[((e as usize & 0x7FF) * 32) & 0xFFFF..][..32]
}

/// A cell (8x8) drawn into `img` at (ox, oy), flips applied, colour 0
/// transparent.
pub fn draw_cell(m: &M, pal: &[u32; 64], e: u16, img: &mut Img, ox: usize, oy: usize) {
    let p = pattern(m, e);
    for row in 0..8 {
        for col in 0..8 {
            let (c, r) = (if e & 0x800 != 0 { 7 - col } else { col }, if e & 0x1000 != 0 { 7 - row } else { row });
            let b = p[r * 4 + c / 2];
            let v = if c & 1 == 0 { b >> 4 } else { b & 15 };
            if v != 0 {
                let rgb = pal[(((e >> 13) & 3) * 16 + v as u16) as usize];
                img.px[(oy + row) * img.w + ox + col] = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255];
            }
        }
    }
}

pub fn block_img(m: &M, pal: &[u32; 64], def: &[u16; 4]) -> Img {
    let mut img = Img::new(16, 16);
    for (k, &e) in def.iter().enumerate() {
        draw_cell(m, pal, e, &mut img, (k % 2) * 8, (k / 2) * 8);
    }
    img
}

pub fn def_key(m: &M, def: &[u16; 4]) -> String {
    let cells = def.map(|e| (pattern(m, e), ((e >> 11) & 3) as u8, ((e >> 13) & 3) as u8));
    block_key(&cells)
}

/// Collision type colours for the guides (docs/levels.md, "Collision").
fn collision_colour(t: u8) -> [u8; 4] {
    match t {
        0 => [0, 0, 0, 0],
        1 | 8 => [255, 0, 0, 110],
        2 => [0, 120, 255, 110],
        4 | 5 => [255, 200, 0, 110],
        6 => [0, 0, 0, 160],
        7 | 9..=12 => [0, 200, 255, 90],
        13 | 14 => [255, 0, 255, 110],
        _ => [255, 255, 255, 90],
    }
}

/// Writes the package for the machine's current stage into `out`.
/// Returns a summary line.
/// Plane tiles (VRAM indices used by the name tables of `m`) that the
/// game rewrites (from play::watch), and the CRAM entries that change.
pub fn animated(m: &M, changes: &crate::play::Changes) -> (Vec<u16>, Vec<usize>) {
    let r = &m.vdp.reg;
    let (pw, ph) = plane_size(&m.vdp);
    let mut used = std::collections::BTreeSet::new();
    for base in [(r[2] as usize & 0x38) << 10, (r[4] as usize & 7) << 13] {
        for c in 0..(pw / 8) * (ph / 8) {
            used.insert(u16::from_be_bytes([m.vdp.vram[base + c * 2], m.vdp.vram[base + c * 2 + 1]]) & 0x7FF);
        }
    }
    (used.intersection(&changes.tiles).copied().collect(), changes.colours.iter().copied().collect())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Each original pixel becomes a scale x scale square.
    Nearest,
    /// Scale2x (EPX) applied log2(scale) times: edge-aware, no new
    /// colours, the original silhouette kept to within a sub-pixel corner.
    /// Scales must be powers of two.
    Scale2x,
}

impl Style {
    pub fn apply(self, img: &Img, scale: usize, wrap_x: bool) -> Img {
        match self {
            Style::Nearest => img.enlarge(scale),
            Style::Scale2x => {
                let mut cur = Img { w: img.w, h: img.h, px: img.px.clone() };
                let mut k = 1;
                while k < scale {
                    cur = scale2x(&cur, wrap_x);
                    k *= 2;
                }
                cur
            }
        }
    }
}

/// Scale2x: a corner takes the colour of its two matching neighbours when
/// the opposite neighbours differ (as enhanced/frontend/src/upscale.rs,
/// here on RGBA with transparency as a colour).
pub fn scale2x(src: &Img, wrap_x: bool) -> Img {
    let (w, h) = (src.w, src.h);
    let mut o = Img::new(w * 2, h * 2);
    let at = |x: isize, y: isize| {
        let x = if wrap_x { x.rem_euclid(w as isize) } else { x.clamp(0, w as isize - 1) } as usize;
        let y = y.clamp(0, h as isize - 1) as usize;
        src.px[y * w + x]
    };
    for y in 0..h as isize {
        for x in 0..w as isize {
            let (c, up, down, left, right) = (at(x, y), at(x, y - 1), at(x, y + 1), at(x - 1, y), at(x + 1, y));
            let corner = |hz: [u8; 4], vt: [u8; 4]| if up != down && left != right && hz == vt { hz } else { c };
            let (ox, oy) = (x as usize * 2, y as usize * 2);
            o.px[oy * o.w + ox] = corner(left, up);
            o.px[oy * o.w + ox + 1] = corner(right, up);
            o.px[(oy + 1) * o.w + ox] = corner(left, down);
            o.px[(oy + 1) * o.w + ox + 1] = corner(right, down);
        }
    }
    o
}

pub fn export(m: &M, changes: &crate::play::Changes, out: &Path, scale: usize, style: Style) -> Result<String, String> {
    if style == Style::Scale2x && !scale.is_power_of_two() {
        return Err(format!("the scale2x style needs a power-of-two scale, not {scale}"));
    }
    let (anim_tiles, cycled) = animated(m, changes);
    let io = |e: std::io::Error| e.to_string();
    let stage = m.ram.u16(0xFF42);
    let pal = console_palette(&m.vdp.cram);
    let collision: Vec<u8> = (0..256).map(|b| m.ram.u8(0x1400 + b)).collect();
    let mut blocks_json = Vec::new();
    let mut manifest_blocks = Vec::new();
    let mut sections_json = Vec::new();
    let mut manifest_sections = Vec::new();
    let mut n_blocks = 0;
    for p in planes(m) {
        let cat = if p.name == "A" { "foreground" } else { "background" };
        // uses per block id
        let mut uses: BTreeMap<u8, Vec<(usize, usize)>> = BTreeMap::new();
        for (i, &b) in p.map.iter().enumerate() {
            uses.entry(b).or_default().push((i % p.width, i / p.width));
        }
        let mut by_key: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for &b in uses.keys() {
            by_key.entry(def_key(m, &p.defs[b as usize])).or_default().push(b);
        }
        // whole plane and its sections
        let (w, h) = (p.width * 16, p.rows * 16);
        let mut plane = Img::new(w, h);
        let mut guide = Img::new(w, h);
        for (i, &b) in p.map.iter().enumerate() {
            let (bx, by) = ((i % p.width) * 16, (i / p.width) * 16);
            let img = block_img(m, &pal, &p.defs[b as usize]);
            for y in 0..16 {
                for x in 0..16 {
                    plane.px[(by + y) * w + bx + x] = img.px[y * 16 + x];
                    let mut g = if p.name == "A" { collision_colour(collision[b as usize]) } else { [0; 4] };
                    if x == 0 || y == 0 {
                        g = [255, 255, 255, 140];
                    }
                    guide.px[(by + y) * w + bx + x] = g;
                }
            }
        }
        plane.save(&out.join(format!("reference/planes/{}_1x.png", p.name))).map_err(io)?;
        // the art the templates are cut from: the whole plane enlarged, so
        // an edge-aware style sees each block's real neighbours
        let art = style.apply(&plane, scale, p.name == "B");
        let cut = |x0: usize, y0: usize, cw: usize, ch: usize| {
            let mut c = Img::new(cw, ch);
            for y in 0..ch {
                for x in 0..cw {
                    c.px[y * cw + x] = art.px[(y0 + y) * art.w + x0 + x];
                }
            }
            c
        };
        for (key, ids) in &by_key {
            let def = &p.defs[ids[0] as usize];
            let img = block_img(m, &pal, def);
            let file = format!("blocks/{}/{key}.png", p.name);
            let positions: Vec<_> = ids.iter().flat_map(|b| uses[b].iter().copied()).collect();
            let (ux, uy) = positions[0];
            cut(ux * 16 * scale, uy * 16 * scale, 16 * scale, 16 * scale).save(&out.join(&file)).map_err(io)?;
            img.save(&out.join(format!("reference/blocks/{}/{key}_1x.png", p.name))).map_err(io)?;
            let mask = Img { w: 16, h: 16, px: img.px.iter().map(|c| if c[3] > 0 { [255; 4] } else { [0, 0, 0, 255] }).collect() };
            mask.enlarge(scale).save(&out.join(format!("reference/blocks/{}/{key}_mask.png", p.name))).map_err(io)?;
            let opaque = img.px.iter().filter(|c| c[3] > 0).count();
            blocks_json.push(json!({
                "key": key, "plane": p.name, "file": file, "block_ids": ids,
                "collision": ids.iter().map(|b| if p.name == "A" { collision[*b as usize] } else { 0 }).collect::<Vec<_>>(),
                "cells": def.iter().map(|e| json!({"tile": format!("{:016x}", fnv64(pattern(m, *e).iter().copied())), "vram_tile": e & 0x7FF, "hflip": e & 0x800 != 0, "vflip": e & 0x1000 != 0, "palette_line": (e >> 13) & 3, "priority": e & 0x8000 != 0})).collect::<Vec<_>>(),
                "uses": positions.len(), "first_uses_in_blocks": positions.iter().take(8).map(|(x, y)| [x, y]).collect::<Vec<_>>(),
                "opaque_pixels": opaque,
                "sizes": {"1x": [16, 16], "2x": [32, 32], "4x": [64, 64], "8x": [128, 128]},
            }));
            manifest_blocks.push(json!({"key": key, "file": file, "category": cat, "stages": [stage]}));
            n_blocks += 1;
        }
        for sy in (0..h as u32).step_by(SECTION_H as usize) {
            for sx in (0..w as u32).step_by(SECTION_W as usize) {
                let (sw, sh) = (SECTION_W.min(w as u32 - sx), SECTION_H.min(h as u32 - sy));
                let crop = |src: &Img| {
                    let mut c = Img::new(sw as usize, sh as usize);
                    for y in 0..sh as usize {
                        for x in 0..sw as usize {
                            c.px[y * c.w + x] = src.px[(sy as usize + y) * src.w + sx as usize + x];
                        }
                    }
                    c
                };
                let name = format!("{}_x{sx:05}_y{sy:04}", p.name);
                let file = format!("sections/{name}.png");
                let c = crop(&plane);
                cut(sx as usize * scale, sy as usize * scale, sw as usize * scale, sh as usize * scale).save(&out.join(&file)).map_err(io)?;
                crop(&guide).enlarge(scale).save(&out.join(format!("reference/sections/{name}_guide.png"))).map_err(io)?;
                Img { w: c.w, h: c.h, px: c.px.iter().map(|q| if q[3] > 0 { [255; 4] } else { [0, 0, 0, 255] }).collect() }
                    .enlarge(scale)
                    .save(&out.join(format!("reference/sections/{name}_mask.png")))
                    .map_err(io)?;
                sections_json.push(json!({"plane": p.name, "file": file, "x": sx, "y": sy, "w": sw, "h": sh,
                    "sizes": {"2x": [sw * 2, sh * 2], "4x": [sw * 4, sh * 4], "8x": [sw * 8, sh * 8]},
                    "guide": format!("reference/sections/{name}_guide.png"), "mask": format!("reference/sections/{name}_mask.png")}));
                manifest_sections.push(json!({"plane": p.name, "stage": stage, "x": sx, "y": sy, "w": sw, "h": sh, "file": file}));
            }
        }
    }
    // window (HUD) tiles
    let mut tiles = BTreeMap::new();
    let win_base = (m.vdp.reg[3] as usize & 0x3C) << 10;
    for cell in 0..64 * 32 {
        let e = u16::from_be_bytes([m.vdp.vram[win_base + cell * 2], m.vdp.vram[win_base + cell * 2 + 1]]);
        if e & 0x7FF != 0 {
            tiles.entry(tile_key(pattern(m, e), ((e >> 13) & 3) as u8)).or_insert(e & !0x1800);
        }
    }
    let mut manifest_tiles = Vec::new();
    for (key, e) in &tiles {
        let mut img = Img::new(8, 8);
        draw_cell(m, &pal, *e, &mut img, 0, 0);
        let file = format!("tiles/{key}.png");
        style.apply(&img, scale, false).save(&out.join(&file)).map_err(io)?;
        manifest_tiles.push(json!({"key": key, "file": file, "category": "hud"}));
    }
    let palette: Vec<String> = pal.iter().map(|c| format!("#{c:06X}")).collect();
    let manifest = json!({
        "format": crate::pack::FORMAT,
        "name": format!("Stage {stage} templates ({scale}x {style:?})"),
        "author": "coi-hd-export",
        "version": "1",
        "scale": scale,
        "blocks": manifest_blocks,
        "tiles": manifest_tiles,
        // sections are listed in metadata.json; add them to the manifest
        // when painted (blocks and sections of one plane would overlap)
        "sections": Value::Array(vec![]),
        "reference_palettes": {stage.to_string(): palette},
        "animated_tiles": {stage.to_string(): anim_tiles},
    });
    let meta = json!({
        "stage": stage, "level": m.ram.u16(0xFF44), "round": m.ram.u16(0xFF46), "scale": scale,
        "plane_size_px": plane_size(&m.vdp), "blocks": blocks_json, "sections": sections_json,
        "section_manifest_entries": manifest_sections, "hud_tiles": tiles.len(),
        "animated_vram_tiles": anim_tiles, "frames_watched": changes.frames_watched, "changing_palette_entries": cycled,
        "notes": [
            "Blocks are 16x16 original pixels (2x2 tiles); replacements must be exactly 16*scale square.",
            "Collision is per block id (CollisionTypes $FF1400); a block replacement cannot move it, but art that does not follow the original silhouette will look misaligned.",
            "Animated tiles (animated_vram_tiles, found by comparing VRAM frame to frame after the exported one) are drawn from the original or from blocks/tiles under sections; a block containing one is replaced only while it shows the exported frame.",
            "changing_palette_entries: CRAM entries that changed in the watched frames (palette cycling, or a fade if one happened); replacement art does not follow palette cycling.",
            "reference/ holds guides only (1x originals, masks, block grid + collision overlay); do not ship it in a pack.",
        ],
    });
    std::fs::write(out.join("manifest.json"), serde_json::to_string_pretty(&manifest).unwrap()).map_err(io)?;
    std::fs::write(out.join("metadata.json"), serde_json::to_string_pretty(&meta).unwrap()).map_err(io)?;
    std::fs::write(out.join("README.md"), README.replace("{scale}", &scale.to_string()).replace("{stage}", &stage.to_string())).map_err(io)?;
    Ok(format!(
        "stage {stage}: {n_blocks} distinct blocks, {} section slots, {} HUD tiles at {scale}x; animated plane tiles {}, changing palette entries {:?}",
        sections_json.len(), tiles.len(), anim_tiles.len(), cycled
    ))
}

const README: &str = "# Replacement art templates, stage {stage}, {scale}x

This folder is a working texture pack: every file under blocks/, tiles/
and sections/ is the original art enlarged {scale}x (nearest neighbour).
Paint over a file, keeping its size, and the game shows your version.

* blocks/A: the level (foreground) blocks, 16x16 original pixels each.
  blocks/B: the background blocks. A block appears wherever the level map
  uses it (metadata.json: uses, block ids, collision type).
* sections/: the whole planes cut into 512x256 pieces, for art that spans
  many blocks (trees, canopies, rock faces). To use a painted section, add
  its entry from metadata.json `section_manifest_entries` to manifest.json
  `sections`; a section wins over blocks where both exist.
* tiles/: the HUD (window plane) tiles, 8x8 original pixels.

Rules (the validator checks them):

1. Same size as the template: {scale} times the original exactly.
2. Transparent where the original is transparent (reference/*_mask.png:
   white = drawn, black = see-through). Keep edges where the original has
   them: the collision follows the original, not the art.
3. Blocks must join their neighbours seamlessly: paint with the section
   guides (reference/sections/*_guide.png: white block grid, collision
   overlay) and the 1x originals in reference/ beside you.

Suggested instructions for an image generator: \"Redraw this pixel art at
{scale}x resolution in the same style and composition; keep every outline,
silhouette and transparent area exactly where it is; do not add or move
objects; transparent background.\"
";
