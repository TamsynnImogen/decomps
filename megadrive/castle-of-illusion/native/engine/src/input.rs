//! Platform-neutral controller state.
//!
//! The platform layer maps keyboards/gamepads to these logical buttons; the
//! simulation only ever sees `Buttons`. The bit layout matches the common
//! Mega Drive 3-button read order (Start, A, C, B, Right, Left, Down, Up from
//! bit 7 to bit 0, active-high). Whether the game keeps its own RAM copy in
//! exactly this layout is **not yet confirmed**; the input routine has not
//! been analysed. Conversion to the game's format will live next to that
//! analysis, not here.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Buttons(pub u16);

impl Buttons {
    pub const UP: Buttons = Buttons(1 << 0);
    pub const DOWN: Buttons = Buttons(1 << 1);
    pub const LEFT: Buttons = Buttons(1 << 2);
    pub const RIGHT: Buttons = Buttons(1 << 3);
    pub const B: Buttons = Buttons(1 << 4);
    pub const C: Buttons = Buttons(1 << 5);
    pub const A: Buttons = Buttons(1 << 6);
    pub const START: Buttons = Buttons(1 << 7);
    // Six-button pad extras (the original game does not read these).
    pub const X: Buttons = Buttons(1 << 8);
    pub const Y: Buttons = Buttons(1 << 9);
    pub const Z: Buttons = Buttons(1 << 10);
    pub const MODE: Buttons = Buttons(1 << 11);

    pub const NONE: Buttons = Buttons(0);

    pub const fn contains(self, other: Buttons) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Buttons) -> Buttons {
        Buttons(self.0 | other.0)
    }

    /// The 3-button byte (SACBRLDU, active-high).
    pub const fn md_byte(self) -> u8 {
        self.0 as u8
    }

    /// Opposite directions cannot be pressed on a real D-pad. Some games
    /// misbehave if they are; the platform layer applies this before the
    /// simulation sees the state (last-pressed-wins is a frontend choice).
    pub const fn without_opposites(self) -> Buttons {
        let mut v = self.0;
        if v & 0b0011 == 0b0011 {
            v &= !0b0011;
        }
        if v & 0b1100 == 0b1100 {
            v &= !0b1100;
        }
        Buttons(v)
    }
}

/// Buttons held this frame plus edges relative to the previous frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PadFrame {
    pub held: Buttons,
    pub pressed: Buttons,
    pub released: Buttons,
}

impl PadFrame {
    pub fn next(prev: Buttons, now: Buttons) -> PadFrame {
        PadFrame {
            held: now,
            pressed: Buttons(now.0 & !prev.0),
            released: Buttons(prev.0 & !now.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges() {
        let f = PadFrame::next(Buttons::A, Buttons::A.union(Buttons::LEFT));
        assert_eq!(f.pressed, Buttons::LEFT);
        assert_eq!(f.released, Buttons::NONE);
        assert!(f.held.contains(Buttons::A));
    }

    #[test]
    fn opposite_directions_cancel() {
        let b = Buttons::UP.union(Buttons::DOWN).union(Buttons::RIGHT);
        assert_eq!(b.without_opposites(), Buttons::RIGHT);
    }

    #[test]
    fn md_byte_layout() {
        assert_eq!(Buttons::START.md_byte(), 0x80);
        assert_eq!(Buttons::UP.union(Buttons::B).md_byte(), 0x11);
    }
}
