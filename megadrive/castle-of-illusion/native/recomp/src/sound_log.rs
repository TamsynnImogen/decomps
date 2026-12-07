//! Sound-chip write logs: the original's (NAME.sound, written by
//! tools/trace_analyser/frame_snapshots.py) and the native machine's.

use crate::rt::Event;
use crate::snapshot::Recording;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// (libretro frame, port $100|YM port or $200 PSG, master clock, value)
pub type Write = (i32, u16, u32, u8);

pub fn load(path: &Path) -> Result<Vec<Write>, String> {
    let d = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if d.len() < 4 || &d[..4] != b"COIW" {
        return Err(format!("{}: not a sound log", path.display()));
    }
    Ok(d[4..]
        .chunks_exact(11)
        .map(|c| {
            (
                i32::from_be_bytes([c[0], c[1], c[2], c[3]]),
                u16::from_be_bytes([c[4], c[5]]),
                u32::from_be_bytes([c[6], c[7], c[8], c[9]]),
                c[10],
            )
        })
        .collect())
}

/// Runs `rec` from power-on with sound for `n` frames after the first
/// snapshot (pad input as in replay.rs) and returns the sound-chip writes
/// as (frame number, port, value).
pub fn run_power_on(rom: &[u8], rec: &Recording, n: usize) -> Vec<(u64, u16, u8)> {
    struct Stop;
    let mut m = crate::machine(rom.to_vec());
    let mut s = coi_sound::Sound::new(rom.to_vec());
    s.chips.log = true;
    m.sound = Some(Box::new(s));
    let frames: Vec<i32> = rec.snapshots.iter().map(|s| s.frame).collect();
    let pads = rec.pads.clone();
    let log = Rc::new(RefCell::new(Vec::new()));
    let lg = log.clone();
    let mut k = 0usize;
    let mut started = false;
    let mut last = (0u64, 0u64);
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameLogicDone => {
            if started {
                k += 1;
                if std::env::var_os("COI_DEBUG_BOOT").is_some() && frames[k] - frames[k - 1] > 1 {
                    eprintln!(
                        "load before frame {}: original {} frames; native {} frames, {} steps since the last",
                        frames[k],
                        frames[k] - frames[k - 1],
                        m.frames - last.1,
                        m.steps - last.0
                    );
                }
            }
            last = (m.steps, m.frames);
            started = true;
            if k >= n {
                std::panic::resume_unwind(Box::new(Stop));
            }
        }
        Event::VBlank => {
            let f = frames[k].max(0) as usize;
            m.pad = pads.get(f + 1).copied().unwrap_or(0);
        }
        Event::FrameEnd => {
            // the sound system has run to this frame's end (rt.rs)
            if let Some(s) = m.sound.as_mut() {
                let f = m.frames;
                lg.borrow_mut().extend(s.chips.writes.drain(..).map(|(_, p, v)| (f, p, v)));
            }
        }
    }));
    let pc = m.reset();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc)));
    if let Err(p) = r {
        if !p.is::<Stop>() {
            std::panic::resume_unwind(p);
        }
    }
    drop(m);
    Rc::try_unwrap(log).ok().unwrap().into_inner()
}

/// Register-level writes: (frame, chip, register, value) with the YM2612
/// address latch folded in (chip 0/1 = YM2612 part I/II, $200 = PSG), timer
/// registers $24-$27 left out (the driver re-arms its two timers from paths
/// whose interleaving depends on sub-frame timing).
pub fn registers(w: impl Iterator<Item = (i64, u16, u8)>) -> Vec<(i64, u16, u8, u8)> {
    let mut latch = [0u8; 2];
    let mut out = Vec::new();
    for (t, p, v) in w {
        if p == 0x200 {
            out.push((t, 0x200, 0, v));
        } else if p & 1 == 0 {
            latch[((p >> 1) & 1) as usize] = v;
        } else {
            let part = ((p >> 1) & 1) as usize;
            let r = latch[part];
            if part == 0 && (0x24..=0x27).contains(&r) {
                continue;
            }
            out.push((t, part as u16, r, v));
        }
    }
    out
}

/// How well two write streams agree.
#[derive(Debug, Default)]
pub struct Agreement {
    /// Writes matched in order.
    pub matched: usize,
    /// Writes only in the native stream / only in the original.
    pub native_only: usize,
    pub original_only: usize,
    /// Frame difference of matched writes (native - original), after the
    /// constant offset of the first match: (min, max).
    pub drift: (i64, i64),
}

/// Aligns two streams in order: a greedy diff that, at a difference, takes
/// the nearest resynchronisation (fewest skipped writes on both sides)
/// within `WINDOW` writes.
pub fn agree(a: &[(i64, u16, u8, u8)], b: &[(i64, u16, u8, u8)]) -> Agreement {
    const WINDOW: usize = 64;
    let key = |w: &(i64, u16, u8, u8)| (w.1, w.2, w.3);
    let mut r = Agreement { drift: (i64::MAX, i64::MIN), ..Default::default() };
    let (mut i, mut j) = (0, 0);
    let mut offset = None;
    while i < a.len() && j < b.len() {
        if key(&a[i]) == key(&b[j]) {
            let d = a[i].0 - b[j].0;
            let off = *offset.get_or_insert(d);
            r.drift = (r.drift.0.min(d - off), r.drift.1.max(d - off));
            r.matched += 1;
            i += 1;
            j += 1;
            continue;
        }
        // smallest (skip_a + skip_b) that resynchronises on 4 equal writes
        let mut best = None;
        'search: for total in 1..=2 * WINDOW {
            for sa in 0..=total.min(WINDOW) {
                let sb = total - sa;
                if sb > WINDOW {
                    continue;
                }
                let ok = (0..4).all(|k| match (a.get(i + sa + k), b.get(j + sb + k)) {
                    (Some(x), Some(y)) => key(x) == key(y),
                    (None, None) => true,
                    _ => false,
                });
                if ok {
                    best = Some((sa, sb));
                    break 'search;
                }
            }
        }
        let (sa, sb) = best.unwrap_or((1, 1));
        r.native_only += sa;
        r.original_only += sb;
        i += sa;
        j += sb;
    }
    r.native_only += a.len() - i.min(a.len());
    r.original_only += b.len() - j.min(b.len());
    if r.matched == 0 {
        r.drift = (0, 0);
    }
    r
}
