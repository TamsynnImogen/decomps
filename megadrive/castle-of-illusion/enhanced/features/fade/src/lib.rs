//! Smooth palette fades: the console shows 8 levels per colour channel, so
//! the game's fades step visibly (to black over a few frames per step, and
//! the slow 64-step fades in places). The game fades in several ways (its
//! fade routines, `FadeRequest` $FFF340, and objects such as $11, $12, $16,
//! $17, $1A, $26, $B4 that fade their own palette lines), so this works on
//! what is shown rather than on any one routine: each of the 64 colours
//! glides between the game's steps at full 24-bit precision.
//!
//! A change of at most one level per channel is a fade step: the shown
//! colour moves from where it is to the new value over as many frames as
//! the previous step of that colour took (2 if unknown, at most 16), so a
//! fade keeps its speed and only gains smoothness, lagging by at most one
//! step. Anything larger (a new palette, a flash) is shown at once. The
//! game's state is never touched: this is presentation only.

/// One colour's state.
#[derive(Clone, Copy, Default)]
struct Glide {
    /// Shown colour at the start of the glide, channels in 1/256 levels.
    from: [i32; 3],
    /// The game's colour, channels in levels (0-7).
    to: [i32; 3],
    start: u64,
    len: u64,
    /// Frame of the last change, for the next glide's length.
    last_change: Option<u64>,
}

const MAX_GLIDE: u64 = 16;
const DEFAULT_GLIDE: u64 = 2;

fn levels(c: u16) -> [i32; 3] {
    [((c >> 1) & 7) as i32, ((c >> 5) & 7) as i32, ((c >> 9) & 7) as i32]
}

/// 8-bit value of a level scaled by 256 (0..=7*256), expanded as the
/// faithful renderer expands 3-bit levels (render::rgb), so a finished
/// glide shows exactly the faithful colour.
fn to8(l256: i32) -> u32 {
    let e = |l: i32| ((l << 5) | (l << 2) | (l >> 1)) as i32;
    let lo = l256 >> 8;
    let frac = l256 & 255;
    if frac == 0 {
        return e(lo) as u32;
    }
    let (a, b) = (e(lo), e((lo + 1).min(7)));
    (a + ((b - a) * frac + 128) / 256) as u32
}

pub struct FadeSmoother {
    g: [Glide; 64],
    started: bool,
}

impl Default for FadeSmoother {
    fn default() -> Self {
        FadeSmoother { g: [Glide::default(); 64], started: false }
    }
}

impl FadeSmoother {
    pub fn new() -> Self {
        Self::default()
    }

    fn shown256(g: &Glide, frame: u64) -> [i32; 3] {
        let to = g.to.map(|v| v * 256);
        if g.len == 0 || frame >= g.start + g.len {
            return to;
        }
        let t = (frame - g.start) as i32;
        let n = g.len as i32;
        [0, 1, 2].map(|k| g.from[k] + (to[k] - g.from[k]) * t / n)
    }

    /// Takes the game's palette (CRAM, ----BBB-GGG-RRR-) as shown in
    /// `frame` and returns the colours to display, 0x00RRGGBB.
    pub fn update(&mut self, cram: &[u16; 64], frame: u64) -> [u32; 64] {
        let mut out = [0u32; 64];
        for (i, &c) in cram.iter().enumerate() {
            let new = levels(c);
            let g = &mut self.g[i];
            if !self.started {
                *g = Glide { to: new, from: new.map(|v| v * 256), ..Default::default() };
            } else if new != g.to {
                let step = (0..3).all(|k| (new[k] - g.to[k]).abs() <= 1);
                if step {
                    let len = g.last_change.map_or(DEFAULT_GLIDE, |l| (frame - l).clamp(1, MAX_GLIDE));
                    let from = Self::shown256(g, frame);
                    *g = Glide { from, to: new, start: frame, len, last_change: Some(frame) };
                } else {
                    *g = Glide { from: new.map(|v| v * 256), to: new, start: frame, len: 0, last_change: Some(frame) };
                }
            }
            let s = Self::shown256(g, frame);
            out[i] = (to8(s[0]) << 16) | (to8(s[1]) << 8) | to8(s[2]);
        }
        self.started = true;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(r: u16, g: u16, b: u16) -> u16 {
        (b << 9) | (g << 5) | (r << 1)
    }
    fn red(c: u32) -> u32 {
        c >> 16
    }

    #[test]
    fn steady_palette_is_the_faithful_colour() {
        let mut f = FadeSmoother::new();
        let mut cram = [0u16; 64];
        cram[1] = md(7, 3, 0);
        for frame in 0..10 {
            let p = f.update(&cram, frame);
            assert_eq!(p[1], 0xFF6D00);
        }
    }

    #[test]
    fn a_stepped_fade_becomes_smooth_and_keeps_its_speed() {
        let mut f = FadeSmoother::new();
        let mut cram = [0u16; 64];
        // the game steps red 7 -> 0, one level every 4 frames
        let mut shown = Vec::new();
        for frame in 0..40u64 {
            let level = 7u16.saturating_sub((frame / 4) as u16);
            cram[0] = md(level, 0, 0);
            shown.push(red(f.update(&cram, frame)[0]));
        }
        // monotonic, and many more distinct values than the 8 levels
        assert!(shown.windows(2).all(|w| w[1] <= w[0]));
        let distinct: std::collections::BTreeSet<_> = shown.iter().collect();
        assert!(distinct.len() > 20, "{} distinct values", distinct.len());
        // ends at black no later than one step after the game does
        assert_eq!(shown[28 + 4], 0);
    }

    #[test]
    fn a_new_palette_is_shown_at_once() {
        let mut f = FadeSmoother::new();
        let mut cram = [0u16; 64];
        cram[5] = md(0, 0, 0);
        f.update(&cram, 0);
        cram[5] = md(7, 7, 7);
        assert_eq!(f.update(&cram, 1)[5], 0xFFFFFF);
    }
}
