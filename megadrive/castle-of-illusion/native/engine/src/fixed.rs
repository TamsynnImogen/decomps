//! 16.16 fixed-point numbers as the original game stores them.
//!
//! Evidence: `ObjApplyVelocity` ($001CD2) adds 32-bit velocities at object
//! offsets +$18/+$1C to 32-bit positions at +$10/+$14 with `add.l`, so
//! positions and velocities are 32-bit values whose high word is the pixel
//! coordinate (strongly inferred from word reads of the high halves
//! elsewhere). `add.l` wraps on overflow, so arithmetic here wraps too:
//! never saturates, never panics.

use std::fmt;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// A signed 16.16 fixed-point value with 68000 `add.l`/`sub.l` semantics.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Fixed(pub i32);

impl Fixed {
    pub const ZERO: Fixed = Fixed(0);
    pub const ONE: Fixed = Fixed(0x1_0000);

    /// From a whole-pixel integer part and a 1/65536 fraction.
    pub const fn from_parts(whole: i16, frac: u16) -> Fixed {
        Fixed(((whole as i32) << 16) | frac as i32)
    }

    pub const fn from_int(whole: i16) -> Fixed {
        Fixed((whole as i32) << 16)
    }

    pub const fn from_raw(raw: u32) -> Fixed {
        Fixed(raw as i32)
    }

    pub const fn raw(self) -> u32 {
        self.0 as u32
    }

    /// The high word, as the original reads it with `move.w (off,a0)`.
    pub const fn whole(self) -> i16 {
        (self.0 >> 16) as i16
    }

    /// The low word.
    pub const fn frac(self) -> u16 {
        self.0 as u16
    }

    /// For rendering only (interpolation); never feed back into simulation.
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 65536.0
    }
}

impl Add for Fixed {
    type Output = Fixed;
    fn add(self, rhs: Fixed) -> Fixed {
        Fixed(self.0.wrapping_add(rhs.0))
    }
}

impl AddAssign for Fixed {
    fn add_assign(&mut self, rhs: Fixed) {
        self.0 = self.0.wrapping_add(rhs.0);
    }
}

impl Sub for Fixed {
    type Output = Fixed;
    fn sub(self, rhs: Fixed) -> Fixed {
        Fixed(self.0.wrapping_sub(rhs.0))
    }
}

impl SubAssign for Fixed {
    fn sub_assign(&mut self, rhs: Fixed) {
        self.0 = self.0.wrapping_sub(rhs.0);
    }
}

impl Neg for Fixed {
    type Output = Fixed;
    fn neg(self) -> Fixed {
        Fixed(self.0.wrapping_neg())
    }
}

impl fmt::Debug for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fixed(${:08X} = {:.5})", self.raw(), self.to_f64())
    }
}

/// Position + velocity step exactly as `ObjApplyVelocity` ($001CD2).
pub fn apply_velocity(pos: (Fixed, Fixed), vel: (Fixed, Fixed)) -> (Fixed, Fixed) {
    (pos.0 + vel.0, pos.1 + vel.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_round_trip() {
        let v = Fixed::from_parts(-3, 0x8000);
        assert_eq!(v.whole(), -3);
        assert_eq!(v.frac(), 0x8000);
        assert_eq!(v.raw(), 0xFFFD_8000);
    }

    #[test]
    fn wraps_like_add_l() {
        let a = Fixed::from_raw(0x7FFF_FFFF);
        assert_eq!((a + Fixed::from_raw(1)).raw(), 0x8000_0000);
        assert_eq!((Fixed::from_raw(0) - Fixed::from_raw(1)).raw(), 0xFFFF_FFFF);
        assert_eq!((-Fixed::from_raw(0x8000_0000)).raw(), 0x8000_0000);
    }

    #[test]
    fn velocity_step() {
        let p = (Fixed::from_int(100), Fixed::from_int(50));
        let v = (Fixed::from_parts(1, 0x8000), Fixed::from_parts(-1, 0));
        let (x, y) = apply_velocity(apply_velocity(p, v), v);
        assert_eq!(x, Fixed::from_int(103));
        assert_eq!(y, Fixed::from_int(48));
    }
}
