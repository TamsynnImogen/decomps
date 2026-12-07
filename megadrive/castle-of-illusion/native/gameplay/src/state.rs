//! Game state as the original keeps it: the 64 KiB work RAM image
//! ($FF0000-$FFFFFF, 68000 byte order), with named accessors, plus
//! read-only access to the user's ROM for its tables (animations, hit
//! boxes, start positions).
//!
//! Keeping the original layout makes every translated routine checkable
//! byte for byte against the ROM routine (tools/trace_analyser/
//! routine_cases.py, tests/routine_cases.rs) and lets save states and
//! recordings of the original load directly. See
//! docs/native-engine-architecture.md, "Game state".

pub const RAM_SIZE: usize = 0x1_0000;

/// Work RAM addresses (low 16 bits of $FFxxxx). Names follow
/// analysis/symbols.toml; addresses without a symbol there are named
/// for what the translated code does with them, or RAM_xxxx where that is
/// not clear.
pub mod addr {
    pub const COLLISION_TYPES: u16 = 0x1400;
    pub const ROUND_SCRATCH: u16 = 0x9870;
    pub const RAM_9864: u16 = 0x9864;
    pub const OBJECT_SLOTS: u16 = 0xD000;
    pub const PLAYER: u16 = 0xDC00;
    pub const OBJECT_SLOTS_B: u16 = 0xDC40;
    pub const HUD_TRIES: u16 = 0xF234;
    pub const HUD_ITEMS: u16 = 0xF238;
    pub const HANG_OBJECT: u16 = 0xF230;
    pub const POWER_HUD: u16 = 0xF244;
    pub const JOY_HELD: u16 = 0xF308;
    pub const PLAYER_INPUT: u16 = 0xF310;
    pub const PLAYER_INPUT_PRESSED: u16 = 0xF311;
    pub const RAM_F312: u16 = 0xF312;
    pub const RAM_F314: u16 = 0xF314;
    pub const THROW_TIMER: u16 = 0xF316;
    pub const THROW_ITEMS: u16 = 0xF320;
    pub const PLAYER_POWER: u16 = 0xF322;
    pub const PLAYER_TRIES: u16 = 0xF324;
    pub const SAVED_VY: u16 = 0xF328;
    pub const PLAYER_BODY_BOX: u16 = 0xF330;
    pub const PLAYER_ATTACK_BOX: u16 = 0xF338;
    pub const FADE_REQUEST: u16 = 0xF340;
    pub const DEATH_X: u16 = 0xF342;
    pub const DEATH_Y: u16 = 0xF344;
    pub const TRY_LOST_TIMER: u16 = 0xF346;
    pub const RAM_F350: u16 = 0xF350;
    pub const PLATFORM_PROBE_BOX: u16 = 0xF354;
    pub const ROUTE_Y: u16 = 0xF35E;
    pub const ROUTE_X: u16 = 0xF360;
    pub const CENTRE_COLLISION: u16 = 0xF36E;
    pub const PALETTE_BUFFER: u16 = 0xF780;
    pub const PALETTE_DIRTY: u16 = 0xF403;
    pub const ANIM_CHANGED: u16 = 0xF404;
    pub const JUMP_HOLD_COUNTER: u16 = 0xF405;
    pub const PLAYER_PHYSICS_FLAGS: u16 = 0xF406;
    pub const SLOPE_CONTACT: u16 = 0xF408;
    pub const HUD_DIRTY: u16 = 0xF409;
    pub const INPUT_MAPPING_OFF: u16 = 0xF40A;
    pub const BOUNCE_ARMED: u16 = 0xF40B;
    pub const SOUND_ID: u16 = 0xF40E;
    pub const RAM_F40F: u16 = 0xF40F;
    pub const FLOOR_CONTACT: u16 = 0xF410;
    pub const ON_PLATFORM: u16 = 0xF411;
    pub const SWIM_JUMP_COUNTER: u16 = 0xF416;
    pub const PAUSED: u16 = 0xF41D;
    pub const INPUT_SWAP_FLAGS: u16 = 0xF441;
    pub const HIT_PENDING: u16 = 0xF444;
    pub const HIT_STUN: u16 = 0xF445;
    pub const INVINCIBILITY_TIMER: u16 = 0xF446;
    pub const PLAYER_HANGING: u16 = 0xF447;
    pub const HANG_COOLDOWN: u16 = 0xF448;
    pub const NO_TRIES_LEFT: u16 = 0xF449;
    pub const CEILING_KILL: u16 = 0xF44A;
    pub const IN_WATER: u16 = 0xF44B;
    pub const WATER_ENTERED: u16 = 0xF44C;
    pub const ROUTE_INDEX: u16 = 0xF44D;
    pub const PIT_CONTACT: u16 = 0xF44E;
    pub const PLAYER_DYING: u16 = 0xF450;
    pub const RAM_F452: u16 = 0xF452;
    pub const KEEP_VX: u16 = 0xF456;
    pub const WALL_HIT: u16 = 0xF457;
    pub const PLAYER_SPRUNG: u16 = 0xF458;
    pub const SPIKE_BOUNCE: u16 = 0xF459;
    pub const RAM_F45A: u16 = 0xF45A;
    pub const LEVEL_MAP_PTR: u16 = 0xFA88;
    pub const LEVEL_MAP_WIDTH: u16 = 0xFA8E;
    pub const RANDOM_SEED: u16 = 0xFF00;
    pub const CONTROL_CONFIG: u16 = 0xFF0E;
    pub const CURRENT_LEVEL: u16 = 0xFF44;
    pub const CURRENT_ROUND: u16 = 0xFF46;
}

/// Object slot field offsets ($40-byte slots; docs/objects.md).
pub mod obj {
    pub const TYPE: u16 = 0x00;
    pub const FLAGS: u16 = 0x02;
    pub const STATE: u16 = 0x03;
    pub const ART: u16 = 0x04;
    pub const ANIM_TABLE: u16 = 0x06;
    pub const ANIM: u16 = 0x0A;
    pub const FRAME: u16 = 0x0B;
    pub const TIMER: u16 = 0x0C;
    pub const DELAY: u16 = 0x0D;
    pub const PLATFORM_FLAGS: u16 = 0x0E;
    pub const X: u16 = 0x10;
    pub const Y: u16 = 0x14;
    pub const VX: u16 = 0x18;
    pub const VY: u16 = 0x1C;
    pub const BODY_BOX: u16 = 0x20;
    pub const ATTACK_BOX: u16 = 0x21;
    pub const COUNTER: u16 = 0x22;
    pub const SCRIPT: u16 = 0x24;
    pub const STEP: u16 = 0x26;
    pub const SUBTYPE: u16 = 0x29;
    pub const SPRITE: u16 = 0x30;
    pub const STATUS: u16 = 0x31;
    pub const HANG_DX: u16 = 0x32;
    pub const HANG_DY: u16 = 0x36;
}

/// The work RAM image. Addresses wrap at 64 KiB as on the 68000 for
/// `(xxxx).w` operands.
#[derive(Clone)]
pub struct Ram(pub Box<[u8; RAM_SIZE]>);

impl Default for Ram {
    fn default() -> Self {
        Ram(Box::new([0; RAM_SIZE]))
    }
}

impl Ram {
    pub fn from_bytes(b: &[u8]) -> Ram {
        let mut r = Ram::default();
        r.0.copy_from_slice(&b[..RAM_SIZE]);
        r
    }
    #[inline]
    pub fn u8(&self, a: u16) -> u8 {
        self.0[a as usize]
    }
    #[inline]
    pub fn u16(&self, a: u16) -> u16 {
        u16::from_be_bytes([self.u8(a), self.u8(a.wrapping_add(1))])
    }
    #[inline]
    pub fn u32(&self, a: u16) -> u32 {
        (self.u16(a) as u32) << 16 | self.u16(a.wrapping_add(2)) as u32
    }
    #[inline]
    pub fn i16(&self, a: u16) -> i16 {
        self.u16(a) as i16
    }
    #[inline]
    pub fn i32(&self, a: u16) -> i32 {
        self.u32(a) as i32
    }
    #[inline]
    pub fn set_u8(&mut self, a: u16, v: u8) {
        self.0[a as usize] = v;
    }
    #[inline]
    pub fn set_u16(&mut self, a: u16, v: u16) {
        let b = v.to_be_bytes();
        self.set_u8(a, b[0]);
        self.set_u8(a.wrapping_add(1), b[1]);
    }
    #[inline]
    pub fn set_u32(&mut self, a: u16, v: u32) {
        self.set_u16(a, (v >> 16) as u16);
        self.set_u16(a.wrapping_add(2), v as u16);
    }
    #[inline]
    pub fn set_i32(&mut self, a: u16, v: i32) {
        self.set_u32(a, v as u32);
    }
    /// `bset #n,(a)`: returns whether the bit was already set.
    pub fn bset(&mut self, a: u16, n: u8) -> bool {
        let v = self.u8(a);
        self.set_u8(a, v | 1 << (n & 7));
        v & 1 << (n & 7) != 0
    }
    /// `bclr #n,(a)`: returns whether the bit was set.
    pub fn bclr(&mut self, a: u16, n: u8) -> bool {
        let v = self.u8(a);
        self.set_u8(a, v & !(1 << (n & 7)));
        v & 1 << (n & 7) != 0
    }
    pub fn btst(&self, a: u16, n: u8) -> bool {
        self.u8(a) & 1 << (n & 7) != 0
    }
}

/// Big-endian reads from the ROM image.
pub struct RomTables<'a>(pub &'a [u8]);

impl RomTables<'_> {
    pub fn u8(&self, a: u32) -> u8 {
        self.0[a as usize]
    }
    pub fn i8(&self, a: u32) -> i8 {
        self.0[a as usize] as i8
    }
    pub fn u16(&self, a: u32) -> u16 {
        u16::from_be_bytes([self.u8(a), self.u8(a + 1)])
    }
}

/// Everything a translated routine may touch.
pub struct Game<'r> {
    pub ram: Ram,
    pub rom: &'r [u8],
    /// Sound ids sent to the sound driver (PlaySound, $079F86), in order.
    pub sounds: Vec<u8>,
    /// Set when a path that has not been translated yet was reached; the
    /// RAM is then incomplete for this call. The name is the routine.
    pub untranslated: Option<&'static str>,
    /// The 68000's d1 where its stale contents reach a result (see
    /// player.rs). Only meaningful inside one translated call.
    pub d1: u32,
}

impl<'r> Game<'r> {
    pub fn new(ram: Ram, rom: &'r [u8]) -> Self {
        Game { ram, rom, sounds: Vec::new(), untranslated: None, d1: 0 }
    }
    pub fn rom(&self) -> RomTables<'r> {
        RomTables(self.rom)
    }
    /// Read a byte at a 68000 (24-bit) address: the ROM image from 0,
    /// work RAM at $E00000-$FFFFFF (64 KiB mirrored). Anything else (I/O,
    /// VDP, beyond the ROM) is not modelled: it reads 0 and marks the
    /// call untranslated.
    pub fn read_u8(&mut self, a: u32) -> u8 {
        let a = a & 0xFF_FFFF;
        if a >= 0xE0_0000 {
            self.ram.u8(a as u16)
        } else if (a as usize) < self.rom.len() {
            self.rom[a as usize]
        } else {
            self.untranslated("read outside ROM and work RAM");
            0
        }
    }
    pub fn read_u16(&mut self, a: u32) -> u16 {
        u16::from_be_bytes([self.read_u8(a), self.read_u8(a + 1)])
    }
    /// `move.b #id,(SoundId).w` + `jsr PlaySound`.
    pub fn play_sound(&mut self, id: u8) {
        self.ram.set_u8(addr::SOUND_ID, id);
        self.sounds.push(id);
    }
    /// Marks an untranslated path (the first one reached is kept).
    pub fn untranslated(&mut self, routine: &'static str) {
        self.untranslated.get_or_insert(routine);
    }
}
