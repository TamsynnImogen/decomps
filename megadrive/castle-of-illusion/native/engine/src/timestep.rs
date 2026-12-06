//! Deterministic fixed-step scheduling.
//!
//! The simulation advances in whole console frames; the renderer runs at
//! whatever rate the display allows and interpolates between the last two
//! simulated states. Timing is integer-exact: elapsed host time in
//! nanoseconds is converted to frames with 128-bit arithmetic, so no
//! floating-point drift can change how many frames run.
//!
//! Frame rates are derived from the Mega Drive master clock and the number
//! of master clocks per frame (hardware facts, not game findings):
//!   NTSC: 53_693_175 Hz / (262 lines * 3420) = ~59.9227 Hz
//!   PAL:  53_203_424 Hz / (313 lines * 3420) = ~49.7015 Hz

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRate {
    /// Master clock in Hz.
    pub master_hz: u64,
    /// Master clocks per frame.
    pub clocks_per_frame: u64,
}

impl FrameRate {
    pub const NTSC: FrameRate = FrameRate { master_hz: 53_693_175, clocks_per_frame: 262 * 3420 };
    pub const PAL: FrameRate = FrameRate { master_hz: 53_203_424, clocks_per_frame: 313 * 3420 };
    /// Exactly 60 Hz, for users who prefer it to the console's rate.
    pub const EXACT_60: FrameRate = FrameRate { master_hz: 60, clocks_per_frame: 1 };

    pub fn hz(self) -> f64 {
        self.master_hz as f64 / self.clocks_per_frame as f64
    }

    /// Whole frames contained in `ns` nanoseconds.
    fn frames_in(self, ns: u128) -> u128 {
        ns * self.master_hz as u128 / (self.clocks_per_frame as u128 * 1_000_000_000)
    }

    /// Nanoseconds (rounded down) at which frame `n` begins.
    fn frame_start_ns(self, n: u128) -> u128 {
        n * self.clocks_per_frame as u128 * 1_000_000_000 / self.master_hz as u128
    }
}

/// Converts a monotonically increasing host clock into simulation frames.
#[derive(Clone, Debug)]
pub struct FixedTimestep {
    rate: FrameRate,
    elapsed_ns: u128,
    frames_run: u128,
    /// Upper bound on frames per update, so a stall (debugger, suspend)
    /// does not trigger a long catch-up burst. Skipped time is dropped.
    pub max_catch_up: u32,
}

impl FixedTimestep {
    pub fn new(rate: FrameRate) -> Self {
        FixedTimestep { rate, elapsed_ns: 0, frames_run: 0, max_catch_up: 8 }
    }

    pub fn rate(&self) -> FrameRate {
        self.rate
    }

    pub fn frames_run(&self) -> u64 {
        self.frames_run as u64
    }

    /// Add host time; returns how many simulation frames to run now.
    pub fn advance(&mut self, delta_ns: u64) -> u32 {
        self.elapsed_ns += delta_ns as u128;
        let due = self.rate.frames_in(self.elapsed_ns);
        let mut n = due.saturating_sub(self.frames_run);
        if n > self.max_catch_up as u128 {
            // Drop the excess: rebase elapsed time so later frames keep
            // their normal spacing.
            n = self.max_catch_up as u128;
            let keep_frames = self.frames_run + n;
            let frac = self.elapsed_ns - self.rate.frame_start_ns(due);
            self.elapsed_ns = self.rate.frame_start_ns(keep_frames) + frac;
        }
        self.frames_run += n;
        n as u32
    }

    /// Fraction of the way from the last simulated frame to the next one,
    /// in [0, 1). Rendering only.
    pub fn alpha(&self) -> f32 {
        let start = self.rate.frame_start_ns(self.frames_run);
        let next = self.rate.frame_start_ns(self.frames_run + 1);
        if self.elapsed_ns <= start {
            return 0.0;
        }
        ((self.elapsed_ns - start) as f64 / (next - start) as f64).min(0.999_999) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_rate() {
        assert!((FrameRate::NTSC.hz() - 59.9227).abs() < 1e-3);
        assert!((FrameRate::PAL.hz() - 49.7015).abs() < 1e-3);
    }

    #[test]
    fn one_second_is_whole_frames_without_drift() {
        let mut t = FixedTimestep::new(FrameRate::NTSC);
        t.max_catch_up = u32::MAX;
        let mut total = 0u64;
        // 3600 irregular steps summing to exactly 60 s.
        for i in 0..3600u64 {
            let d = if i % 2 == 0 { 16_000_000 } else { 17_333_334 };
            total += t.advance(d) as u64;
        }
        let elapsed_ns: u128 = 1800 * 16_000_000 + 1800 * 17_333_334;
        let expected = FrameRate::NTSC.frames_in(elapsed_ns) as u64;
        assert_eq!(total, expected);
        assert_eq!(t.frames_run(), expected);
    }

    #[test]
    fn catch_up_is_bounded() {
        let mut t = FixedTimestep::new(FrameRate::EXACT_60);
        assert_eq!(t.advance(10_000_000_000), 8);
        // Afterwards it continues at the normal pace.
        assert_eq!(t.advance(1_000_000_000 / 60 + 1), 1);
    }

    #[test]
    fn alpha_in_range() {
        let mut t = FixedTimestep::new(FrameRate::EXACT_60);
        t.advance(1_000_000_000 / 60 + 1_000_000_000 / 120);
        let a = t.alpha();
        assert!(a > 0.45 && a < 0.55, "{a}");
    }
}
