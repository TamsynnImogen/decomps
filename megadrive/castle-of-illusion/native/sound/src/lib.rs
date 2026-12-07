//! Mega Drive sound: the game's own Z80 sound driver running on a Z80
//! interpreter (z80.rs) with its memory map (8 KiB RAM, YM2612, bank
//! register, PSG, 68000 ROM window), the YM2612 (ym2612.rs) and the PSG
//! (psg.rs). docs/native-engine-architecture.md, "Sound".
//!
//! Time is counted in master clocks (53,693,175 Hz NTSC): the Z80 runs
//! at master/15, the YM2612 makes a sample every 1,008 master clocks
//! (~53,267 Hz), the PSG divider ticks every 240.

pub mod psg;
pub mod ym2612;
pub mod z80;

pub const MCLK: u64 = 53_693_175;
pub const FRAME_MCLK: u64 = 262 * 3420;
pub const YM_SAMPLE_MCLK: u64 = 1008;
pub const YM_RATE: f64 = MCLK as f64 / YM_SAMPLE_MCLK as f64;
const PSG_TICK_MCLK: u64 = 240;
/// Z80 VBlank interrupt line held for about one scan line.
const INT_MCLK: u64 = 3420;

pub struct Sound {
    pub z80: z80::Z80,
    pub chips: Chips,
    /// The 68000 holds the Z80 in reset.
    pub reset: bool,
    pub busreq: bool,
    /// Master clocks run so far.
    pub now: u64,
    started: bool,
    next_vblank: u64,
    int_end: u64,
}

/// Everything the Z80 sees on its bus.
pub struct Chips {
    pub ram: Box<[u8; 0x2000]>,
    pub ym: ym2612::Ym2612,
    pub psg: psg::Psg,
    pub bank: u32,
    pub rom: Vec<u8>,
    /// Interleaved stereo samples at the YM rate, drained by the host.
    pub samples: Vec<i16>,
    /// Sound-chip writes (master clock, $100|YM port or $200 PSG, value)
    /// when `log` is set (verification).
    pub writes: Vec<(u64, u16, u8)>,
    pub log: bool,
    now: u64,
    ym_due: u64,
    psg_due: u64,
    psg_acc: i32,
    psg_n: i32,
}

impl z80::Bus for Chips {
    fn read(&mut self, a: u16) -> u8 {
        match a {
            0x0000..=0x3FFF => self.ram[(a & 0x1FFF) as usize],
            0x4000..=0x5FFF => self.ym.status(),
            0x8000..=0xFFFF => {
                let addr = (self.bank << 15) as usize | (a as usize & 0x7FFF);
                self.rom.get(addr).copied().unwrap_or(0xFF)
            }
            _ => 0xFF,
        }
    }
    fn write(&mut self, a: u16, v: u8) {
        match a {
            0x0000..=0x3FFF => self.ram[(a & 0x1FFF) as usize] = v,
            0x4000..=0x5FFF => {
                if self.log {
                    self.writes.push((self.now, 0x100 | (a & 3), v));
                }
                self.ym.write((a & 3) as u8, v)
            }
            0x6000..=0x60FF => self.bank = ((self.bank >> 1) | ((v as u32 & 1) << 8)) & 0x1FF,
            0x7F11 | 0x7F13 | 0x7F15 | 0x7F17 => {
                if self.log {
                    self.writes.push((self.now, 0x200, v));
                }
                self.psg.write(v)
            }
            _ => {}
        }
    }
}

impl Chips {
    /// Brings the chips up to master clock `t`, producing samples.
    pub fn catch_up(&mut self, t: u64) {
        while self.psg_due <= t || self.ym_due <= t {
            if self.psg_due <= self.ym_due {
                self.psg_acc += self.psg.tick();
                self.psg_n += 1;
                self.psg_due += PSG_TICK_MCLK;
            } else {
                let (l, r) = self.ym.sample();
                let p = if self.psg_n > 0 { self.psg_acc / self.psg_n } else { 0 };
                self.psg_acc = 0;
                self.psg_n = 0;
                self.samples.push((l + p).clamp(-32768, 32767) as i16);
                self.samples.push((r + p).clamp(-32768, 32767) as i16);
                self.ym_due += YM_SAMPLE_MCLK;
            }
        }
        self.now = t;
    }
}

impl Sound {
    pub fn new(rom: Vec<u8>) -> Sound {
        let mut z80 = z80::Z80::default();
        z80.reset();
        Sound {
            z80,
            chips: Chips {
                ram: Box::new([0; 0x2000]),
                ym: ym2612::Ym2612::default(),
                psg: psg::Psg::default(),
                bank: 0,
                rom,
                samples: Vec::new(),
                writes: Vec::new(),
                log: false,
                now: 0,
                ym_due: YM_SAMPLE_MCLK,
                psg_due: PSG_TICK_MCLK,
                psg_acc: 0,
                psg_n: 0,
            },
            reset: true,
            busreq: false,
            now: 0,
            started: false,
            next_vblank: FRAME_MCLK,
            int_end: 0,
        }
    }

    /// The 68000 writes the reset line ($A11200): true = held in reset.
    pub fn set_reset(&mut self, held: bool) {
        if held && !self.reset {
            self.z80.reset();
        }
        if !held && self.reset {
            self.z80.reset();
            self.started = true;
        }
        self.reset = held;
    }

    /// Runs the Z80 and the chips up to master clock `t`. While the Z80
    /// is held in reset or its bus is taken, only the chips run.
    pub fn run_until(&mut self, t: u64) {
        while self.now < t {
            if self.reset || !self.started || self.busreq {
                self.chips.catch_up(t);
                self.now = t;
                break;
            }
            if self.now < self.int_end && self.z80.iff1 {
                let n = self.z80.interrupt(&mut self.chips, 0xFF);
                self.now += n as u64 * 15;
            }
            self.chips.now = self.now;
            let n = self.z80.step(&mut self.chips);
            self.now += n as u64 * 15;
            self.chips.catch_up(self.now);
        }
    }

    /// The video frame ends: runs up to the VBlank and raises the Z80's
    /// interrupt line there.
    pub fn vblank(&mut self) {
        let t = self.next_vblank;
        self.run_until(t);
        self.int_end = t + INT_MCLK;
        self.next_vblank = t + FRAME_MCLK;
    }

    /// Master clock of the last VBlank.
    pub fn last_vblank(&self) -> u64 {
        self.next_vblank - FRAME_MCLK
    }
}
