//! Player input mapping, reproducing `ReadPlayerInput` ($00CE3C).
//! See docs/input.md. Status: **verified** — the test replays
//! tests/fixtures/player_input_vectors.txt, which is checked against the
//! ROM routine on an emulated 68000.

use coi_engine::input::Buttons;

/// Action bits in the mapped byte (bit 4 shot, bit 5 jump/attack).
pub const SHOT: u8 = 1 << 4;
pub const JUMP_ATTACK: u8 = 1 << 5;

/// Options-screen control setting: which button jumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlConfig {
    JumpOnC = 0,
    JumpOnA = 1,
    JumpOnB = 2,
}

/// Direction swaps set by the in-level swap object (type 8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwapFlags {
    pub up_down: bool,
    pub left_right: bool,
}

/// Held and newly-pressed bytes after mapping, as the original stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerInput {
    pub held: u8,
    pub pressed: u8,
}

impl PlayerInput {
    pub fn word(self) -> u16 {
        (self.held as u16) << 8 | self.pressed as u16
    }
    pub fn from_word(w: u16) -> Self {
        PlayerInput { held: (w >> 8) as u8, pressed: w as u8 }
    }
}

// Rotate amounts for A, B, C (in that order), from $00CF30 / $00CF3A.
const CONFIG_TABLE: [u8; 11] = [1, 3, 0, 0, 3, 2, 1, 0, 2, 0, 1];
const SECOND: [u8; 3] = [1, 3, 2];

fn set_if(d1: u16, src: u16, d0: u16, set_bit: u32, clr_bit: u32) -> u16 {
    if d0 & (1 << src) != 0 { d1 | 1 << set_bit } else { d1 & !(1 << clr_bit) }
}

/// The original routine on the raw `held:pressed` word. `mapping_off`
/// models RAM $FFF40A being nonzero (meaning unknown; skips button mapping).
pub fn map_word(joy: u16, swap: SwapFlags, mapping_off: bool, config: ControlConfig) -> u16 {
    let d0 = joy;
    let mut d1 = d0;
    if swap.up_down {
        d1 = set_if(d1, 0, d0, 1, 1);
        d1 = set_if(d1, 1, d0, 0, 8); // original clears #8 here (docs/input.md)
        d1 = set_if(d1, 8, d0, 9, 9);
        d1 = set_if(d1, 9, d0, 8, 8);
    }
    if swap.left_right {
        d1 = set_if(d1, 2, d0, 3, 3);
        d1 = set_if(d1, 3, d0, 2, 10); // original clears #10 here
        d1 = set_if(d1, 10, d0, 11, 11);
        d1 = set_if(d1, 11, d0, 10, 10);
    }
    if mapping_off {
        return d1;
    }
    let (mut b, mut c, mut a) = (d1 & 0x1010, d1 & 0x2020, d1 & 0x4040);
    d1 &= 0x8F8F;
    let off = config as usize * 3;
    let mut step = |t: &[u8]| {
        a = a.rotate_left(t[0] as u32);
        b = b.rotate_left(t[1] as u32);
        c = c.rotate_left(t[2] as u32);
        (a | b | c) & 0x8080
    };
    d1 |= step(&CONFIG_TABLE[off..off + 3]).rotate_right(3);
    d1 |= step(&SECOND).rotate_right(2);
    d1
}

/// Convenience wrapper from engine buttons (held this frame and last frame).
pub fn map(now: Buttons, prev: Buttons, swap: SwapFlags, config: ControlConfig) -> PlayerInput {
    let held = now.md_byte();
    let pressed = held & !prev.md_byte();
    PlayerInput::from_word(map_word((held as u16) << 8 | pressed as u16, swap, false, config))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTORS: &str = include_str!("../../../tests/fixtures/player_input_vectors.txt");

    #[test]
    fn matches_rom_vectors() {
        let mut n = 0;
        for line in VECTORS.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split_whitespace().collect();
            let w = u16::from_str_radix(f[0], 16).unwrap();
            let s: u8 = f[1].parse().unwrap();
            let off = f[2] == "1";
            let cfg = match f[3] { "0" => ControlConfig::JumpOnC, "1" => ControlConfig::JumpOnA, _ => ControlConfig::JumpOnB };
            let want = u16::from_str_radix(f[4], 16).unwrap();
            let swap = SwapFlags { up_down: s & 1 != 0, left_right: s & 2 != 0 };
            assert_eq!(map_word(w, swap, off, cfg), want, "{line}");
            n += 1;
        }
        assert!(n > 3000);
    }

    #[test]
    fn default_config_c_jumps() {
        let i = map(Buttons::C, Buttons::NONE, SwapFlags::default(), ControlConfig::JumpOnC);
        assert_eq!((i.held, i.pressed), (JUMP_ATTACK, JUMP_ATTACK));
        let i = map(Buttons::A, Buttons::A, SwapFlags::default(), ControlConfig::JumpOnC);
        assert_eq!((i.held, i.pressed), (SHOT, 0));
    }
}
