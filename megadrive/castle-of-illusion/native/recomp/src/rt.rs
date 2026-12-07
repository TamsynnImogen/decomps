//! The machine the translated code runs on: 68000 registers and condition
//! codes, the bus (ROM, work RAM, VDP, joypad, Z80 area) and interrupts.
//!
//! This is not a CPU emulator: there is no instruction decoding or timing.
//! The translated routines (tools/recomp/gen_rust.py) operate on these
//! registers directly. Interrupts happen where the game waits for them:
//! in WaitVBlank ($0095B8), and in any other wait loop once it has run
//! longer than a frame's worth of work (`backedge`).

use crate::vdp::Vdp;
use coi_gameplay::state::Ram;

/// Where the host is called back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The game entered WaitVBlank: a frame's logic is complete
    /// (tools/trace_analyser/frame_snapshots.py takes its snapshots here).
    FrameLogicDone,
    /// A VBlank interrupt is about to be taken: the picture of this frame
    /// is what the VDP holds now; the joypad is read by the handler.
    VBlank,
    /// A frame of time has passed (`M::frames` counts them), whether or not
    /// the game took its VBlank interrupt (it masks it during loads). The
    /// sound system has run up to this point.
    FrameEnd,
}

pub type Hook = Box<dyn FnMut(&mut M, Event)>;
pub type Dispatch = fn(&mut M, u32) -> u32;

/// Steps (translated instructions) in one frame of 68000 time. The
/// translated code is not cycle-timed; this rate is measured from the
/// original's loads (frames without a WaitVBlank): the attract recording's
/// two long loads run 1,264,063 steps in 88 frames and 1,234,520 in 86
/// (about 14,360 a frame). A frame ends when the game waits for VBlank
/// (WaitVBlank) or after this many steps, whichever comes first.
pub const STEPS_PER_FRAME: u64 = 14_360;

pub struct M {
    pub d: [u32; 8],
    pub a: [u32; 8],
    pub usp: u32,
    pub x: bool,
    pub n: bool,
    pub z: bool,
    pub v: bool,
    pub c: bool,
    /// SR bits 8-15 (trace, supervisor, interrupt mask).
    pub sr_hi: u16,
    pub ram: Ram,
    pub rom: Vec<u8>,
    pub vdp: Vdp,
    pub zram: Box<[u8; 0x2000]>,
    pub z80_busreq: bool,
    pub z80_reset: bool,
    /// Pad 1 buttons, active high: bit 0 up, 1 down, 2 left, 3 right,
    /// 4 B, 5 C, 6 A, 7 start (the layout of JoyHeld).
    pub pad: u8,
    pad_th: bool,
    pad_ctrl: u8,
    /// Translated instructions executed.
    pub steps: u64,
    steps_at_vblank: u64,
    /// Set by WaitVBlank: the next wait-loop iteration takes VBlank.
    pub vblank_due: bool,
    pub vblanks: u64,
    /// Frames of time passed (`end_frame`), VBlank taken or not.
    pub frames: u64,
    vint_pending: bool,
    pub hook: Option<Hook>,
    pub dispatch: Dispatch,
    /// Runs the generated version of an overridden routine.
    pub original: Dispatch,
    /// PlayerHandler ($00AEA2) runs the hand-translated player
    /// (coi_gameplay::player) instead of the generated code.
    pub native_player: bool,
    /// The sound CPU and chips (coi_sound), when enabled. Z80 RAM is then
    /// the sound system's (`zram_read`); see `sync_sound` for timing.
    pub sound: Option<Box<coi_sound::Sound>>,
}

/// Master clocks per translated 68000 instruction, for placing the
/// 68000's accesses to the Z80 within a frame (`sync_sound`): about 9
/// 68000 cycles of 7 master clocks each.
pub const MCLK_PER_STEP: u64 = 63;

fn no_code(_: &mut M, pc: u32) -> u32 {
    panic!("no translated code (build/recomp/coi_recomp.rs missing) for ${pc:06X}")
}

#[inline(always)]
fn mask(bits: u32) -> u32 {
    if bits == 32 { 0xFFFF_FFFF } else { (1 << bits) - 1 }
}
#[inline(always)]
fn msb(bits: u32) -> u32 {
    1 << (bits - 1)
}

impl M {
    pub fn new(rom: Vec<u8>) -> M {
        M {
            d: [0; 8],
            a: [0; 8],
            usp: 0,
            x: false,
            n: false,
            z: false,
            v: false,
            c: false,
            sr_hi: 0x27,
            ram: Ram::default(),
            rom,
            vdp: Vdp::default(),
            zram: Box::new([0; 0x2000]),
            z80_busreq: false,
            z80_reset: false,
            pad: 0,
            pad_th: true,
            pad_ctrl: 0,
            steps: 0,
            steps_at_vblank: 0,
            vblank_due: false,
            vblanks: 0,
            frames: 0,
            vint_pending: false,
            sound: None,
            hook: None,
            dispatch: no_code,
            original: no_code,
            native_player: false,
        }
    }

    // ------------------------------------------------------------- bus
    #[inline]
    pub fn rb(&mut self, a: u32) -> u32 {
        let a = a & 0xFF_FFFF;
        if a >= 0xE0_0000 {
            self.ram.u8(a as u16) as u32
        } else if (a as usize) < self.rom.len() {
            self.rom[a as usize] as u32
        } else {
            self.io_read8(a)
        }
    }
    #[inline]
    pub fn rw(&mut self, a: u32) -> u32 {
        let a = a & 0xFF_FFFF;
        if a >= 0xE0_0000 {
            self.ram.u16(a as u16) as u32
        } else if (a as usize) + 1 < self.rom.len() {
            u16::from_be_bytes([self.rom[a as usize], self.rom[a as usize + 1]]) as u32
        } else {
            self.io_read16(a)
        }
    }
    #[inline]
    pub fn rl(&mut self, a: u32) -> u32 {
        (self.rw(a) << 16) | self.rw(a.wrapping_add(2))
    }
    #[inline]
    pub fn wb(&mut self, a: u32, v: u32) {
        let a = a & 0xFF_FFFF;
        if a >= 0xE0_0000 {
            self.ram.set_u8(a as u16, v as u8)
        } else {
            self.io_write8(a, v as u8)
        }
    }
    #[inline]
    pub fn ww(&mut self, a: u32, v: u32) {
        let a = a & 0xFF_FFFF;
        if a >= 0xE0_0000 {
            self.ram.set_u16(a as u16, v as u16)
        } else {
            self.io_write16(a, v as u16)
        }
    }
    #[inline]
    pub fn wl(&mut self, a: u32, v: u32) {
        self.ww(a, v >> 16);
        self.ww(a.wrapping_add(2), v & 0xFFFF);
    }

    fn io_read8(&mut self, a: u32) -> u32 {
        match a {
            0xA0_0000..=0xA0_3FFF => self.zram_read((a & 0x1FFF) as usize) as u32,
            0xA0_4000..=0xA0_5FFF => 0, // YM2612 status: not busy
            0xA1_0000 | 0xA1_0001 => 0xA0, // overseas, NTSC, no expansion
            0xA1_0002 | 0xA1_0003 => self.pad_read(),
            0xA1_1100 | 0xA1_1101 => u32::from(!self.z80_busreq), // 0 = granted
            0xC0_0000..=0xC0_001F => {
                let w = self.io_read16(a & !1);
                if a & 1 == 0 { w >> 8 } else { w & 0xFF }
            }
            _ => 0,
        }
    }
    fn io_read16(&mut self, a: u32) -> u32 {
        match a {
            0xC0_0000..=0xC0_0003 => self.vdp.read_data() as u32,
            0xC0_0004..=0xC0_0007 => self.vdp.read_status() as u32,
            0xC0_0008..=0xC0_000F => self.vdp.hv() as u32,
            0xA1_1100 => (u32::from(!self.z80_busreq)) << 8,
            _ => {
                let hi = self.io_read8(a);
                (hi << 8) | self.io_read8(a + 1)
            }
        }
    }
    fn io_write8(&mut self, a: u32, v: u8) {
        match a {
            0xA0_0000..=0xA0_3FFF => self.zram_write((a & 0x1FFF) as usize, v),
            0xA1_0002 | 0xA1_0003 => self.pad_th = v & 0x40 != 0,
            0xA1_0008 | 0xA1_0009 => self.pad_ctrl = v,
            0xA1_1100 => self.set_busreq(v & 1 != 0),
            0xA1_1200 => self.set_z80_reset(v & 1 == 0),
            0xC0_0000..=0xC0_0007 => self.io_write16(a & !1, u16::from_be_bytes([v, v])),
            _ => {}
        }
    }
    fn io_write16(&mut self, a: u32, v: u16) {
        match a {
            0xC0_0000..=0xC0_0003 => {
                if let Some(dma) = self.vdp.write_data(v) {
                    self.run_dma(dma)
                }
            }
            0xC0_0004..=0xC0_0007 => {
                if let Some(dma) = self.vdp.write_ctrl(v) {
                    self.run_dma(dma)
                }
            }
            0xA1_1100 => self.set_busreq(v & 0x100 != 0),
            0xA1_1200 => self.set_z80_reset(v & 0x100 == 0),
            0xA0_0000..=0xA1_FFFF => {
                self.io_write8(a, (v >> 8) as u8);
            }
            _ => {}
        }
    }

    /// 68000-to-VDP DMA: the VDP reads the bus.
    fn run_dma(&mut self, _: crate::vdp::DmaRequest) {
        let (mut src, len) = self.vdp.dma_source();
        for _ in 0..len {
            let w = self.rw(src) as u16;
            self.vdp.dma_write(w);
            src = (src & 0xFE_0000) | (src.wrapping_add(2) & 0x1_FFFF);
        }
        self.vdp.dma_done(src);
    }

    fn pad_read(&self) -> u32 {
        let p = !self.pad; // active low
        let th = if self.pad_th { 0x40 } else { 0 };
        let v = if self.pad_th {
            // TH high: C B R L D U
            (p & 0x0F) | ((p >> 4) & 1) << 4 | ((p >> 5) & 1) << 5
        } else {
            // TH low: Start A 0 0 D U
            (p & 0x03) | ((p >> 6) & 1) << 4 | ((p >> 7) & 1) << 5
        };
        (0x80 | th | (v as u32 & 0x3F)) as u32
    }

    // ----------------------------------------------------------- stack
    #[inline]
    pub fn push32(&mut self, v: u32) {
        self.a[7] = self.a[7].wrapping_sub(4);
        let sp = self.a[7];
        self.wl(sp, v);
    }
    #[inline]
    pub fn pop32(&mut self) -> u32 {
        let sp = self.a[7];
        let v = self.rl(sp);
        self.a[7] = sp.wrapping_add(4);
        v
    }
    pub fn push16(&mut self, v: u32) {
        self.a[7] = self.a[7].wrapping_sub(2);
        let sp = self.a[7];
        self.ww(sp, v);
    }
    pub fn pop16(&mut self) -> u32 {
        let sp = self.a[7];
        let v = self.rw(sp);
        self.a[7] = sp.wrapping_add(2);
        v
    }

    // ------------------------------------------------- status register
    pub fn sr(&self) -> u32 {
        (self.sr_hi as u32) << 8
            | (self.x as u32) << 4
            | (self.n as u32) << 3
            | (self.z as u32) << 2
            | (self.v as u32) << 1
            | self.c as u32
    }
    pub fn set_ccr(&mut self, v: u32) {
        self.x = v & 16 != 0;
        self.n = v & 8 != 0;
        self.z = v & 4 != 0;
        self.v = v & 2 != 0;
        self.c = v & 1 != 0;
    }
    pub fn set_sr(&mut self, v: u32) {
        self.sr_hi = ((v >> 8) & 0xA7) as u16;
        self.set_ccr(v);
    }
    pub fn sr_op(&mut self, op: char, v: u32) {
        let s = self.sr();
        self.set_sr(match op {
            '&' => s & v,
            '|' => s | v,
            _ => s ^ v,
        });
    }
    pub fn ccr_op(&mut self, op: char, v: u32) {
        let s = self.sr() & 0xFF;
        self.set_ccr(match op {
            '&' => s & v,
            '|' => s | v,
            _ => s ^ v,
        });
    }
    pub fn rte(&mut self) -> u32 {
        let sr = self.pop16();
        let pc = self.pop32();
        self.set_sr(sr);
        pc & 0xFF_FFFF
    }

    // -------------------------------------------------------- arithmetic
    #[inline(always)]
    pub fn nz(&mut self, v: u32, bits: u32) {
        let v = v & mask(bits);
        self.n = v & msb(bits) != 0;
        self.z = v == 0;
        self.v = false;
        self.c = false;
    }
    /// d + s, all flags.
    #[inline(always)]
    pub fn add(&mut self, bits: u32, s: u32, d: u32) -> u32 {
        let m = mask(bits);
        let (s, d) = (s & m, d & m);
        let r = d.wrapping_add(s) & m;
        self.c = (d as u64 + s as u64) > m as u64;
        self.x = self.c;
        self.v = (s ^ r) & (d ^ r) & msb(bits) != 0;
        self.z = r == 0;
        self.n = r & msb(bits) != 0;
        r
    }
    /// d - s, all flags.
    #[inline(always)]
    pub fn sub(&mut self, bits: u32, s: u32, d: u32) -> u32 {
        let r = self.cmp(bits, s, d);
        self.x = self.c;
        r
    }
    /// d - s, flags except X.
    #[inline(always)]
    pub fn cmp(&mut self, bits: u32, s: u32, d: u32) -> u32 {
        let m = mask(bits);
        let (s, d) = (s & m, d & m);
        let r = d.wrapping_sub(s) & m;
        self.c = s > d;
        self.v = (s ^ d) & (r ^ d) & msb(bits) != 0;
        self.z = r == 0;
        self.n = r & msb(bits) != 0;
        r
    }
    pub fn shift(&mut self, kind: &str, bits: u32, v: u32, cnt: u32) -> u32 {
        let m = mask(bits);
        let top = msb(bits);
        let mut v = v & m;
        let mut c = false;
        let mut ov = false;
        if cnt == 0 {
            self.c = if kind.starts_with("rox") { self.x } else { false };
            self.v = false;
            self.n = v & top != 0;
            self.z = v == 0;
            return v;
        }
        for _ in 0..cnt {
            match kind {
                "asl" => {
                    c = v & top != 0;
                    let nv = (v << 1) & m;
                    if (nv ^ v) & top != 0 {
                        ov = true;
                    }
                    v = nv;
                    self.x = c;
                }
                "lsl" => {
                    c = v & top != 0;
                    v = (v << 1) & m;
                    self.x = c;
                }
                "asr" => {
                    c = v & 1 != 0;
                    v = (v >> 1) | (v & top);
                    self.x = c;
                }
                "lsr" => {
                    c = v & 1 != 0;
                    v >>= 1;
                    self.x = c;
                }
                "rol" => {
                    c = v & top != 0;
                    v = ((v << 1) | c as u32) & m;
                }
                "ror" => {
                    c = v & 1 != 0;
                    v = (v >> 1) | if c { top } else { 0 };
                }
                "roxl" => {
                    c = v & top != 0;
                    v = ((v << 1) | self.x as u32) & m;
                    self.x = c;
                }
                "roxr" => {
                    c = v & 1 != 0;
                    v = (v >> 1) | if self.x { top } else { 0 };
                    self.x = c;
                }
                _ => unreachable!(),
            }
        }
        self.c = c;
        self.v = ov;
        self.n = v & top != 0;
        self.z = v == 0;
        v
    }
    pub fn mulu(&mut self, s: u32, r: usize) {
        self.d[r] = (self.d[r] & 0xFFFF) * (s & 0xFFFF);
        let v = self.d[r];
        self.nz(v, 32);
    }
    pub fn muls(&mut self, s: u32, r: usize) {
        self.d[r] = ((self.d[r] as u16 as i16 as i32) * (s as u16 as i16 as i32)) as u32;
        let v = self.d[r];
        self.nz(v, 32);
    }
    pub fn divu(&mut self, s: u32, r: usize) {
        let s = s & 0xFFFF;
        assert!(s != 0, "divu by zero");
        let d = self.d[r];
        let q = d / s;
        self.c = false;
        if q > 0xFFFF {
            self.v = true;
            self.n = true;
            self.z = false;
            return;
        }
        self.d[r] = ((d % s) << 16) | q;
        self.n = q & 0x8000 != 0;
        self.z = q == 0;
        self.v = false;
    }
    pub fn divs(&mut self, s: u32, r: usize) {
        let s = s as u16 as i16 as i32;
        assert!(s != 0, "divs by zero");
        let d = self.d[r] as i32;
        let q = d.wrapping_div(s);
        self.c = false;
        if q > i16::MAX as i32 || q < i16::MIN as i32 {
            self.v = true;
            self.n = true;
            self.z = false;
            return;
        }
        let rem = d.wrapping_rem(s);
        self.d[r] = ((rem as u32 & 0xFFFF) << 16) | (q as u32 & 0xFFFF);
        self.n = q & 0x8000 != 0;
        self.z = q == 0;
        self.v = false;
    }

    // ---------------------------------------------------- control flow
    /// A loop's back edge: where an interrupt can arrive while the game
    /// waits for one.
    #[inline]
    pub fn backedge(&mut self, pc: u32) {
        if self.vblank_due || self.steps - self.steps_at_vblank > STEPS_PER_FRAME {
            self.end_frame();
        }
        if self.vint_pending && (self.sr_hi & 7) < 6 {
            self.vint_pending = false;
            self.interrupt(6, pc);
        }
    }

    /// A frame of time has passed: the sound system runs to the VBlank and
    /// the VBlank interrupt becomes pending (taken once the 68000's mask
    /// allows it; during loads the game masks it, and the frames pass).
    fn end_frame(&mut self) {
        self.vblank_due = false;
        self.steps_at_vblank = self.steps;
        self.frames += 1;
        self.vint_pending = true;
        if let Some(s) = self.sound.as_mut() {
            s.vblank();
        }
        self.event(Event::FrameEnd);
    }

    fn set_z80_reset(&mut self, held: bool) {
        self.sync_sound();
        self.z80_reset = held;
        if let Some(s) = self.sound.as_mut() {
            s.set_reset(held);
        }
    }

    /// Brings the Z80 and sound chips up to the 68000's estimated time.
    /// The translated code is not cycle-timed: time within the frame is
    /// estimated from the instructions executed since VBlank
    /// (`MCLK_PER_STEP`), capped at the frame's end. The Z80 only needs it
    /// when the 68000 touches it (Z80 RAM, bus request, reset), which is
    /// when this runs.
    fn sync_sound(&mut self) {
        let since = self.steps - self.steps_at_vblank;
        if let Some(s) = self.sound.as_mut() {
            let t = s.last_vblank() + (since * MCLK_PER_STEP).min(coi_sound::FRAME_MCLK - 1);
            s.run_until(t);
        }
    }

    pub fn zram_read(&mut self, i: usize) -> u8 {
        self.sync_sound();
        match self.sound.as_ref() {
            Some(s) => s.chips.ram[i],
            None => self.zram[i],
        }
    }
    pub fn zram_write(&mut self, i: usize, v: u8) {
        self.sync_sound();
        match self.sound.as_mut() {
            Some(s) => s.chips.ram[i] = v,
            None => self.zram[i] = v,
        }
    }
    fn set_busreq(&mut self, held: bool) {
        self.sync_sound();
        self.z80_busreq = held;
        if let Some(s) = self.sound.as_mut() {
            s.busreq = held;
        }
    }

    /// Takes interrupt `level` (if the mask allows it) as if it arrived
    /// just before the instruction at `pc`.
    pub fn interrupt(&mut self, level: u32, pc: u32) {
        let mask = self.sr_hi as u32 & 7;
        if level <= mask && level != 7 {
            return;
        }
        if level == 6 {
            self.vblanks += 1;
            self.vdp.in_vblank = true;
            self.event(Event::VBlank);
        }
        let sr = self.sr();
        self.push32(pc);
        self.push16(sr);
        self.sr_hi = (self.sr_hi & !7) | level as u16 | 0x20;
        let vector = self.rl(0x60 + level * 4);
        let back = (self.dispatch)(self, vector);
        self.vdp.in_vblank = false;
        assert_eq!(back, pc, "interrupt handler returned elsewhere");
    }

    pub fn event(&mut self, e: Event) {
        if let Some(mut h) = self.hook.take() {
            h(self, e);
            if self.hook.is_none() {
                self.hook = Some(h);
            }
        }
    }

    pub fn dispatch_other(&mut self, pc: u32) -> u32 {
        if pc >= 0xE0_0000 && self.rw(pc) == 0x4EF9 {
            // RAM vector stub: jmp (xxx).l
            let t = self.rl(pc + 2);
            return (self.dispatch)(self, t);
        }
        panic!("no translated code at ${pc:06X}")
    }
    pub fn bad_entry(&mut self, routine: u32, pc: u32) -> u32 {
        panic!("routine ${routine:06X} entered at ${pc:06X}, not one of its blocks")
    }
    pub fn unsupported(&mut self, pc: u32, what: &str) {
        panic!("untranslated instruction at ${pc:06X}: {what}")
    }
    pub fn halt(&mut self) -> u32 {
        panic!("halted")
    }

    /// Power-on: supervisor mode, interrupts masked, SSP and PC from the
    /// ROM's vectors. Returns the PC to `run_from`.
    pub fn reset(&mut self) -> u32 {
        self.set_sr(0x2700);
        self.a[7] = self.rl(0);
        self.rl(4) & 0xFF_FFFF
    }

    /// Runs from `pc` forever (returns only by panic/unwind from a hook).
    pub fn run_from(&mut self, mut pc: u32) -> ! {
        loop {
            pc = (self.dispatch)(self, pc);
        }
    }
}

/// WaitVBlank ($0095B8): the end of a frame's logic. Tells the host, then
/// runs the original routine, whose wait loop takes the VBlank interrupt.
pub fn wait_vblank(m: &mut M) -> u32 {
    m.event(Event::FrameLogicDone);
    m.vblank_due = true;
    (m.original)(m, 0x0095B8)
}
