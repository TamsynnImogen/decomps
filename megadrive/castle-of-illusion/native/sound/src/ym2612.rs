//! YM2612 (OPN2) FM synthesis, one output sample per 144 chip clocks
//! (~53,267 Hz on an NTSC console).
//!
//! Written for this project after the chip's documented operation: the
//! structure (logarithmic sine and exponent tables, 10-bit envelope
//! attenuation stepped every 3 samples through the rate tables, detune and
//! multiple, rate scaling, the eight algorithms with operator 1 feedback,
//! LFO amplitude and phase modulation, channel 3 special mode, the DAC on
//! channel 6, timers A and B) and the chip constants (envelope increment,
//! rate, detune and LFO tables) are those published with MAME's fm.c
//! (Tatsuyuki Satoh) and used by Genesis Plus GX; no code is copied.
//!
//! SSG-EG ($90-$9E) is not modelled: in all 33 recordings the driver only
//! writes 0 there (868 writes; build/m7/frames/*.sound). Output is not
//! bit-exact with any emulator. Verification: the register writes that
//! drive it (recomp/tests/sound.rs) and a comparison of the rendered sound
//! with the reference core's (docs/native-engine-architecture.md, "Sound").

const FREQ_SH: u32 = 16;
const FREQ_MASK: u32 = (1 << FREQ_SH) - 1;
const SIN_BITS: u32 = 10;
const SIN_LEN: usize = 1 << SIN_BITS;
const SIN_MASK: u32 = SIN_LEN as u32 - 1;
const TL_RES_LEN: usize = 256;
const TL_TAB_LEN: usize = 13 * 2 * TL_RES_LEN;
const ENV_BITS: u32 = 10;
const MAX_ATT: i32 = (1 << ENV_BITS) - 1;
const ENV_QUIET: u32 = (TL_TAB_LEN >> 3) as u32;
const ENV_STEP: f64 = 128.0 / 1024.0;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
enum Eg {
    #[default]
    Off,
    Rel,
    Sus,
    Dec,
    Att,
}

// MAME fm.c rate tables
const EG_INC: [u8; 19 * 8] = [
    0, 1, 0, 1, 0, 1, 0, 1, //
    0, 1, 0, 1, 1, 1, 0, 1, //
    0, 1, 1, 1, 0, 1, 1, 1, //
    0, 1, 1, 1, 1, 1, 1, 1, //
    1, 1, 1, 1, 1, 1, 1, 1, //
    1, 1, 1, 2, 1, 1, 1, 2, //
    1, 2, 1, 2, 1, 2, 1, 2, //
    1, 2, 2, 2, 1, 2, 2, 2, //
    2, 2, 2, 2, 2, 2, 2, 2, //
    2, 2, 2, 4, 2, 2, 2, 4, //
    2, 4, 2, 4, 2, 4, 2, 4, //
    2, 4, 4, 4, 2, 4, 4, 4, //
    4, 4, 4, 4, 4, 4, 4, 4, //
    4, 4, 4, 8, 4, 4, 4, 8, //
    4, 8, 4, 8, 4, 8, 4, 8, //
    4, 8, 8, 8, 4, 8, 8, 8, //
    8, 8, 8, 8, 8, 8, 8, 8, //
    16, 16, 16, 16, 16, 16, 16, 16, //
    0, 0, 0, 0, 0, 0, 0, 0,
];

fn rate_select(i: usize) -> u8 {
    // 32 dummy (infinite) rates, 4*12 rates with 4 sub-steps, rates 48-63,
    // 32 dummy rates (index 0..127+32)
    let o = |n: u8| n * 8;
    match i {
        0..=31 => o(18),
        32..=79 => {
            let r = (i - 32) % 4;
            [o(0), o(1), o(2), o(3)][r]
        }
        80..=83 => [o(4), o(5), o(6), o(7)][i - 80],
        84..=87 => [o(8), o(9), o(10), o(11)][i - 84],
        88..=91 => [o(12), o(13), o(14), o(15)][i - 88],
        _ => o(16),
    }
}

fn rate_shift(i: usize) -> u8 {
    match i {
        0..=31 => 0,
        32..=79 => 11 - ((i - 32) / 4) as u8,
        _ => 0,
    }
}

const DT_TAB: [u8; 4 * 32] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
    0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 8, 8, //
    1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 16, 16, 16, //
    2, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 20, 22, 22, 22, 22,
];

const FKTABLE: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 3, 3, 3, 3, 3, 3];
const LFO_SAMPLES_PER_STEP: [u32; 8] = [108, 77, 71, 67, 62, 44, 8, 5];
const LFO_AMS_SHIFT: [u8; 4] = [8, 3, 1, 0];
const LFO_PM_OUTPUT: [[u8; 8]; 7 * 8] = {
    // [fnum bit][pms] rows from fm.c
    let rows: [[u8; 8]; 56] = [
        // FNUM BIT 4
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 1, 1, 1],
        // FNUM BIT 5
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 1, 1, 1], [0, 0, 1, 1, 2, 2, 2, 3],
        // FNUM BIT 6
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 1, 1, 1], [0, 0, 1, 1, 2, 2, 2, 3], [0, 0, 2, 3, 4, 4, 5, 6],
        // FNUM BIT 7
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 1, 1, 1],
        [0, 0, 0, 0, 1, 1, 1, 1], [0, 0, 1, 1, 2, 2, 2, 3], [0, 0, 2, 3, 4, 4, 5, 6], [0, 0, 4, 6, 8, 8, 0xa, 0xc],
        // FNUM BIT 8
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 1, 1, 1], [0, 0, 0, 0, 1, 1, 1, 1], [0, 0, 0, 0, 1, 1, 1, 1],
        [0, 0, 1, 1, 2, 2, 2, 3], [0, 0, 2, 3, 4, 4, 5, 6], [0, 0, 4, 6, 8, 8, 0xa, 0xc], [0, 0, 8, 0xc, 0x10, 0x10, 0x14, 0x18],
        // FNUM BIT 9
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 1, 1, 1], [0, 0, 0, 0, 2, 2, 2, 2], [0, 0, 0, 0, 2, 2, 2, 2],
        [0, 0, 2, 3, 4, 4, 5, 6], [0, 0, 4, 6, 8, 8, 0xa, 0xc], [0, 0, 8, 0xc, 0x10, 0x10, 0x14, 0x18], [0, 0, 0x10, 0x18, 0x20, 0x20, 0x28, 0x30],
        // FNUM BIT 10
        [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 2, 2, 2, 2], [0, 0, 0, 0, 4, 4, 4, 4], [0, 0, 0, 0, 4, 4, 4, 4],
        [0, 0, 4, 6, 8, 8, 0xa, 0xc], [0, 0, 8, 0xc, 0x10, 0x10, 0x14, 0x18], [0, 0, 0x10, 0x18, 0x20, 0x20, 0x28, 0x30], [0, 0, 0x20, 0x30, 0x40, 0x40, 0x50, 0x60],
    ];
    rows
};

struct Tables {
    tl: Vec<i32>,
    sin: Vec<u32>,
    lfo_pm: Vec<i32>, // [128 fnum][8 pms][32 steps]
}

fn tables() -> &'static Tables {
    use std::sync::OnceLock;
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut tl = vec![0i32; TL_TAB_LEN];
        for x in 0..TL_RES_LEN {
            let m = (1u32 << 16) as f64 / 2f64.powf((x as f64 + 1.0) * (ENV_STEP / 4.0) / 8.0);
            let mut n = m.floor() as i32;
            n >>= 4;
            n = if n & 1 != 0 { (n >> 1) + 1 } else { n >> 1 };
            n <<= 2;
            tl[x * 2] = n;
            tl[x * 2 + 1] = -n;
            for i in 1..13 {
                tl[x * 2 + i * 2 * TL_RES_LEN] = n >> i;
                tl[x * 2 + 1 + i * 2 * TL_RES_LEN] = -(n >> i);
            }
        }
        let mut sin = vec![0u32; SIN_LEN];
        for (i, s) in sin.iter_mut().enumerate() {
            let m = (((i * 2) + 1) as f64 * std::f64::consts::PI / SIN_LEN as f64).sin();
            let o = if m > 0.0 { 8.0 * (1.0 / m).ln() / 2f64.ln() } else { 8.0 * (-1.0 / m).ln() / 2f64.ln() };
            let o = o / (ENV_STEP / 4.0);
            let mut n = (2.0 * o) as i32;
            n = if n & 1 != 0 { (n >> 1) + 1 } else { n >> 1 };
            *s = (n * 2) as u32 + if m >= 0.0 { 0 } else { 1 };
        }
        let mut lfo_pm = vec![0i32; 128 * 8 * 32];
        for i in 0..8usize {
            for fnum in 0..128usize {
                for step in 0..8usize {
                    let mut value = 0u8;
                    for bit in 0..7usize {
                        if fnum & (1 << bit) != 0 {
                            value += LFO_PM_OUTPUT[bit * 8 + i][step];
                        }
                    }
                    let base = fnum * 32 * 8 + i * 32;
                    let v = value as i32;
                    lfo_pm[base + step] = v;
                    lfo_pm[base + (step ^ 7) + 8] = v;
                    lfo_pm[base + step + 16] = -v;
                    lfo_pm[base + (step ^ 7) + 24] = -v;
                }
            }
        }
        Tables { tl, sin, lfo_pm }
    })
}

#[derive(Clone, Default)]
struct Slot {
    dt: u8,
    ksr_shift: u8,
    ar: u32,
    d1r: u32,
    d2r: u32,
    rr: u32,
    ksr: u8,
    mul: u32,
    phase: u32,
    incr: i32,
    state: Eg,
    tl: u32,
    volume: i32,
    sl: u32,
    vol_out: u32,
    eg_sh_ar: u8,
    eg_sel_ar: u8,
    eg_sh_d1r: u8,
    eg_sel_d1r: u8,
    eg_sh_d2r: u8,
    eg_sel_d2r: u8,
    eg_sh_rr: u8,
    eg_sel_rr: u8,
    key: bool,
    am_mask: u32,
}

#[derive(Clone, Default)]
struct Channel {
    slot: [Slot; 4], // register order: op1, op3, op2, op4 (slots 0..3 = S1,S3,S2,S4)
    algo: u8,
    fb: u8,
    op1_out: [i32; 2],
    ams: u8,
    pms: u32,
    fc: u32,
    kcode: u8,
    block_fnum: u32,
    pan_l: bool,
    pan_r: bool,
    mem_value: i32,
}

pub struct Ym2612 {
    ch: [Channel; 6],
    addr: [u8; 2],
    reg_a4: u8,
    reg_ac: u8,
    sl3_fn: [u32; 3],
    sl3_kcode: [u8; 3],
    ch3_mode: u8,
    timer_a: u32,
    timer_a_cnt: i32,
    timer_b: u32,
    timer_b_cnt: i32,
    timer_b_sub: u32,
    timer_ctrl: u8,
    status: u8,
    eg_cnt: u32,
    eg_timer: u32,
    lfo_on: bool,
    lfo_cnt: u32,
    lfo_step_samples: u32,
    lfo_step: u32,
    dac_on: bool,
    dac_out: i32,
}

impl Default for Ym2612 {
    fn default() -> Self {
        let mut y = Ym2612 {
            ch: Default::default(),
            addr: [0; 2],
            reg_a4: 0,
            reg_ac: 0,
            sl3_fn: [0; 3],
            sl3_kcode: [0; 3],
            ch3_mode: 0,
            timer_a: 0,
            timer_a_cnt: 1024,
            timer_b: 0,
            timer_b_cnt: 256,
            timer_b_sub: 0,
            timer_ctrl: 0,
            status: 0,
            eg_cnt: 1,
            eg_timer: 0,
            lfo_on: false,
            lfo_cnt: 0,
            lfo_step_samples: LFO_SAMPLES_PER_STEP[0],
            lfo_step: 0,
            dac_on: false,
            dac_out: 0,
        };
        for c in y.ch.iter_mut() {
            c.pan_l = true;
            c.pan_r = true;
            for s in c.slot.iter_mut() {
                s.volume = MAX_ATT;
                s.vol_out = MAX_ATT as u32;
                s.state = Eg::Off;
            }
        }
        for c in 0..6 {
            for s in 0..4 {
                y.refresh_rates(c, s);
            }
        }
        y
    }
}

impl Ym2612 {
    pub fn status(&self) -> u8 {
        self.status
    }

    /// A write to port 0-3 ($4000-$4003 on the Z80 side).
    pub fn write(&mut self, port: u8, v: u8) {
        let part = (port >> 1) as usize & 1;
        if port & 1 == 0 {
            self.addr[part] = v;
            return;
        }
        let r = self.addr[part];
        if part == 0 && r < 0x30 {
            self.write_mode(r, v);
        } else if r >= 0x30 {
            self.write_reg(part, r, v);
        }
    }

    fn write_mode(&mut self, r: u8, v: u8) {
        match r {
            0x22 => {
                self.lfo_on = v & 8 != 0;
                if !self.lfo_on {
                    self.lfo_cnt = 0;
                    self.lfo_step = 0;
                }
                self.lfo_step_samples = LFO_SAMPLES_PER_STEP[(v & 7) as usize];
            }
            0x24 => self.timer_a = (self.timer_a & 3) | (v as u32) << 2,
            0x25 => self.timer_a = (self.timer_a & !3) | (v as u32 & 3),
            0x26 => self.timer_b = v as u32,
            0x27 => {
                if v & 1 != 0 && self.timer_ctrl & 1 == 0 {
                    self.timer_a_cnt = 1024 - self.timer_a as i32;
                }
                if v & 2 != 0 && self.timer_ctrl & 2 == 0 {
                    self.timer_b_cnt = 256 - self.timer_b as i32;
                    self.timer_b_sub = 0;
                }
                if v & 0x10 != 0 {
                    self.status &= !1;
                }
                if v & 0x20 != 0 {
                    self.status &= !2;
                }
                self.timer_ctrl = v;
                self.ch3_mode = v & 0xC0;
                // channel 3 mode change: recompute its phase increments
                self.ch[2].slot[0].incr = -1;
            }
            0x28 => {
                let c = (v & 3) as usize;
                if c == 3 {
                    return;
                }
                let c = c + if v & 4 != 0 { 3 } else { 0 };
                // key bits: 4 = op1 (slot 0), 5 = op2 (slot 2), 6 = op3 (slot 1), 7 = op4 (slot 3)
                for (bit, s) in [(4, 0), (5, 2), (6, 1), (7, 3)] {
                    if v & (1 << bit) != 0 {
                        self.key_on(c, s)
                    } else {
                        self.key_off(c, s)
                    }
                }
            }
            0x2A => self.dac_out = ((v as i32) - 0x80) << 6,
            0x2B => self.dac_on = v & 0x80 != 0,
            _ => {}
        }
    }

    fn key_on(&mut self, c: usize, s: usize) {
        let sl = &mut self.ch[c].slot[s];
        if !sl.key {
            sl.key = true;
            sl.phase = 0;
            if sl.ar + (sl.ksr as u32) < 32 + 62 {
                sl.state = Eg::Att;
            } else {
                sl.volume = 0;
                sl.state = Eg::Dec;
            }
            sl.vol_out = sl.volume as u32 + sl.tl;
        }
    }
    fn key_off(&mut self, c: usize, s: usize) {
        let sl = &mut self.ch[c].slot[s];
        if sl.key {
            sl.key = false;
            if sl.state > Eg::Rel {
                sl.state = Eg::Rel;
            }
        }
    }

    fn write_reg(&mut self, part: usize, r: u8, v: u8) {
        let cn = (r & 3) as usize;
        if cn == 3 {
            return;
        }
        let c = cn + part * 3;
        // slot index from register bits 2-3: 0 = op1, 1 = op3, 2 = op2, 3 = op4
        let s = ((r >> 2) & 3) as usize;
        match r & 0xF0 {
            0x30 => {
                let sl = &mut self.ch[c].slot[s];
                sl.mul = if v & 0x0F != 0 { (v as u32 & 0x0F) * 2 } else { 1 };
                sl.dt = (v >> 4) & 7;
                self.ch[c].slot[0].incr = -1;
            }
            0x40 => {
                let sl = &mut self.ch[c].slot[s];
                sl.tl = (v as u32 & 0x7F) << (ENV_BITS - 7);
                sl.vol_out = (sl.volume as u32).min(MAX_ATT as u32) + sl.tl;
            }
            0x50 => {
                let sl = &mut self.ch[c].slot[s];
                sl.ar = if v & 0x1F != 0 { 32 + ((v as u32 & 0x1F) << 1) } else { 0 };
                let old = sl.ksr_shift;
                sl.ksr_shift = 3 - (v >> 6);
                if old != sl.ksr_shift {
                    self.ch[c].slot[0].incr = -1;
                }
                self.refresh_rates(c, s);
            }
            0x60 => {
                let sl = &mut self.ch[c].slot[s];
                sl.am_mask = if v & 0x80 != 0 { !0 } else { 0 };
                sl.d1r = if v & 0x1F != 0 { 32 + ((v as u32 & 0x1F) << 1) } else { 0 };
                self.refresh_rates(c, s);
            }
            0x70 => {
                let sl = &mut self.ch[c].slot[s];
                sl.d2r = if v & 0x1F != 0 { 32 + ((v as u32 & 0x1F) << 1) } else { 0 };
                self.refresh_rates(c, s);
            }
            0x80 => {
                let sl = &mut self.ch[c].slot[s];
                let slv = (v >> 4) as u32;
                sl.sl = if slv == 15 { 31 << 5 } else { slv << 5 };
                sl.rr = 34 + ((v as u32 & 0x0F) << 2);
                self.refresh_rates(c, s);
            }
            0x90 => {} // SSG-EG: not modelled (the game writes only 0)
            0xA0 => match r & 0x0C {
                0x00 => {
                    let fnum = (((self.reg_a4 & 7) as u32) << 8) | v as u32;
                    let blk = (self.reg_a4 >> 3) as u32;
                    let ch = &mut self.ch[c];
                    ch.kcode = ((blk << 2) as u8) | FKTABLE[(fnum >> 7) as usize];
                    ch.fc = fnum << (5 + blk);
                    ch.block_fnum = (blk << 11) | fnum;
                    ch.slot[0].incr = -1;
                }
                0x04 => self.reg_a4 = v & 0x3F,
                0x08 => {
                    if c < 3 {
                        let fnum = (((self.reg_ac & 7) as u32) << 8) | v as u32;
                        let blk = (self.reg_ac >> 3) as u32;
                        self.sl3_kcode[cn] = ((blk << 2) as u8) | FKTABLE[(fnum >> 7) as usize];
                        self.sl3_fn[cn] = fnum << (5 + blk);
                        self.ch[2].slot[0].incr = -1;
                    }
                }
                _ => {
                    if c < 3 {
                        self.reg_ac = v & 0x3F;
                    }
                }
            },
            0xB0 => match r & 0x0C {
                0x00 => {
                    let ch = &mut self.ch[c];
                    ch.fb = (v >> 3) & 7;
                    ch.algo = v & 7;
                }
                0x04 => {
                    let ch = &mut self.ch[c];
                    ch.pan_l = v & 0x80 != 0;
                    ch.pan_r = v & 0x40 != 0;
                    ch.ams = LFO_AMS_SHIFT[((v >> 4) & 3) as usize];
                    ch.pms = (v as u32 & 7) * 32;
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn refresh_rates(&mut self, c: usize, s: usize) {
        let sl = &mut self.ch[c].slot[s];
        let ksr = sl.ksr as usize;
        let set = |rate: u32| -> (u8, u8) {
            let i = rate as usize + ksr;
            (rate_shift(i.min(159)), rate_select(i.min(159)))
        };
        let (a, b) = if sl.ar + (sl.ksr as u32) < 32 + 62 { set(sl.ar) } else { (0, 17 * 8) };
        sl.eg_sh_ar = a;
        sl.eg_sel_ar = b;
        (sl.eg_sh_d1r, sl.eg_sel_d1r) = set(sl.d1r);
        (sl.eg_sh_d2r, sl.eg_sel_d2r) = set(sl.d2r);
        (sl.eg_sh_rr, sl.eg_sel_rr) = set(sl.rr);
    }


    fn calc_fcslot(&mut self, c: usize, s: usize, fc: u32, kc: u8) {
        let sl = &mut self.ch[c].slot[s];
        // fc is fnum << (5 + block) (fm.c fn_table at the native rate);
        // detune in the same units
        let dt = DT_TAB[(sl.dt & 3) as usize * 32 + kc as usize] as i32 * 64;
        let dt = if sl.dt & 4 != 0 { -dt } else { dt };
        let mut f = fc as i32 + dt;
        if f < 0 {
            f += 0x20000 << 6;
        }
        sl.incr = ((f as u32).wrapping_mul(sl.mul) >> 1) as i32;
        let ksr = kc >> sl.ksr_shift;
        if sl.ksr != ksr {
            sl.ksr = ksr;
            self.refresh_rates(c, s);
        }
    }

    fn update_phase_incr(&mut self, c: usize) {
        if self.ch[c].slot[0].incr != -1 {
            return;
        }
        let (fc, kc) = (self.ch[c].fc, self.ch[c].kcode);
        if c == 2 && self.ch3_mode != 0 {
            // op1 = sl3[1], op3 = sl3[2]? register map: A9->op1(slot0), AA->op2? use fm.c mapping
            // fm.c: SLOT1 <- SL3.fc[1], SLOT2 <- SL3.fc[2], SLOT3 <- SL3.fc[0], SLOT4 <- channel
            self.calc_fcslot(2, 0, self.sl3_fn[1], self.sl3_kcode[1]);
            self.calc_fcslot(2, 2, self.sl3_fn[2], self.sl3_kcode[2]);
            self.calc_fcslot(2, 1, self.sl3_fn[0], self.sl3_kcode[0]);
            self.calc_fcslot(2, 3, fc, kc);
        } else {
            for s in 0..4 {
                self.calc_fcslot(c, s, fc, kc);
            }
        }
    }

    fn advance_eg(&mut self) {
        let cnt = self.eg_cnt;
        for c in self.ch.iter_mut() {
            for sl in c.slot.iter_mut() {
                match sl.state {
                    Eg::Att => {
                        if cnt & ((1u32 << sl.eg_sh_ar) - 1) == 0 {
                            let inc = EG_INC[sl.eg_sel_ar as usize + ((cnt >> sl.eg_sh_ar) & 7) as usize] as i32;
                            sl.volume += (!sl.volume * inc) >> 4;
                            if sl.volume <= 0 {
                                sl.volume = 0;
                                sl.state = Eg::Dec;
                            }
                        }
                    }
                    Eg::Dec => {
                        if cnt & ((1u32 << sl.eg_sh_d1r) - 1) == 0 {
                            sl.volume += EG_INC[sl.eg_sel_d1r as usize + ((cnt >> sl.eg_sh_d1r) & 7) as usize] as i32;
                            if sl.volume as u32 >= sl.sl {
                                sl.state = Eg::Sus;
                            }
                        }
                    }
                    Eg::Sus => {
                        if cnt & ((1u32 << sl.eg_sh_d2r) - 1) == 0 {
                            sl.volume += EG_INC[sl.eg_sel_d2r as usize + ((cnt >> sl.eg_sh_d2r) & 7) as usize] as i32;
                            if sl.volume >= MAX_ATT {
                                sl.volume = MAX_ATT;
                            }
                        }
                    }
                    Eg::Rel => {
                        if cnt & ((1u32 << sl.eg_sh_rr) - 1) == 0 {
                            sl.volume += EG_INC[sl.eg_sel_rr as usize + ((cnt >> sl.eg_sh_rr) & 7) as usize] as i32;
                            if sl.volume >= MAX_ATT {
                                sl.volume = MAX_ATT;
                                sl.state = Eg::Off;
                            }
                        }
                    }
                    Eg::Off => {}
                }
                sl.vol_out = sl.volume as u32 + sl.tl;
            }
        }
    }

    fn op(t: &Tables, phase: u32, env: u32, pm: i32) -> i32 {
        let idx = (((phase & !FREQ_MASK) as i32).wrapping_add(pm.wrapping_shl(15)) as u32 >> FREQ_SH) & SIN_MASK;
        let p = (env << 3) + t.sin[idx as usize];
        if p as usize >= TL_TAB_LEN { 0 } else { t.tl[p as usize] }
    }
    fn op1(t: &Tables, phase: u32, env: u32, pm: i32) -> i32 {
        let idx = (((phase & !FREQ_MASK) as i32).wrapping_add(pm) as u32 >> FREQ_SH) & SIN_MASK;
        let p = (env << 3) + t.sin[idx as usize];
        if p as usize >= TL_TAB_LEN { 0 } else { t.tl[p as usize] }
    }

    /// Advances the timers by one sample (timer A counts samples, timer B
    /// every 16th sample).
    fn tick_timers(&mut self) {
        if self.timer_ctrl & 1 != 0 {
            self.timer_a_cnt -= 1;
            if self.timer_a_cnt <= 0 {
                if self.timer_ctrl & 4 != 0 {
                    self.status |= 1;
                }
                self.timer_a_cnt += 1024 - self.timer_a as i32;
            }
        }
        if self.timer_ctrl & 2 != 0 {
            self.timer_b_sub += 1;
            if self.timer_b_sub == 16 {
                self.timer_b_sub = 0;
                self.timer_b_cnt -= 1;
                if self.timer_b_cnt <= 0 {
                    if self.timer_ctrl & 8 != 0 {
                        self.status |= 2;
                    }
                    self.timer_b_cnt += 256 - self.timer_b as i32;
                }
            }
        }
    }

    /// Produces one output sample (left, right) and advances the chip:
    /// LFO, operators, envelopes (every 3 samples), timers.
    pub fn sample(&mut self) -> (i32, i32) {
        let t = tables();
        if self.lfo_on {
            self.lfo_cnt += 1;
            if self.lfo_cnt >= self.lfo_step_samples {
                self.lfo_cnt = 0;
                self.lfo_step = (self.lfo_step + 1) & 127;
            }
        }
        let (lfo_am, lfo_pm) = if self.lfo_on {
            let s = self.lfo_step;
            (if s < 64 { s * 2 } else { 126 - (s & 63) * 2 }, s >> 2)
        } else {
            (0, 0)
        };

        let (mut l, mut r) = (0i32, 0i32);
        for c in 0..6 {
            self.update_phase_incr(c);
            let out = if c == 5 && self.dac_on { self.dac_out } else { self.channel(t, c, lfo_am) };
            let out = out.clamp(-8192, 8191);
            if self.ch[c].pan_l {
                l += out;
            }
            if self.ch[c].pan_r {
                r += out;
            }
            self.advance_phase(t, c, lfo_pm);
        }
        self.eg_timer += 1;
        if self.eg_timer >= 3 {
            self.eg_timer = 0;
            self.eg_cnt = self.eg_cnt.wrapping_add(1);
            if self.eg_cnt == 4096 {
                self.eg_cnt = 1;
            }
            self.advance_eg();
        }
        self.tick_timers();
        (l, r)
    }

    /// One channel's output (fm.c chan_calc with its connection table).
    fn channel(&mut self, t: &Tables, c: usize, lfo_am: u32) -> i32 {
        // value slots: 0 m2, 1 c1, 2 c2, 3 mem, 4 out
        const M2: usize = 0;
        const C1: usize = 1;
        const C2: usize = 2;
        const MEM: usize = 3;
        const OUT: usize = 4;
        let ch = &mut self.ch[c];
        // (op1 dest, op3 dest, op2 dest, mem restore target); op4 -> OUT
        let (d1, d3, d2, memc) = match ch.algo {
            0 => (Some(C1), C2, MEM, M2),
            1 => (Some(MEM), C2, MEM, M2),
            2 => (Some(C2), C2, MEM, M2),
            3 => (Some(C1), C2, MEM, C2),
            4 => (Some(C1), C2, OUT, MEM),
            5 => (None, OUT, OUT, M2),
            6 => (Some(C1), OUT, OUT, MEM),
            _ => (Some(OUT), OUT, OUT, MEM),
        };
        let mut v = [0i32; 5];
        v[memc] = ch.mem_value;
        let am = lfo_am >> ch.ams;
        let env = |s: &Slot| s.vol_out + (am & s.am_mask);
        // operator 1 (feedback)
        let e1 = env(&ch.slot[0]);
        let fb_in = ch.op1_out[0] + ch.op1_out[1];
        ch.op1_out[0] = ch.op1_out[1];
        match d1 {
            None => {
                v[MEM] = ch.op1_out[0];
                v[C1] = ch.op1_out[0];
                v[C2] = ch.op1_out[0];
            }
            Some(d) => v[d] += ch.op1_out[0],
        }
        ch.op1_out[1] = 0;
        if e1 < ENV_QUIET {
            let pm = if ch.fb != 0 { fb_in << (ch.fb + 6) } else { 0 };
            ch.op1_out[1] = Self::op1(t, ch.slot[0].phase, e1, pm);
        }
        // operator 3 (slot 1), input m2
        let e3 = env(&ch.slot[1]);
        if e3 < ENV_QUIET {
            v[d3] += Self::op(t, ch.slot[1].phase, e3, v[M2]);
        }
        // operator 2 (slot 2), input c1
        let e2 = env(&ch.slot[2]);
        if e2 < ENV_QUIET {
            v[d2] += Self::op(t, ch.slot[2].phase, e2, v[C1]);
        }
        // operator 4 (slot 3), input c2
        let e4 = env(&ch.slot[3]);
        if e4 < ENV_QUIET {
            v[OUT] += Self::op(t, ch.slot[3].phase, e4, v[C2]);
        }
        ch.mem_value = v[MEM];
        v[OUT]
    }

    fn advance_phase(&mut self, t: &Tables, c: usize, lfo_pm: u32) {
        let ch3_special = c == 2 && self.ch3_mode != 0;
        let ch = &mut self.ch[c];
        if ch.pms != 0 && self.lfo_on && !ch3_special {
            let bf = ch.block_fnum;
            let off = t.lfo_pm[(((bf & 0x7F0) >> 4) * 256 + ch.pms + lfo_pm) as usize];
            if off != 0 {
                let bf = (bf as i32 * 2 + off) as u32;
                let blk = (bf & 0x7000) >> 12;
                let fnum = bf & 0xFFF;
                let kc = ((blk << 2) as u8) | FKTABLE[(fnum >> 8) as usize & 15];
                let fc = (fnum << 11) >> (7 - blk.min(7));
                for sl in ch.slot.iter_mut() {
                    let dt = DT_TAB[(sl.dt & 3) as usize * 32 + kc as usize] as i32 * 64;
                    let dt = if sl.dt & 4 != 0 { -dt } else { dt };
                    let mut f = fc as i32 + dt;
                    if f < 0 {
                        f += 0x20000 << 6;
                    }
                    sl.phase = sl.phase.wrapping_add(((f as u32).wrapping_mul(sl.mul)) >> 1);
                }
                return;
            }
        }
        for sl in ch.slot.iter_mut() {
            sl.phase = sl.phase.wrapping_add(sl.incr as u32);
        }
    }
}
