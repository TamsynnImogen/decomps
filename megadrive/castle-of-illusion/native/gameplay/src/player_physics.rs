//! Player velocity rules.
//!
//! Each function names the ROM routine whose behaviour it reproduces.
//! Status: **verified** — the Python reference models are checked against
//! the ROM routines executed on an emulated 68000, and against per-frame
//! velocities recorded in a full emulator run; the tests below replay those
//! recorded sequences.

use coi_engine::fixed::Fixed;

/// vy < 0 (moving up).
pub const GRAVITY_RISING: Fixed = Fixed(0x2A80);
/// vy >= 0 normally ($12C0 + $1540 applied as two adds in the original).
pub const GRAVITY_FALLING: Fixed = Fixed(0x2800);
/// vy >= 0 while the flag at RAM $FFF406 bit 3 is set (meaning unknown).
pub const GRAVITY_FALLING_ALT: Fixed = Fixed(0x1540);
pub const MAX_FALL_SPEED: Fixed = Fixed(0x6_0000);
pub const GROUND_FRICTION: u32 = 0x1000;
pub const MAX_WALK_SPEED: u32 = 0x1_6000;
/// Observed take-off velocity (constant while the jump button is held, at
/// most 20 frames). Where the ROM derives it is not yet found.
pub const JUMP_VELOCITY_OBSERVED: Fixed = Fixed(-0x2_F580);

/// $00BB2A.
pub fn apply_gravity(vy: Fixed, alt_flag: bool) -> Fixed {
    let g = if vy.0 < 0 {
        GRAVITY_RISING
    } else if alt_flag {
        GRAVITY_FALLING_ALT
    } else {
        GRAVITY_FALLING
    };
    let v = vy + g;
    if v >= MAX_FALL_SPEED { MAX_FALL_SPEED } else { v }
}

/// $00B53A: shrink |vx| by $1000 (to zero if it would reach or pass zero),
/// cap at $16000, keep the sign. Magnitude arithmetic is unsigned, as in
/// the original (`subi.l` / `bls`, `cmpi.l` / `bcs`).
pub fn ground_friction(vx: Fixed) -> Fixed {
    let mag = vx.0.unsigned_abs();
    if mag <= GROUND_FRICTION {
        return Fixed::ZERO;
    }
    let mag = (mag - GROUND_FRICTION).min(MAX_WALK_SPEED);
    let m = Fixed(mag as i32);
    if vx.0 < 0 { -m } else { m }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// vy per frame after a one-frame jump tap, recorded in Genesis Plus GX
    /// (forest stage, flag clear).
    const TAP_JUMP: [i32; 26] = [
        -0x2F580, -0x2CB00, -0x2A080, -0x27600, -0x24B80, -0x22100, -0x1F680, -0x1CC00,
        -0x1A180, -0x17700, -0x14C80, -0x12200, -0xF780, -0xCD00, -0xA280, -0x7800,
        -0x4D80, -0x2300, 0x780, 0x2F80, 0x5780, 0x7F80, 0xA780, 0xCF80, 0xF780, 0x11F80,
    ];

    #[test]
    fn gravity_reproduces_recorded_jump() {
        for w in TAP_JUMP.windows(2) {
            assert_eq!(apply_gravity(Fixed(w[0]), false), Fixed(w[1]));
        }
    }

    #[test]
    fn fall_speed_cap() {
        assert_eq!(apply_gravity(Fixed(0x5_F000), false), MAX_FALL_SPEED);
        assert_eq!(apply_gravity(Fixed(0x6_0000), true), MAX_FALL_SPEED);
    }

    #[test]
    fn friction_reproduces_recorded_slowdown() {
        // Recorded after releasing Right at full speed (first 13 frames,
        // before another routine also touches vx).
        let rec = [0x16000, 0x15000, 0x14000, 0x13000, 0x12000, 0x11000, 0x10000,
                   0xF000, 0xE000, 0xD000, 0xC000, 0xB000, 0xA000, 0x9000];
        for w in rec.windows(2) {
            assert_eq!(ground_friction(Fixed(w[0])), Fixed(w[1]));
        }
        assert_eq!(ground_friction(Fixed(-0x1800)), Fixed(-0x800));
        assert_eq!(ground_friction(Fixed(0x1000)), Fixed::ZERO);
        assert_eq!(ground_friction(Fixed(-0x20000)), Fixed(-0x16000));
    }
}
