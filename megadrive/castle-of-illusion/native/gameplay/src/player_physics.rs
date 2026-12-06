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
/// vy >= 0 while PlayerPhysicsFlags ($FFF406) bit 3 is set: set by
/// holding jump for 38 frames ($00C8A8), giving a slower fall.
pub const GRAVITY_FALLING_ALT: Fixed = Fixed(0x1540);
pub const MAX_FALL_SPEED: Fixed = Fixed(0x6_0000);
pub const GROUND_FRICTION: u32 = 0x1000;
pub const MAX_WALK_SPEED: u32 = 0x1_6000;
/// Take-off velocity set by $00C834 and re-set each frame by $00C8A8 while
/// jump is held (at most 20 frames). Gravity runs after it in the same
/// frame, so RAM shows -$2F580 (the value first observed).
pub const JUMP_VELOCITY: Fixed = Fixed(-0x3_2000);
/// What RAM shows after the take-off frame: JUMP_VELOCITY + GRAVITY_RISING.
pub const JUMP_VELOCITY_OBSERVED: Fixed = Fixed(-0x2_F580);
pub const JUMP_HOLD_FRAMES: u8 = 20;
pub const LONG_HOLD: u8 = 0x26;
pub const WALK_ACCEL: i32 = 0x2000;
pub const OVERSPEED_GROUND: u32 = 0x1_8000;
pub const SLIDE_FRICTION: u32 = 0x1800;
pub const AIR_ACCEL: i32 = 0x1000;
pub const AIR_DRAG: u32 = 0x800;
pub const MAX_AIR_SPEED: u32 = 0x1_A000;
pub const AIR_HARD_CAP: u32 = 0x4_0000;

/// Held-input bits (high byte of PlayerInput, $FFF310).
pub mod input {
    pub const DOWN: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
    pub const JUMP: u8 = 0x20;
}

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

/// The player fields the movement routines use: vx (+$18), vy (+$1C),
/// state (+$03), animation (+$0A), PlayerPhysicsFlags ($FFF406), jump-hold
/// counter ($FFF405), $FFF456 (nonzero: walk animation locked).
/// Mirrors tools/reference/player_physics.py `Player`, which is checked
/// against the ROM routines executed on an emulated 68000.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Movement {
    pub vx: i32,
    pub vy: i32,
    pub state: u8,
    pub anim: u8,
    pub flags: u8,
    pub counter: u8,
    pub f456: u8,
}

fn with_sign(mag: u32, negative: bool) -> i32 {
    if negative { (mag as i32).wrapping_neg() } else { mag as i32 }
}

impl Movement {
    fn set(&mut self, state: u8, anim: u8) {
        self.state = state;
        self.anim = anim;
    }

    fn stop_anim(&mut self, d0: u8) {
        if d0 & 2 != 0 { self.set(2, 2) } else { self.set(1, 0) }
    }

    /// $00C8E8: walking, stopping, crouching, turning on the ground.
    pub fn ground_move(&mut self, held: u8) {
        let d5 = self.vx.unsigned_abs() > OVERSPEED_GROUND;
        let (d3, mut d0);
        match held & 0xF {
            input::DOWN => {
                self.vx = ground_friction(Fixed(self.vx)).0;
                if self.state & 1 != 0 {
                    if self.state != 0x0F { self.set(0x0F, 24) }
                } else if self.state != 0x10 {
                    self.set(0x10, 26)
                }
                return;
            }
            4 | 5 | 6 => {
                d3 = true; d0 = 6; self.state = 4;
                self.vx = self.vx.wrapping_sub(WALK_ACCEL);
            }
            8 | 9 | 10 => {
                d3 = true; d0 = 4; self.state = 3;
                self.vx = self.vx.wrapping_add(WALK_ACCEL);
            }
            _ => {
                d3 = false;
                if self.state == 0x11 || self.state == 0x12 {
                    if self.vx == 0 { return; }
                    let m = self.vx.unsigned_abs();
                    self.vx = if m < SLIDE_FRICTION { 0 }
                              else { with_sign(m - SLIDE_FRICTION, self.vx < 0) };
                    return;
                }
                d0 = self.anim;
                if self.vx == 0 {
                    if d0 == 0x14 || d0 == 0x16 || d0 <= 2 { return; }
                    self.stop_anim(d0);
                    return;
                }
            }
        }
        let d2: u8 = if self.vx < 0 { 2 } else { 0 };
        let d1s = (self.vx.unsigned_abs() as i32).wrapping_sub(GROUND_FRICTION as i32);
        if d1s <= 0 && !d3 {
            self.vx = 0;
            self.stop_anim(d0);
            return;
        }
        let mut d1 = d1s as u32;
        if self.f456 == 0 && (((d2 ^ d0) & 2) != 0 || d1 < 0x8000) {
            d0 = if d0 & 2 != 0 { 18 } else { 16 };
        }
        if self.anim != d0 {
            // Animation change: return before friction, vx keeps +-$2000.
            self.anim = d0;
            return;
        }
        if d5 {
            d1 = d1.wrapping_sub(0x2000);
            if d1 < MAX_WALK_SPEED { d1 = MAX_WALK_SPEED }
        } else if d1 >= MAX_WALK_SPEED {
            d1 = MAX_WALK_SPEED;
        }
        self.vx = with_sign(d1, self.vx < 0);
    }

    /// Horizontal part of $00C718: steering and drag in the air.
    pub fn air_move(&mut self, held: u8) {
        let d5 = self.vx.unsigned_abs() > MAX_AIR_SPEED;
        if held & input::RIGHT != 0 {
            self.vx = self.vx.wrapping_add(AIR_ACCEL);
            if self.state & 1 == 0 { self.state = self.state.wrapping_sub(1) }
            if self.anim & 2 != 0 { self.anim ^= 2 }
        }
        if held & input::LEFT != 0 {
            self.vx = self.vx.wrapping_sub(AIR_ACCEL);
            if self.state & 1 != 0 { self.state = self.state.wrapping_add(1) }
            if self.anim & 2 == 0 { self.anim ^= 2 }
        }
        let mut d0 = self.vx.unsigned_abs();
        if d0 <= AIR_DRAG { self.vx = 0; return; }
        d0 -= AIR_DRAG;
        if d5 {
            d0 = d0.wrapping_sub(0x1000);
            if d0 < MAX_AIR_SPEED { d0 = MAX_AIR_SPEED }
            else if d0 >= AIR_HARD_CAP { d0 = AIR_HARD_CAP }
        } else if d0 >= MAX_AIR_SPEED {
            d0 = MAX_AIR_SPEED;
        }
        self.vx = with_sign(d0, self.vx < 0);
    }

    /// $00C834: take-off on a new jump press. Returns whether it jumped
    /// (the original also plays sound $A2).
    pub fn jump_start(&mut self, pressed: u8) -> bool {
        if pressed & input::JUMP == 0 || self.flags & 1 != 0 { return false; }
        self.flags |= 1;
        let old_vy = self.vy as u32;
        self.vy = JUMP_VELOCITY.0;
        let st = self.state;
        let odd = st & 1 != 0;
        if st >= 0x1D {
            let d1 = old_vy.min(AIR_HARD_CAP);
            self.vx = if odd { d1 as i32 } else { (d1 as i32).wrapping_neg() };
            if odd { self.set(7, 8) } else { self.set(8, 10) }
        } else if (3..5).contains(&st) {
            if odd { self.set(7, 8) } else { self.set(8, 10) }
        } else if odd {
            self.set(5, 12)
        } else {
            self.set(6, 14)
        }
        true
    }

    /// $00C8A8: variable jump height while the button is held.
    pub fn jump_hold(&mut self, held: u8) {
        if self.flags & 4 != 0 || held & input::JUMP == 0 {
            self.flags |= 7;
            return;
        }
        self.counter = self.counter.wrapping_add(1);
        if self.counter < JUMP_HOLD_FRAMES { self.vy = JUMP_VELOCITY.0 }
        if self.counter > LONG_HOLD { self.flags |= 7 }
        else if self.counter == LONG_HOLD { self.flags |= 8 }
    }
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

    /// (held, vx, state, anim) per frame recorded in Genesis Plus GX: walk
    /// right 40 frames, coast 25, left 20, right 12, from standing (state 1,
    /// anim 0). Frames 1 and 7 show the animation-change quirk.
    const WALK: [(u8, i32, u8, u8); 97] = [
        (8, 0x2000, 3, 16), (8, 0x3000, 3, 16), (8, 0x4000, 3, 16), (8, 0x5000, 3, 16), (8,
        0x6000, 3, 16), (8, 0x7000, 3, 16), (8, 0x9000, 3, 4), (8, 0xa000, 3, 4), (8, 0xb000, 3,
        4), (8, 0xc000, 3, 4), (8, 0xd000, 3, 4), (8, 0xe000, 3, 4), (8, 0xf000, 3, 4), (8,
        0x10000, 3, 4), (8, 0x11000, 3, 4), (8, 0x12000, 3, 4), (8, 0x13000, 3, 4), (8, 0x14000,
        3, 4), (8, 0x15000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4),
        (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8,
        0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000,
        3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4),
        (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8, 0x16000, 3, 4), (8,
        0x16000, 3, 4), (0, 0x15000, 3, 4), (0, 0x14000, 3, 4), (0, 0x13000, 3, 4), (0, 0x12000,
        3, 4), (0, 0x11000, 3, 4), (0, 0x10000, 3, 4), (0, 0xf000, 3, 4), (0, 0xe000, 3, 4), (0,
        0xd000, 3, 4), (0, 0xc000, 3, 4), (0, 0xb000, 3, 4), (0, 0xa000, 3, 4), (0, 0x9000, 3,
        4), (0, 0x8000, 3, 4), (0, 0x8000, 3, 16), (0, 0x7000, 3, 16), (0, 0x6000, 3, 16), (0,
        0x5000, 3, 16), (0, 0x4000, 3, 16), (0, 0x3000, 3, 16), (0, 0x2000, 3, 16), (0, 0x1000,
        3, 16), (0, 0x0, 1, 0), (0, 0x0, 1, 0), (0, 0x0, 1, 0), (4, -0x2000, 4, 18), (4,
        -0x3000, 4, 18), (4, -0x4000, 4, 18), (4, -0x5000, 4, 18), (4, -0x6000, 4, 18), (4,
        -0x7000, 4, 18), (4, -0x9000, 4, 6), (4, -0xa000, 4, 6), (4, -0xb000, 4, 6), (4,
        -0xc000, 4, 6), (4, -0xd000, 4, 6), (4, -0xe000, 4, 6), (4, -0xf000, 4, 6), (4,
        -0x10000, 4, 6), (4, -0x11000, 4, 6), (4, -0x12000, 4, 6), (4, -0x13000, 4, 6), (4,
        -0x14000, 4, 6), (4, -0x15000, 4, 6), (4, -0x16000, 4, 6), (8, -0x14000, 3, 16), (8,
        -0x11000, 3, 16), (8, -0xe000, 3, 16), (8, -0xb000, 3, 16), (8, -0x8000, 3, 16), (8,
        -0x5000, 3, 16), (8, -0x2000, 3, 16), (8, 0x0, 3, 4), (8, 0x2000, 3, 16), (8, 0x3000, 3,
        16), (8, 0x4000, 3, 16), (8, 0x5000, 3, 16),
    ];

    #[test]
    fn ground_move_reproduces_recorded_walk() {
        let mut p = Movement { state: 1, ..Default::default() };
        for (i, &(held, vx, state, anim)) in WALK.iter().enumerate() {
            p.ground_move(held);
            assert_eq!((p.vx, p.state, p.anim), (vx, state, anim), "frame {i}");
        }
    }

    #[test]
    fn jump_take_off_and_hold() {
        let mut p = Movement { state: 1, ..Default::default() };
        assert!(p.jump_start(input::JUMP));
        assert_eq!((p.vy, p.state, p.anim, p.flags), (-0x3_2000, 5, 12, 1));
        assert_eq!(apply_gravity(Fixed(p.vy), false), JUMP_VELOCITY_OBSERVED);
        assert!(!p.jump_start(input::JUMP));            // no re-trigger while flag 0 set
        for _ in 0..LONG_HOLD { p.jump_hold(input::JUMP) }
        assert_eq!(p.flags & 8, 8);                       // long hold: slower fall
        p.jump_hold(0);
        assert_eq!(p.flags & 7, 7);
    }

    #[test]
    fn air_steering() {
        let mut p = Movement { vx: 0x1_A000, ..Default::default() };
        p.air_move(input::RIGHT);
        assert_eq!(p.vx, 0x1_A000);                       // capped
        let mut q = Movement { vx: 0x3_0000, ..Default::default() };
        q.air_move(0);
        assert_eq!(q.vx, 0x3_0000 - 0x800 - 0x1000);      // over-speed slows faster
    }

    #[test]
    fn fall_speed_cap() {
        assert_eq!(apply_gravity(Fixed(0x5_F000), false), MAX_FALL_SPEED);
        assert_eq!(apply_gravity(Fixed(0x6_0000), true), MAX_FALL_SPEED);
    }

    #[test]
    fn friction_reproduces_recorded_slowdown() {
        // Recorded after releasing Right at full speed (first 13 frames;
        // below $8000 the animation change skips one frame of friction,
        // see Movement::ground_move).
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
