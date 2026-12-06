//! The game's random number generator, `Random` at $00D506.
//!
//! Status: **confirmed**. The algorithm was transcribed from the instruction
//! listing and the Python reference model (`tools/reference/rng.py`) was
//! checked against the ROM routine executed on an emulated 68000 for more
//! than 2000 seeds. This implementation is tested against the same vector
//! file (`tests/fixtures/rng_vectors.txt`) that the emulated-ROM test checks.
//!
//! Behaviour notes for the simulation:
//! * State is one 32-bit seed (RAM $FFFF00). A zero seed is replaced by
//!   $2A6D3651 before stepping.
//! * `VBlankHandler` advances it once per serviced frame (not on lag frames),
//!   in addition to every call made by game code. A faithful simulation must
//!   reproduce both, or random outcomes will drift.

/// Seed substituted when the stored seed is zero.
pub const DEFAULT_SEED: u32 = 0x2A6D_3651;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct GameRng {
    pub seed: u32,
}

impl GameRng {
    pub const fn new(seed: u32) -> Self {
        GameRng { seed }
    }

    /// One step of `Random`; returns the new seed (the routine's d0/d1).
    pub fn next(&mut self) -> u32 {
        self.seed = step(self.seed);
        self.seed
    }
}

/// Pure form of one step, mirroring the 68000 sequence at $00D506.
pub const fn step(seed: u32) -> u32 {
    let s = if seed == 0 { DEFAULT_SEED } else { seed };
    // asl.l #2,d1 ; addq.l #1,d1 ; add.l d0,d1 ; asl.l #3,d1 ; add.l d0,d1
    let d1 = s
        .wrapping_shl(2)
        .wrapping_add(1)
        .wrapping_add(s)
        .wrapping_shl(3)
        .wrapping_add(s);
    // move.w d1,d0 ; addq.l #1,d0 ; swap d0 ; swap d1 ; add.w d1,d0
    let d0 = ((s & 0xFFFF_0000) | (d1 & 0xFFFF)).wrapping_add(1);
    let d0 = d0.rotate_left(16);
    let d1 = d1.rotate_left(16);
    (d0 & 0xFFFF_0000) | (d0.wrapping_add(d1) & 0xFFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTORS: &str = include_str!("../../../tests/fixtures/rng_vectors.txt");

    #[test]
    fn matches_rom_verified_vectors() {
        let mut rng = GameRng::new(0);
        let mut n = 0;
        for line in VECTORS.split_whitespace() {
            let expected = u32::from_str_radix(line, 16).unwrap();
            assert_eq!(rng.next(), expected, "step {n}");
            n += 1;
        }
        assert_eq!(n, 64);
    }

    #[test]
    fn zero_seed_uses_default() {
        assert_eq!(step(0), step(DEFAULT_SEED));
    }
}
