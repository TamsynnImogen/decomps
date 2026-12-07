//! Replaying a recording of the original (snapshot.rs) on the translated
//! code: start from its first snapshot, feed the recorded pad input, and
//! compare every frame's state at WaitVBlank with the original's.

use crate::rt::Event;
use crate::snapshot::{self, Recording};
use std::cell::RefCell;
use std::rc::Rc;

pub struct Outcome {
    /// Snapshots after the first that matched, in order.
    pub matched: usize,
    /// Snapshots that were compared (stops at the first difference).
    pub compared: usize,
    /// Snapshots in the recording after the first.
    pub total: usize,
    /// The first difference: (snapshot index, libretro frame, lines).
    pub first_diff: Option<(usize, i32, Vec<String>)>,
    /// A panic in the translated code or runtime (untranslated path).
    pub error: Option<String>,
    /// Matched frames whose timing-only RAM differed (snapshot::timing_only).
    pub timing_only_frames: usize,
}

struct Stop;

/// Runs the recording; `from` picks the snapshot to start at, `max` limits
/// the number of frames compared. Pokes (RAM writes a scenario's driver
/// made between frames) are applied at the frame end before the frame they
/// preceded; they land at a different point in the frame than in the
/// original, which a recording with pokes may show as a difference.
pub fn replay(rom: &[u8], rec: &Recording, from: usize, max: Option<usize>, native_player: bool) -> Outcome {
    replay_with(rom, rec, from, max, native_player, true)
}

/// `replay`; with `regs` false the CPU registers are not compared (a
/// hand-translated routine does not reproduce the registers it leaves).
pub fn replay_with(rom: &[u8], rec: &Recording, from: usize, max: Option<usize>, native_player: bool, regs: bool) -> Outcome {
    replay_full(rom, rec, from, max, native_player, regs, false)
}

/// `replay_with`; with `power_on` the machine starts from reset instead of
/// the first snapshot (for recordings that start at power-on), and the
/// first snapshot is compared too.
pub fn replay_full(
    rom: &[u8],
    rec: &Recording,
    from: usize,
    max: Option<usize>,
    native_player: bool,
    regs: bool,
    power_on: bool,
) -> Outcome {
    let after_first = rec.snapshots.len().saturating_sub(from + 1);
    let n = max.map_or(after_first, |m| m.min(after_first));
    // from power-on the first snapshot is compared as well
    let total = after_first + usize::from(power_on);
    let state = Rc::new(RefCell::new(Outcome { matched: 0, compared: 0, total, first_diff: None, error: None, timing_only_frames: 0 }));
    let mut m = crate::machine(rom.to_vec());
    m.native_player = native_player;
    if !power_on {
        snapshot::load(&mut m, &rec.snapshots[from]);
    }
    let st = state.clone();
    let snaps: Vec<(i32, &[u8])> = rec.snapshots.iter().map(|s| (s.frame, &s.data[..])).collect();
    // the hook needs 'static data: copy what it uses
    let snaps: Vec<(i32, Vec<u8>)> = snaps[from..=from + n].iter().map(|(f, d)| (*f, d.to_vec())).collect();
    let pads = rec.pads.clone();
    let pokes = rec.pokes.clone();
    let mut k = 0usize; // index of the last snapshot reached
    let mut first = !power_on;
    let mut k_start_done = power_on;
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameLogicDone => {
            if first {
                first = false;
                return;
            }
            if k_start_done {
                k_start_done = false;
            } else {
                k += 1;
            }
            let got = snapshot::capture(m);
            let d = snapshot::diff_with(&got, &snaps[k].1, 12, regs);
            let mut s = st.borrow_mut();
            s.compared += 1;
            if d.is_empty() {
                s.matched += 1;
                if snapshot::timing_diff(&got, &snaps[k].1) > 0 {
                    s.timing_only_frames += 1;
                }
            } else {
                s.first_diff = Some((from + k, snaps[k].0, d));
                drop(s);
                std::panic::resume_unwind(Box::new(Stop));
            }
            drop(s);
            if k == n {
                std::panic::resume_unwind(Box::new(Stop));
            }
        }
        Event::VBlank => {
            // In the reference core a libretro frame's VBlank comes before
            // that frame's WaitVBlank: the VBlank after snapshot k belongs
            // to the next libretro frame and reads its input.
            let f = snaps[k].0.max(0) as usize;
            m.pad = pads.get(f + 1).copied().unwrap_or(0);
            for (pf, a, b) in &pokes {
                if *pf as usize == f + 1 {
                    for (i, v) in b.iter().enumerate() {
                        m.ram.set_u8(a.wrapping_add(i as u16), *v);
                    }
                }
            }
        }
        Event::FrameEnd => {}
    }));
    if n > 0 {
        let pc = if power_on { m.reset() } else { 0x0095B8 };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc)));
        if let Err(p) = r {
            if !p.is::<Stop>() {
                let msg = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_else(|| "panic".into());
                state.borrow_mut().error = Some(msg);
            }
        }
    }
    drop(m);
    Rc::try_unwrap(state).ok().expect("hook dropped").into_inner()
}
