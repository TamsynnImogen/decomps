//! SN76489-compatible PSG as built into the Mega Drive VDP: three square
//! wave channels and a noise channel (16-bit LFSR, taps 0 and 3), 4-bit
//! attenuation in 2 dB steps, clocked at master/15 with a /16 divider.

pub struct Psg {
    tone: [u16; 3],
    vol: [u8; 4],
    noise: u8,
    latch: usize,
    latch_vol: bool,
    counter: [u16; 4],
    out: [bool; 4],
    lfsr: u16,
}

impl Default for Psg {
    fn default() -> Self {
        Psg { tone: [0; 3], vol: [15; 4], noise: 0, latch: 0, latch_vol: false, counter: [0; 4], out: [true; 4], lfsr: 0x8000 }
    }
}

/// Amplitude per attenuation step (2 dB). Full scale 2,000 per channel is
/// a chosen mixing level, not a measured one (the FM/PSG balance is checked
/// against the reference core's output only as a whole).
fn level(v: u8) -> i32 {
    if v >= 15 {
        return 0;
    }
    (2000.0 * 10f64.powf(-(v as f64) * 2.0 / 20.0)) as i32
}

impl Psg {
    pub fn write(&mut self, v: u8) {
        if v & 0x80 != 0 {
            self.latch = ((v >> 5) & 3) as usize;
            self.latch_vol = v & 0x10 != 0;
            if self.latch_vol {
                self.vol[self.latch] = v & 15;
            } else if self.latch == 3 {
                self.noise = v & 7;
                self.lfsr = 0x8000;
            } else {
                self.tone[self.latch] = (self.tone[self.latch] & 0x3F0) | (v as u16 & 15);
            }
        } else if self.latch_vol {
            self.vol[self.latch] = v & 15;
        } else if self.latch == 3 {
            self.noise = v & 7;
            self.lfsr = 0x8000;
        } else {
            self.tone[self.latch] = (self.tone[self.latch] & 15) | ((v as u16 & 0x3F) << 4);
        }
    }

    /// One tick of the /16 clock; returns the mixed output.
    pub fn tick(&mut self) -> i32 {
        for c in 0..3 {
            if self.counter[c] > 0 {
                self.counter[c] -= 1;
            }
            if self.counter[c] == 0 {
                self.counter[c] = self.tone[c].max(1);
                // a period of 0 or 1 holds the output high
                self.out[c] = if self.tone[c] <= 1 { true } else { !self.out[c] };
            }
        }
        if self.counter[3] > 0 {
            self.counter[3] -= 1;
        }
        if self.counter[3] == 0 {
            self.counter[3] = match self.noise & 3 {
                0 => 0x10,
                1 => 0x20,
                2 => 0x40,
                _ => self.tone[2].max(1),
            };
            self.out[3] = !self.out[3];
            if self.out[3] {
                // shift on the rising edge
                let fb = if self.noise & 4 != 0 { (self.lfsr & 1) ^ ((self.lfsr >> 3) & 1) } else { self.lfsr & 1 };
                self.lfsr = (self.lfsr >> 1) | (fb << 15);
            }
        }
        let mut s = 0;
        for c in 0..3 {
            if self.out[c] {
                s += level(self.vol[c]);
            }
        }
        if self.lfsr & 1 != 0 {
            s += level(self.vol[3]);
        }
        s
    }
}
