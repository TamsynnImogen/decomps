//! Replacement art for a plane: an RGBA image standing for a rectangle of
//! the original plane (or level), sampled with bilinear filtering at any
//! output scale. Sprites, scrolling and priorities stay the game's
//! (lib.rs `layers`): only the colours of a plane's pixels are replaced.

use std::path::Path;

pub struct HdImage {
    pub w: usize,
    pub h: usize,
    /// RGBA, 8 bits per channel.
    pub px: Vec<u8>,
}

/// PNG files decoded so far (to show that none are decoded during play).
pub static DECODED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl HdImage {
    pub fn load(path: &Path) -> Result<HdImage, String> {
        DECODED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut d = png::Decoder::new(std::io::BufReader::new(f));
        d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = d.read_info().map_err(|e| format!("{}: {e}", path.display()))?;
        let mut buf = vec![0; r.output_buffer_size().ok_or("image too large")?];
        let info = r.next_frame(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        let (w, h) = (info.width as usize, info.height as usize);
        let px = match info.color_type {
            png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
            png::ColorType::Rgb => buf[..w * h * 3].chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => buf[..w * h * 2].chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            png::ColorType::Grayscale => buf[..w * h].iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => return Err("indexed PNG after EXPAND".into()),
        };
        Ok(HdImage { w, h, px })
    }

    fn texel(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.w as i64 - 1) as usize;
        let y = y.clamp(0, self.h as i64 - 1) as usize;
        let i = (y * self.w + x) * 4;
        let p = &self.px[i..i + 4];
        let a = p[3] as f32 / 255.0;
        // premultiplied, for filtering across transparent edges
        [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, a]
    }

    /// Bilinear sample at image coordinates (premultiplied RGBA).
    pub fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let a = self.texel(x0, y0);
        let b = self.texel(x0 + 1, y0);
        let c = self.texel(x0, y0 + 1);
        let d = self.texel(x0 + 1, y0 + 1);
        let mut o = [0f32; 4];
        for k in 0..4 {
            o[k] = (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
        }
        o
    }
}

/// An image standing for `size` original pixels of a plane, from the
/// image rectangle `src` (x, y, w, h).
pub struct HdPlane {
    pub img: HdImage,
    pub src: (f32, f32, f32, f32),
    pub size: (f32, f32),
    /// Pixels darker than this (sum of R, G, B) count as transparent: for
    /// art delivered on a black background instead of with alpha.
    pub key_black: Option<f32>,
}

impl HdPlane {
    /// Premultiplied RGBA at original-plane coordinates (fractional).
    pub fn at(&self, x: f32, y: f32) -> [f32; 4] {
        let u = self.src.0 + x / self.size.0 * self.src.2;
        let v = self.src.1 + y / self.size.1 * self.src.3;
        let mut p = self.img.sample(u, v);
        if let Some(k) = self.key_black {
            let lum = (p[0] + p[1] + p[2]) / p[3].max(1e-6);
            // fade out over a band below the threshold
            let t = ((lum - k * 0.5) / (k * 0.5)).clamp(0.0, 1.0);
            for c in p.iter_mut() {
                *c *= t;
            }
        }
        p
    }
}
