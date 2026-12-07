//! Playing the translated game headless to a chosen frame with scripted
//! input (the native frontend's script syntax), for tools and tests.

use coi_recomp::rt::{Event, M};
use std::cell::Cell;
use std::rc::Rc;

/// "FIRST+COUNT:BTN+BTN,..." to (first frame, count, JoyHeld bits).
pub fn parse_script(s: &str) -> Vec<(u64, u64, u8)> {
    s.split(',')
        .filter(|x| !x.is_empty())
        .map(|item| {
            let (when, keys) = item.split_once(':').expect("FIRST+COUNT:BUTTONS");
            let (f, n) = when.split_once('+').expect("FIRST+COUNT");
            let b = keys.split('+').fold(0u8, |b, k| {
                b | match k {
                    "UP" => 1,
                    "DOWN" => 2,
                    "LEFT" => 4,
                    "RIGHT" => 8,
                    "B" => 16,
                    "C" => 32,
                    "A" => 64,
                    "START" => 128,
                    _ => panic!("unknown button {k}"),
                }
            });
            (f.parse().unwrap(), n.parse().unwrap(), b)
        })
        .collect()
}

/// From power-on into the first forest round and 400 frames of walking
/// right (as tools/trace_analyser/native_vs_reference.py).
pub const FOREST_SCRIPT: &str =
    "1000+10:START,1200+10:START,1400+10:START,1600+10:START,1800+10:START,2000+10:START,2200+10:START,2600+1400:RIGHT";

struct Stop;

/// Runs from power-on and returns the machine at the end of the logic of
/// frame `frame` (its WaitVBlank), the picture's VDP state complete.
pub fn play_to(rom: Vec<u8>, frame: u64, script: &[(u64, u64, u8)]) -> M {
    let mut m = coi_recomp::machine(rom);
    m.native_player = true;
    let fr = Rc::new(Cell::new(0u64));
    let f2 = fr.clone();
    let script = script.to_vec();
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameEnd => f2.set(m.frames),
        Event::VBlank => {
            let f = f2.get();
            m.pad = script.iter().filter(|(s, n, _)| f >= *s && f < s + n).fold(0, |a, s| a | s.2);
        }
        Event::FrameLogicDone => {
            if f2.get() + 1 >= frame {
                std::panic::resume_unwind(Box::new(Stop));
            }
        }
    }));
    let pc = m.reset();
    if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc))) {
        if !p.is::<Stop>() {
            std::panic::resume_unwind(p);
        }
    }
    m.hook = None;
    m
}

/// What changed on screen data over a span of frames of one stage.
#[derive(Default, Clone)]
pub struct Changes {
    /// VRAM tile indices (0-2047) whose pattern changed at least once.
    pub tiles: std::collections::BTreeSet<u16>,
    /// CRAM entries that changed at least once.
    pub colours: std::collections::BTreeSet<usize>,
    pub frames_watched: u64,
}

/// Plays to `from`, then watches every frame up to `to` (while the stage
/// and an in-level game state last) and returns what changed from one
/// frame to the next. Every frame is compared, so an animation whose
/// period divides the span is still seen.
pub fn watch(rom: Vec<u8>, from: u64, to: u64, script: &[(u64, u64, u8)]) -> Changes {
    use std::cell::RefCell;
    type Prev = Option<(Box<[u8; 0x10000]>, [u16; 64], u16)>;
    let state: Rc<RefCell<(Changes, Prev)>> = Rc::new(RefCell::new((Changes::default(), None)));
    let mut m = coi_recomp::machine(rom);
    m.native_player = true;
    let fr = Rc::new(Cell::new(0u64));
    let f2 = fr.clone();
    let st = state.clone();
    let script = script.to_vec();
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameEnd => f2.set(m.frames),
        Event::VBlank => {
            let f = f2.get();
            m.pad = script.iter().filter(|(s, n, _)| f >= *s && f < s + n).fold(0, |a, s| a | s.2);
        }
        Event::FrameLogicDone => {
            let f = f2.get() + 1;
            if f < from {
                return;
            }
            let mut s = st.borrow_mut();
            let stage = m.ram.u16(0xFF42);
            let in_level = matches!(m.ram.u16(0xF300), 0x0C | 0x0E);
            if let Some((vram, cram, st0)) = &s.1 {
                if *st0 != stage || !in_level {
                    std::panic::resume_unwind(Box::new(Stop));
                }
                let changed: Vec<u16> = (0..2048u16).filter(|&t| vram[t as usize * 32..][..32] != m.vdp.vram[t as usize * 32..][..32]).collect();
                let colours: Vec<usize> = (0..64).filter(|&i| cram[i] != m.vdp.cram[i]).collect();
                s.0.tiles.extend(changed);
                s.0.colours.extend(colours);
                s.0.frames_watched += 1;
            }
            s.1 = Some((m.vdp.vram.clone(), m.vdp.cram, stage));
            if f >= to {
                std::panic::resume_unwind(Box::new(Stop));
            }
        }
    }));
    let pc = m.reset();
    if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc))) {
        if !p.is::<Stop>() {
            std::panic::resume_unwind(p);
        }
    }
    m.hook = None;
    let c = state.borrow().0.clone();
    c
}

/// Plays from power-on, calling `step(machine, frame)` at the end of each
/// frame's logic (WaitVBlank). `step` may write RAM (as the shift test's
/// drivers do on the reference core) and returns the buttons for the next
/// frame (JoyHeld bits), or None to stop.
pub fn drive(rom: Vec<u8>, mut step: impl FnMut(&mut M, u64) -> Option<u8> + 'static) -> M {
    let mut m = coi_recomp::machine(rom);
    m.native_player = true;
    let fr = Rc::new(Cell::new(0u64));
    let pad = Rc::new(Cell::new(0u8));
    let (f2, p2) = (fr.clone(), pad.clone());
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameEnd => f2.set(m.frames),
        Event::VBlank => m.pad = p2.get(),
        Event::FrameLogicDone => match step(m, f2.get() + 1) {
            Some(p) => p2.set(p),
            None => std::panic::resume_unwind(Box::new(Stop)),
        },
    }));
    let pc = m.reset();
    if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc))) {
        if !p.is::<Stop>() {
            std::panic::resume_unwind(p);
        }
    }
    m.hook = None;
    m
}

/// Plays forest stage 0-0 from power-on with pad input only (no RAM
/// writes): the title is passed with FOREST_SCRIPT's presses, then the
/// player runs right, jumps every second and when stuck, and holds DOWN
/// while falling (the bounce that defeats enemies). Deterministic.
pub struct StageBot {
    pub in_level_at: Option<u64>,
    last_x: i32,
    still: u32,
    jump_at: u64,
    pub max_x: i32,
}

impl StageBot {
    pub fn new() -> StageBot {
        StageBot { in_level_at: None, last_x: 0, still: 0, jump_at: 0, max_x: 0 }
    }

    pub fn step(&mut self, m: &M, f: u64) -> u8 {
        const DOWN: u8 = 2;
        const RIGHT: u8 = 8;
        const C: u8 = 32;
        let gs = m.ram.u16(0xF300);
        if self.in_level_at.is_none() {
            if gs == 0x0E {
                self.in_level_at = Some(f);
            } else {
                return parse_script(FOREST_SCRIPT).iter().filter(|(s, n, _)| f >= *s && f < s + n).fold(0, |a, s| a | s.2);
            }
        }
        if gs != 0x0E {
            return 0;
        }
        let x = m.ram.u16(0xDC10) as i16 as i32;
        self.max_x = self.max_x.max(x);
        if x == self.last_x {
            self.still += 1;
        } else {
            self.still = 0;
        }
        self.last_x = x;
        let since = f - self.jump_at;
        if since >= 60 || self.still > 20 && since > 30 {
            self.jump_at = f;
        }
        let since = f - self.jump_at;
        let vy = m.ram.u16(0xDC1C) as i16;
        let mut keys = RIGHT;
        if since < 14 {
            keys |= C;
        } else if vy > 0 {
            keys |= DOWN;
        }
        keys
    }
}
