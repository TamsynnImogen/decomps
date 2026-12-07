//! Texture packs: replacement art for the game's graphics, outside the
//! game data (docs/hd-texture-packs.md for the format).
//!
//! Replacement units, from smallest to largest:
//! * tile: one 8x8 VDP tile pattern in one palette line, wherever it is
//!   drawn (planes, window/HUD), flips applied by the renderer;
//! * block: one 16x16 block (2x2 tiles with their flips and palette
//!   lines), the unit of the level maps and of collision;
//! * section: a rectangle of a whole plane, in level coordinates for plane
//!   A (the level) and plane coordinates for plane B, for one stage.
//!
//! Keys are content hashes (FNV-1a 64 over the tile pattern bytes as the
//! VDP holds them), so they do not depend on where the game put a tile in
//! VRAM and the same art reused anywhere maps to one replacement.

use crate::hd::HdImage;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const FORMAT: u32 = 1;

/// FNV-1a 64.
pub fn fnv64(bytes: impl IntoIterator<Item = u8>) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Key of a tile pattern (32 bytes) in palette line `line`.
pub fn tile_key(pattern: &[u8], line: u8) -> String {
    format!("{:016x}-{}", fnv64(pattern.iter().copied()), line)
}

/// Key of a block: its four cells (top-left, top-right, bottom-left,
/// bottom-right) as (pattern, flip bits, palette line).
pub fn block_key(cells: &[(&[u8], u8, u8); 4]) -> String {
    let mut bytes = Vec::with_capacity(4 * 34);
    for (p, flip, line) in cells {
        bytes.extend_from_slice(p);
        bytes.push(*flip);
        bytes.push(*line);
    }
    format!("b{:016x}", fnv64(bytes))
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Foreground,
    Background,
    Player,
    Enemies,
    Objects,
    Collectibles,
    Effects,
    Hud,
    Fonts,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plane {
    A,
    B,
}

#[derive(Deserialize)]
pub struct AssetEntry {
    pub key: String,
    pub file: String,
    /// Replacement scale; defaults to the manifest's.
    pub scale: Option<usize>,
    /// Only in these stages (default: everywhere).
    pub stages: Option<Vec<u16>>,
    pub category: Option<Category>,
    /// Keep only the pixels the original draws (multiply alpha by the
    /// original's opacity).
    #[serde(default)]
    pub clip: bool,
    /// Only outside levels (title, story, menus, intermissions).
    #[serde(default)]
    pub outside_levels: bool,
    /// Sprites: the silhouette of the original frame the art was made for
    /// (`sprites::silhouette`, 16 hex digits). When given, the art is only
    /// used while the frame's art in VRAM has this silhouette: one mapping
    /// can show different art (Mickey's title-screen frames use in-game
    /// mappings with other tiles loaded).
    pub silhouette: Option<String>,
}

#[derive(Deserialize)]
pub struct SectionEntry {
    pub plane: Plane,
    pub stage: u16,
    /// Rectangle in original pixels: level coordinates for plane A, plane
    /// coordinates for plane B.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub file: String,
    pub scale: Option<usize>,
    pub category: Option<Category>,
    #[serde(default)]
    pub clip: bool,
}

#[derive(Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    /// SHA-256 of the ROM revisions the pack was made for.
    #[serde(default)]
    pub game: Vec<String>,
    pub scale: usize,
    #[serde(default)]
    pub tiles: Vec<AssetEntry>,
    #[serde(default)]
    pub blocks: Vec<AssetEntry>,
    #[serde(default)]
    pub sections: Vec<SectionEntry>,
    /// Object sprite frames, keyed `m{MAPPING}{n|h}{BASE}` (sprites.rs);
    /// the image is the frame's original image times the scale, origin at
    /// the same place (checked when drawn: wrong sizes are reported and the
    /// fallback is drawn).
    #[serde(default)]
    pub sprites: Vec<AssetEntry>,
    /// The palette the art was made against, per stage (64 colours as
    /// "#RRGGBB"); used to follow the game's fades (renderer).
    #[serde(default)]
    pub reference_palettes: HashMap<String, Vec<String>>,
    /// Per stage, VRAM tile indices the game animates (rewrites at run
    /// time); sections are not drawn over cells using them, which are left
    /// to blocks, tiles or the original.
    #[serde(default)]
    pub animated_tiles: HashMap<String, Vec<u16>>,
}

pub struct Asset {
    pub img: HdImage,
    pub scale: usize,
    pub stages: Option<Vec<u16>>,
    pub category: Category,
    pub clip: bool,
    pub outside_levels: bool,
    pub silhouette: Option<u64>,
}

pub struct Section {
    pub plane: Plane,
    pub stage: u16,
    pub rect: (u32, u32, u32, u32),
    pub asset: Asset,
}

/// Loaded packs, merged: later packs override earlier ones (load order).
#[derive(Default)]
pub struct Packs {
    pub names: Vec<String>,
    pub tiles: HashMap<String, Vec<Asset>>,
    pub blocks: HashMap<String, Vec<Asset>>,
    pub sections: Vec<Section>,
    pub sprites: HashMap<String, Vec<Asset>>,
    pub reference_palettes: HashMap<u16, [u32; 64]>,
    pub animated_tiles: HashMap<u16, std::collections::HashSet<u16>>,
    /// Problems found while loading (wrong sizes, missing files): those
    /// assets are left out and the original is drawn.
    pub problems: Vec<String>,
}

/// A pack file path: relative, inside the pack (no `..`, no root).
fn inside(dir: &Path, file: &str) -> Result<PathBuf, String> {
    let p = Path::new(file);
    if p.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        Ok(dir.join(p))
    } else {
        Err(format!("{file}: file paths must be relative and stay inside the pack"))
    }
}

fn parse_colour(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim_start_matches('#'), 16).ok()
}

impl Packs {
    /// Loads packs in order (each a directory holding manifest.json).
    pub fn load(dirs: &[PathBuf]) -> Packs {
        let mut p = Packs::default();
        for d in dirs {
            if let Err(e) = p.load_one(d) {
                p.problems.push(format!("{}: {e}", d.display()));
            }
        }
        p
    }

    fn load_one(&mut self, dir: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(dir.join("manifest.json")).map_err(|e| format!("manifest.json: {e}"))?;
        let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("manifest.json: {e}"))?;
        if m.format != FORMAT {
            return Err(format!("format {} not supported (expected {FORMAT})", m.format));
        }
        self.names.push(m.name.clone());
        let default_cat = |c: Option<Category>, d| c.unwrap_or(d);
        let load = |e: &AssetEntry, size: Option<usize>, cat: Category, problems: &mut Vec<String>| -> Option<Asset> {
            let scale = e.scale.unwrap_or(m.scale);
            let img = match inside(dir, &e.file).and_then(|p| HdImage::load(&p)) {
                Ok(i) => i,
                Err(err) => {
                    problems.push(format!("{}: {}: {err}", m.name, e.file));
                    return None;
                }
            };
            if let Some(size) = size.filter(|&n| img.w != n * scale || img.h != n * scale) {
                problems.push(format!(
                    "{}: {}: {}x{} but a {size}x{size} original at scale {scale} needs {}x{}; original kept",
                    m.name, e.file, img.w, img.h, size * scale, size * scale
                ));
                return None;
            }
            Some(Asset { img, scale, stages: e.stages.clone(), category: default_cat(e.category, cat), clip: e.clip, outside_levels: e.outside_levels, silhouette: e.silhouette.as_deref().and_then(|h| u64::from_str_radix(h, 16).ok()) })
        };
        for e in &m.tiles {
            if let Some(a) = load(e, Some(8), Category::Foreground, &mut self.problems) {
                self.tiles.entry(e.key.clone()).or_default().insert(0, a);
            }
        }
        for e in &m.blocks {
            if let Some(a) = load(e, Some(16), Category::Foreground, &mut self.problems) {
                self.blocks.entry(e.key.clone()).or_default().insert(0, a);
            }
        }
        for e in &m.sprites {
            if !e.key.starts_with('m') {
                self.problems.push(format!("{}: sprite key {}: not a frame key (m{{MAPPING}}{{n|h}}{{BASE}})", m.name, e.key));
                continue;
            }
            if let Some(a) = load(e, None, Category::Objects, &mut self.problems) {
                self.sprites.entry(e.key.clone()).or_default().insert(0, a);
            }
        }
        for s in &m.sections {
            let scale = s.scale.unwrap_or(m.scale);
            match inside(dir, &s.file).and_then(|p| HdImage::load(&p)) {
                Err(err) => self.problems.push(format!("{}: {}: {err}", m.name, s.file)),
                Ok(img) if img.w != (s.w as usize) * scale || img.h != (s.h as usize) * scale => self.problems.push(format!(
                    "{}: {}: {}x{} but a {}x{} section at scale {scale} needs {}x{}; original kept",
                    m.name, s.file, img.w, img.h, s.w, s.h, s.w as usize * scale, s.h as usize * scale
                )),
                Ok(img) => self.sections.insert(
                    0,
                    Section {
                        plane: s.plane,
                        stage: s.stage,
                        rect: (s.x, s.y, s.w, s.h),
                        asset: Asset {
                            img,
                            scale,
                            stages: None,
                            category: s.category.unwrap_or(if s.plane == Plane::A { Category::Foreground } else { Category::Background }),
                            clip: s.clip,
                            outside_levels: false,
                            silhouette: None,
                        },
                    },
                ),
            }
        }
        for (stage, tiles) in &m.animated_tiles {
            match stage.parse::<u16>() {
                Ok(st) => self.animated_tiles.entry(st).or_default().extend(tiles.iter().map(|t| t & 0x7FF)),
                Err(_) => self.problems.push(format!("{}: animated_tiles: bad stage {stage}", m.name)),
            }
        }
        for (stage, cols) in &m.reference_palettes {
            let (Ok(st), true) = (stage.parse::<u16>(), cols.len() == 64) else {
                self.problems.push(format!("{}: reference palette {stage}: needs 64 colours", m.name));
                continue;
            };
            let mut p = [0u32; 64];
            for (o, c) in p.iter_mut().zip(cols) {
                *o = parse_colour(c).unwrap_or(0);
            }
            self.reference_palettes.insert(st, p);
        }
        Ok(())
    }

    /// The first (highest-priority) asset usable in `stage`.
    pub fn pick<'a>(list: Option<&'a Vec<Asset>>, stage: Option<u16>, enabled: &dyn Fn(Category) -> bool) -> Option<&'a Asset> {
        list?.iter().find(|a| enabled(a.category) && !(a.outside_levels && stage.is_some()) && a.stages.as_ref().is_none_or(|s| stage.is_some_and(|st| s.contains(&st))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_must_stay_inside_the_pack() {
        let d = Path::new("/packs/a");
        assert!(inside(d, "blocks/A/x.png").is_ok());
        assert!(inside(d, "../b/x.png").is_err());
        assert!(inside(d, "/etc/x.png").is_err());
        assert!(inside(d, "./x.png").is_err());
    }

    #[test]
    fn wrong_sizes_are_reported_and_left_out() {
        let dir = std::env::temp_dir().join(format!("coi-pack-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("b")).unwrap();
        let png = |path: &Path, w: u32, h: u32| {
            let f = std::fs::File::create(path).unwrap();
            let mut e = png::Encoder::new(f, w, h);
            e.set_color(png::ColorType::Rgba);
            e.write_header().unwrap().write_image_data(&vec![0; (w * h * 4) as usize]).unwrap();
        };
        png(&dir.join("b/good.png"), 64, 64);
        png(&dir.join("b/bad.png"), 60, 64);
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"format":1,"name":"t","scale":4,"blocks":[{"key":"k1","file":"b/good.png"},{"key":"k2","file":"b/bad.png"},{"key":"k3","file":"../x.png"}]}"#,
        )
        .unwrap();
        let p = Packs::load(&[dir.clone()]);
        assert!(p.blocks.contains_key("k1"));
        assert!(!p.blocks.contains_key("k2") && !p.blocks.contains_key("k3"));
        assert_eq!(p.problems.len(), 2, "{:?}", p.problems);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
