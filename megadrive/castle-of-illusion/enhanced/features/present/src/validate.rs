//! Checks painted replacement art against the originals it replaces,
//! using a reference package from export.rs (metadata.json and the 1x
//! originals in reference/).
//!
//! Per block and section: size (as the loader), silhouette (the art's
//! opacity reduced to original pixels against the original's), missing
//! transparency, a likely offset (the shift that best matches the
//! silhouette), and seams between neighbouring sections. Sprites are not
//! replaceable yet, so there are no animation-frame or origin checks.

use crate::hd::HdImage;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    pub asset: String,
    pub text: String,
}

/// Opaque mask (true = drawn) of an image reduced to original pixels: a
/// cell counts as drawn when most of its texels have alpha >= 128.
pub fn reduce_mask(img: &HdImage, scale: usize) -> Vec<bool> {
    let (w, h) = (img.w / scale, img.h / scale);
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut n = 0;
            for j in 0..scale {
                for i in 0..scale {
                    n += (img.px[((y * scale + j) * img.w + x * scale + i) * 4 + 3] >= 128) as usize;
                }
            }
            out[y * w + x] = n * 2 > scale * scale;
        }
    }
    out
}

fn mask_1x(img: &HdImage, x0: usize, y0: usize, w: usize, h: usize) -> Vec<bool> {
    let mut o = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            o[y * w + x] = img.px[((y0 + y) * img.w + x0 + x) * 4 + 3] > 0;
        }
    }
    o
}

/// Silhouette comparison: (pixels that differ, best shift, pixels that
/// differ at the best shift).
pub fn silhouette(art: &[bool], orig: &[bool], w: usize, h: usize) -> (usize, (i32, i32), usize) {
    let diff_at = |dx: i32, dy: i32| {
        let mut d = 0;
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (ox, oy) = (x - dx, y - dy);
                if ox < 0 || oy < 0 || ox >= w as i32 || oy >= h as i32 {
                    continue;
                }
                d += (art[(y * w as i32 + x) as usize] != orig[(oy * w as i32 + ox) as usize]) as usize;
            }
        }
        d
    };
    let d0 = diff_at(0, 0);
    let mut best = ((0, 0), d0);
    for dy in -4..=4 {
        for dx in -4..=4 {
            let d = diff_at(dx, dy);
            if d < best.1 {
                best = ((dx, dy), d);
            }
        }
    }
    (d0, best.0, best.1)
}

fn check(findings: &mut Vec<Finding>, name: &str, art: &HdImage, scale: usize, orig: &[bool], w: usize, h: usize) {
    let mut add = |level, text: String| findings.push(Finding { level, asset: name.to_string(), text });
    if art.w != w * scale || art.h != h * scale {
        add(Level::Error, format!("{}x{} but {}x{} is needed at {scale}x", art.w, art.h, w * scale, h * scale));
        return;
    }
    let a = reduce_mask(art, scale);
    let n = w * h;
    let (d0, shift, d_best) = silhouette(&a, orig, w, h);
    let filled = a.iter().zip(orig).filter(|(x, o)| **x && !**o).count();
    let holes = a.iter().zip(orig).filter(|(x, o)| !**x && **o).count();
    let pct = 100.0 * d0 as f64 / n as f64;
    if orig.iter().any(|o| !o) && art.px.chunks(4).all(|p| p[3] == 255) {
        add(Level::Error, "no transparency, but the original has see-through pixels".into());
    }
    if d0 > 0 {
        let level = if pct > 2.0 { Level::Error } else { Level::Warning };
        add(level, format!("silhouette differs on {pct:.1}% of original pixels ({filled} filled where the original is see-through, {holes} see-through where it is drawn)"));
    }
    if shift != (0, 0) && d_best * 2 < d0 {
        add(Level::Error, format!("art looks shifted by {shift:?} original pixels (silhouette difference {d0} at (0,0), {d_best} there)"));
    }
}

fn px(im: &HdImage, x: usize, y: usize) -> &[u8] {
    &im.px[(y * im.w + x) * 4..][..4]
}

/// Mean colour difference across the shared edge of two horizontally
/// adjacent sections, and inside the left one next to it.
fn seam(left: &HdImage, right: &HdImage) -> Option<(f64, f64)> {
    if left.h != right.h || left.w < 2 {
        return None;
    }
    let d = |p: &[u8], q: &[u8]| (0..3).map(|k| (p[k] as f64 - q[k] as f64).abs()).sum::<f64>() / 3.0;
    let (mut across, mut inside, mut n) = (0.0, 0.0, 0usize);
    for y in 0..left.h {
        let (l1, l0, r0) = (px(left, left.w - 2, y), px(left, left.w - 1, y), px(right, 0, y));
        if l1[3] > 128 && l0[3] > 128 && r0[3] > 128 {
            across += d(l0, r0);
            inside += d(l1, l0);
            n += 1;
        }
    }
    (n > 0).then(|| (across / n as f64, inside / n as f64))
}

/// Validates the pack in `pack` against the reference package `template`.
pub fn validate(pack: &Path, template: &Path) -> Result<Vec<Finding>, String> {
    let read = |p: &Path| -> Result<Value, String> {
        serde_json::from_str(&std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?).map_err(|e| format!("{}: {e}", p.display()))
    };
    let man = read(&pack.join("manifest.json"))?;
    let meta = read(&template.join("metadata.json"))?;
    let default_scale = man["scale"].as_u64().ok_or("manifest: no scale")? as usize;
    let stage = meta["stage"].as_u64().unwrap_or(0);
    let mut f = Vec::new();
    let load = |file: &str, f: &mut Vec<Finding>| match HdImage::load(&pack.join(file)) {
        Ok(i) => Some(i),
        Err(e) => {
            f.push(Finding { level: Level::Error, asset: file.into(), text: e });
            None
        }
    };
    let blocks = meta["blocks"].as_array().cloned().unwrap_or_default();
    for e in man["blocks"].as_array().into_iter().flatten() {
        let (key, file) = (e["key"].as_str().unwrap_or(""), e["file"].as_str().unwrap_or(""));
        let scale = e["scale"].as_u64().map_or(default_scale, |s| s as usize);
        let Some(b) = blocks.iter().find(|b| b["key"] == key) else {
            f.push(Finding { level: Level::Info, asset: file.into(), text: format!("block {key} is not used in stage {stage}") });
            continue;
        };
        let plane = b["plane"].as_str().unwrap_or("A");
        let Ok(orig) = HdImage::load(&template.join(format!("reference/blocks/{plane}/{key}_1x.png"))) else { continue };
        if let Some(art) = load(file, &mut f) {
            check(&mut f, file, &art, scale, &mask_1x(&orig, 0, 0, 16, 16), 16, 16);
        }
    }
    let mut secs: Vec<(String, u64, u64, u64, HdImage)> = Vec::new();
    for e in man["sections"].as_array().into_iter().flatten() {
        if e["stage"].as_u64() != Some(stage) {
            continue;
        }
        let file = e["file"].as_str().unwrap_or("");
        let plane = e["plane"].as_str().unwrap_or("A");
        let g = |k: &str| e[k].as_u64().unwrap_or(0);
        let scale = e["scale"].as_u64().map_or(default_scale, |s| s as usize);
        let Ok(orig) = HdImage::load(&template.join(format!("reference/planes/{plane}_1x.png"))) else { continue };
        let (x, y, w, h) = (g("x") as usize, g("y") as usize, g("w") as usize, g("h") as usize);
        if x + w > orig.w || y + h > orig.h {
            f.push(Finding { level: Level::Error, asset: file.into(), text: format!("section {x},{y} {w}x{h} lies outside the {}x{} plane", orig.w, orig.h) });
            continue;
        }
        if let Some(art) = load(file, &mut f) {
            check(&mut f, file, &art, scale, &mask_1x(&orig, x, y, w, h), w, h);
            secs.push((plane.to_string(), g("x"), g("y"), g("w"), art));
        }
    }
    for (pa, xa, ya, wa, ia) in &secs {
        for (pb, xb, yb, _, ib) in &secs {
            if pa == pb && ya == yb && xa + wa == *xb {
                if let Some((across, inside)) = seam(ia, ib) {
                    if across > 12.0 && across > 3.0 * inside.max(1.0) {
                        f.push(Finding { level: Level::Warning, asset: format!("{pa} x={xa}|x={xb}"), text: format!("visible seam: colour step {across:.0} across the join, {inside:.0} beside it") });
                    }
                }
            }
        }
    }
    f.sort_by(|a, b| b.level.cmp(&a.level).then(a.asset.cmp(&b.asset)));
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> HdImage {
        HdImage { w, h, px: (0..w * h).flat_map(|i| f(i % w, i / w)).collect() }
    }

    #[test]
    fn exact_art_passes_and_shifted_art_is_caught() {
        // original: a 6x6 square at (5,5) in 16x16
        let orig: Vec<bool> = (0..256).map(|i| (5..11).contains(&(i % 16)) && (5..11).contains(&(i / 16))).collect();
        let at = |dx: usize| img(64, 64, move |x, y| if (5 + dx..11 + dx).contains(&(x / 4)) && (5..11).contains(&(y / 4)) { [9, 9, 9, 255] } else { [0; 4] });
        let mut f = Vec::new();
        check(&mut f, "ok", &at(0), 4, &orig, 16, 16);
        assert!(f.is_empty(), "{f:?}");
        check(&mut f, "shifted", &at(2), 4, &orig, 16, 16);
        assert!(f.iter().any(|x| x.text.contains("shifted by (2, 0)")), "{f:?}");
    }

    #[test]
    fn wrong_size_and_missing_alpha_are_errors() {
        let orig: Vec<bool> = (0..256).map(|i| i % 2 == 0).collect();
        let mut f = Vec::new();
        check(&mut f, "small", &img(60, 64, |_, _| [0; 4]), 4, &orig, 16, 16);
        check(&mut f, "opaque", &img(64, 64, |_, _| [1, 2, 3, 255]), 4, &orig, 16, 16);
        assert!(f.iter().any(|x| x.asset == "small" && x.level == Level::Error));
        assert!(f.iter().any(|x| x.asset == "opaque" && x.text.contains("no transparency")));
    }
}

/// Checks a pack's sprite entries against the ROM: each key names a frame
/// mapping (m{MAPPING}{n|h}{BASE}), the image is that frame's box times
/// the scale, and it draws something. The silhouette is not checked here
/// (it depends on the art in VRAM at run time): coi-hd-play reports
/// sprites drawn with a wrong size, and coi-sprite-identity checks
/// placement end to end.
pub fn validate_sprites(pack: &Path, rom: &[u8]) -> Result<Vec<Finding>, String> {
    use crate::sprites::{frame_size, mapping_at, parse_key};
    let text = std::fs::read_to_string(pack.join("manifest.json")).map_err(|e| format!("manifest.json: {e}"))?;
    let m: crate::pack::Manifest = serde_json::from_str(&text).map_err(|e| format!("manifest.json: {e}"))?;
    let mut out = vec![];
    let mut f = |level, asset: &str, text: String| out.push(Finding { level, asset: asset.to_string(), text });
    let mut seen = std::collections::HashSet::new();
    for e in &m.sprites {
        if !seen.insert(e.key.clone()) {
            f(Level::Error, &e.key, "duplicate key (only the last entry is used)".into());
        }
        let Some((addr, mirrored, _base)) = parse_key(&e.key) else {
            f(Level::Error, &e.key, "not a frame key m{MAPPING:06X}{n|h}{BASE:04X}".into());
            continue;
        };
        let Some((w, h)) = mapping_at(rom, addr, mirrored).as_ref().and_then(frame_size) else {
            f(Level::Error, &e.key, format!("no frame mapping with pieces at ${addr:06X}"));
            continue;
        };
        let scale = e.scale.unwrap_or(m.scale);
        let img = match crate::hd::HdImage::load(&pack.join(&e.file)) {
            Ok(i) => i,
            Err(err) => {
                f(Level::Error, &e.key, err);
                continue;
            }
        };
        if (img.w, img.h) != (w * scale, h * scale) {
            f(Level::Error, &e.key, format!("{}: {}x{}, but the frame is {w}x{h}: needs {}x{} at scale {scale}", e.file, img.w, img.h, w * scale, h * scale));
        }
        if !img.px.chunks(4).any(|p| p[3] != 0) {
            f(Level::Warning, &e.key, format!("{}: fully transparent", e.file));
        }
        if e.category.is_none() {
            f(Level::Info, &e.key, "no category (counts as objects in Hybrid mode)".into());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod sprite_tests {
    use super::*;

    #[test]
    fn sprite_entries_are_checked_against_the_rom() {
        // a ROM with one frame mapping at $100: one 16x8 piece (size 0b0100)
        let mut rom = vec![0u8; 0x200];
        rom[0x100..0x10B].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0xF8, 0x04, 0x00, 0x10, 0xF8]);
        let dir = std::env::temp_dir().join(format!("coi-sprite-val-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = |name: &str, w: u32, h: u32| {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            let mut e = png::Encoder::new(f, w, h);
            e.set_color(png::ColorType::Rgba);
            e.write_header().unwrap().write_image_data(&vec![255; (w * h * 4) as usize]).unwrap();
        };
        png("good.png", 64, 32);
        png("bad.png", 60, 32);
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"format":1,"name":"t","scale":4,"sprites":[
                {"key":"m000100n0040","file":"good.png","category":"player"},
                {"key":"m000100h0040","file":"bad.png","category":"player"},
                {"key":"s0123","file":"good.png"},
                {"key":"m000180n0000","file":"good.png"}]}"#,
        )
        .unwrap();
        let f = validate_sprites(&dir, &rom).unwrap();
        let errors: Vec<&str> = f.iter().filter(|x| x.level == Level::Error).map(|x| x.asset.as_str()).collect();
        assert_eq!(errors, ["m000100h0040", "s0123", "m000180n0000"], "{f:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
