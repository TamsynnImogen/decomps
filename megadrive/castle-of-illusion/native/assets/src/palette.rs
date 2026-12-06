//! Palettes: 9-bit Mega Drive colours and the game's sparse lists read by
//! LoadPalette ($00CF3E) / LoadPaletteTarget ($00CF44), ported from
//! tools/assets/palette.py (checked against the ROM routine).
//!
//! Sparse entry word: bits 15-12 index in the line, bit 8 +32, bit 4 +16,
//! bit 0 last entry, colour = word & $0EEE.

/// Decode a sparse list: ([(CRAM index 0-63, colour word)], bytes consumed),
/// in list order (a later entry for the same index wins when applied).
pub fn sparse(data: &[u8], offset: usize) -> Option<(Vec<(u8, u16)>, usize)> {
    let mut out = Vec::new();
    let mut p = offset;
    loop {
        let w = u16::from_be_bytes([*data.get(p)?, *data.get(p + 1)?]);
        p += 2;
        let idx = (w >> 12) | (w & 0x10) | (w & 0x100) >> 3;
        out.push((idx as u8, w & 0x0EEE));
        if w & 1 != 0 {
            return Some((out, p - offset));
        }
    }
}

/// Apply a sparse list to a 64-entry CRAM image.
pub fn apply(cram: &mut [u16; 64], entries: &[(u8, u16)]) {
    for &(i, c) in entries {
        cram[usize::from(i)] = c;
    }
}

/// 9-bit colour to 0x00RRGGBB on the linear 0..252 scale (36 per step),
/// as tools/assets/palette.py. Real hardware is non-linear (docs/assets.md).
pub fn to_rgb(c: u16) -> u32 {
    let r = u32::from((c >> 1) & 7) * 36;
    let g = u32::from((c >> 5) & 7) * 36;
    let b = u32::from((c >> 9) & 7) * 36;
    r << 16 | g << 8 | b
}
