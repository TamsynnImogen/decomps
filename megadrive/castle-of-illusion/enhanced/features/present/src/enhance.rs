//! The "Enhanced" picture: the edge-aware 4x filter of coi-enhanced
//! (enhanced/frontend/src/upscale.rs: Scale2x, then a quarter-pixel
//! bilinear doubling), copied here unchanged because that crate is a
//! binary in another workspace being changed by another agent. To be
//! shared when the HD renderer is wired into coi-enhanced.
//!
//! The HD renderer uses it as a fallback: where an output pixel shows only
//! original art (nothing replaced visible), it can show this picture's
//! pixel instead of the original pixel enlarged.

/// The enhanced picture of a 0x00RRGGBB frame at 1x (scale 4), 2x
/// (Scale2x only) or the original enlarged (other scales).
pub fn enhance(src: &[u32], w: usize, h: usize, scale: usize) -> Vec<u32> {
    match scale {
        4 => {
            let mut d = vec![0; w * h * 4];
            scale2x(src, &mut d, w, h);
            let mut out = vec![0; w * h * 16];
            antialias2x(&d, &mut out, w * 2, h * 2);
            out
        }
        2 => {
            let mut d = vec![0; w * h * 4];
            scale2x(src, &mut d, w, h);
            d
        }
        s => {
            let mut out = vec![0; w * h * s * s];
            for y in 0..h * s {
                for x in 0..w * s {
                    out[y * w * s + x] = src[(y / s) * w + x / s];
                }
            }
            out
        }
    }
}

/// Scale2x. Extend a matching horizontal and vertical neighbor into a corner
/// when the opposite neighbors differ. Isolated pixels and flat fills survive.
pub fn scale2x(source: &[u32], output: &mut [u32], width: usize, height: usize) {
    let stride = width * 2;
    for y in 0..height {
        let src = y * width;
        let north = y.saturating_sub(1) * width;
        let south = (y + 1).min(height - 1) * width;
        let (top, bottom) = output[y * stride * 2..][..stride * 2].split_at_mut(stride);
        for x in 0..width {
            let center = source[src + x];
            let up = source[north + x];
            let down = source[south + x];
            let left = source[src + x.saturating_sub(1)];
            let right = source[src + (x + 1).min(width - 1)];
            let corner = |horizontal, vertical| {
                if up != down && left != right && horizontal == vertical {
                    horizontal
                } else {
                    center
                }
            };
            top[x * 2] = corner(left, up);
            top[x * 2 + 1] = corner(right, up);
            bottom[x * 2] = corner(left, down);
            bottom[x * 2 + 1] = corner(right, down);
        }
    }
}

/// Double the edge-directed frame with quarter-pixel bilinear samples.
/// This gives narrow, full RGB transitions and leaves solid colors intact.
pub fn antialias2x(source: &[u32], output: &mut [u32], width: usize, height: usize) {
    let stride = width * 2;
    for y in 0..height {
        let src = y * width;
        let north = y.saturating_sub(1) * width;
        let south = (y + 1).min(height - 1) * width;
        let (top, bottom) = output[y * stride * 2..][..stride * 2].split_at_mut(stride);
        for x in 0..width {
            let left = x.saturating_sub(1);
            let right = (x + 1).min(width - 1);
            let center = source[src + x];
            let west = source[src + left];
            let east = source[src + right];
            let up = source[north + x];
            let down = source[south + x];
            top[x * 2] = sample(center, west, up, source[north + left]);
            top[x * 2 + 1] = sample(center, east, up, source[north + right]);
            bottom[x * 2] = sample(center, west, down, source[south + left]);
            bottom[x * 2 + 1] = sample(center, east, down, source[south + right]);
        }
    }
}

fn sample(center: u32, horizontal: u32, vertical: u32, diagonal: u32) -> u32 {
    // Red and blue can be weighted together because their 12-bit sums fit
    // independently. Green occupies the intervening byte in the result.
    const RB: u32 = 0x00FF00FF;
    const G: u32 = 0x0000FF00;
    let weighted = |mask| {
        (center & mask) * 9 + (horizontal & mask) * 3 + (vertical & mask) * 3 + (diagonal & mask)
    };
    (((weighted(RB) + 0x00080008) >> 4) & RB)
        | (((weighted(G) + 0x00000800) >> 4) & G)
}


/// One pixel of `enhance(src, w, h, 4)` at output (x, y), computed alone
/// (the same arithmetic), for pictures that need only a few such pixels.
pub fn enhanced_at(src: &[u32], w: usize, h: usize, x: usize, y: usize) -> u32 {
    // the Scale2x picture (2w x 2h) at (dx, dy)
    let doubled = |dx: usize, dy: usize| -> u32 {
        let (sx, sy) = (dx / 2, dy / 2);
        let at = |x: usize, y: usize| src[y * w + x];
        let center = at(sx, sy);
        let up = at(sx, sy.saturating_sub(1));
        let down = at(sx, (sy + 1).min(h - 1));
        let left = at(sx.saturating_sub(1), sy);
        let right = at((sx + 1).min(w - 1), sy);
        let horizontal = if dx % 2 == 0 { left } else { right };
        let vertical = if dy % 2 == 0 { up } else { down };
        if up != down && left != right && horizontal == vertical {
            horizontal
        } else {
            center
        }
    };
    let (w2, h2) = (w * 2, h * 2);
    let (cx, cy) = (x / 2, y / 2);
    let side_x = if x % 2 == 0 { cx.saturating_sub(1) } else { (cx + 1).min(w2 - 1) };
    let side_y = if y % 2 == 0 { cy.saturating_sub(1) } else { (cy + 1).min(h2 - 1) };
    sample(doubled(cx, cy), doubled(side_x, cy), doubled(cx, side_y), doubled(side_x, side_y))
}

#[cfg(test)]
mod pixel_tests {
    use super::*;

    #[test]
    fn single_pixels_match_the_whole_picture() {
        let (w, h) = (37, 23);
        let mut seed = 12345u32;
        let src: Vec<u32> = (0..w * h)
            .map(|_| {
                seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
                [0x000000, 0xFF0000, 0x00FF00, 0x2040FF][(seed >> 16) as usize % 4]
            })
            .collect();
        let all = enhance(&src, w, h, 4);
        for y in 0..h * 4 {
            for x in 0..w * 4 {
                assert_eq!(all[y * w * 4 + x], enhanced_at(&src, w, h, x, y), "({x}, {y})");
            }
        }
    }
}
