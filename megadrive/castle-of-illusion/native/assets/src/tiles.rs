//! 4bpp 8x8 tiles in the VDP layout (32 bytes, two pixels per byte, high
//! nibble first) and tilemap entry words.

/// Colour index (0-15) of pixel (x, y) of tile `t` in `tiles`.
#[inline]
pub fn pixel(tiles: &[u8], t: usize, x: usize, y: usize) -> u8 {
    let b = tiles[t * 32 + y * 4 + x / 2];
    if x & 1 == 0 { b >> 4 } else { b & 15 }
}

/// A name-table / tilemap word: priority, palette line, flips, tile index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MapEntry(pub u16);

impl MapEntry {
    pub fn tile(self) -> usize { usize::from(self.0 & 0x7FF) }
    pub fn hflip(self) -> bool { self.0 & 0x800 != 0 }
    pub fn vflip(self) -> bool { self.0 & 0x1000 != 0 }
    pub fn palette(self) -> usize { usize::from(self.0 >> 13 & 3) }
    pub fn priority(self) -> bool { self.0 & 0x8000 != 0 }
}
