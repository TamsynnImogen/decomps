//! The game: the translated original (coi-recomp) driven frame by frame.
//!
//! The game's code owns the loop (its main loop never returns); the
//! machine calls back at the end of each frame's logic, where the picture
//! is drawn (with line interrupts); at each VBlank, where the pad is read
//! and the picture shown; and at each frame's end (loads included), where
//! the sound is queued and the frame paced to the console's rate.

use coi_engine::input::Buttons;
use coi_engine::timestep::FrameRate;
use coi_platform::{Audio, Platform, Scaling, Video};
use coi_recomp::render::{self, H, MAX_W};
use coi_recomp::rt::Event;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Options {
    pub scale: usize,
    pub headless: bool,
    pub frames: Option<u64>,
    pub screenshot: Option<PathBuf>,
    pub hold: Buttons,
    /// Scripted input: (first frame, count, buttons), added to the pad.
    pub script: Vec<(u64, u64, Buttons)>,
    /// Screenshots at these frames: (frame, path).
    pub shots: Vec<(u64, PathBuf)>,
    /// Generated PlayerHandler instead of the hand-translated player.
    pub generated_player: bool,
    /// No sound device (the sound system still runs: the game reads Z80 RAM).
    pub mute: bool,
    /// Also write the sound to this WAV file.
    pub wav: Option<PathBuf>,
}

struct Quit;

pub fn play(rom: Vec<u8>, o: Options) -> Result<(), String> {
    if !coi_recomp::HAVE_TRANSLATION {
        return Err("this build has no translated game code: run `make recomp` with your ROM, then rebuild".into());
    }
    let mut platform = Platform::init().map_err(|e| e.to_string())?;
    let mut video = Video::open(&platform, "Castle of Illusion (native)", MAX_W, H, o.scale, Scaling::Integer)
        .map_err(|e| e.to_string())?;
    let mut m = coi_recomp::machine(rom.clone());
    m.native_player = !o.generated_player;
    m.sound = Some(Box::new(coi_sound::Sound::new(rom)));
    let rate = coi_sound::YM_RATE.round() as u32;
    // headless runs are faster than real time: no device then
    let mut audio = if o.mute || o.headless {
        None
    } else {
        match Audio::open(&platform, rate) {
            Ok(a) => Some(a),
            Err(e) => {
                eprintln!("no sound: {e}");
                None
            }
        }
    };
    let mut wav = o.wav.as_ref().map(|_| Vec::<i16>::new());
    let wav_path = o.wav.clone();
    let mut fb = vec![0u32; MAX_W * H];
    let mut shown = vec![0u32; MAX_W * H];
    let period = Duration::from_secs_f64(1.0 / FrameRate::NTSC.hz());
    let start = Instant::now();
    let mut frame: u64 = 0;
    let shot = o.screenshot.clone();
    let result = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
    let res = result.clone();
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameLogicDone => {
            render::render_frame(m, &mut fb, 0x0095B8);
            shown.copy_from_slice(&fb);
        }
        Event::VBlank => {
            let mut b = platform.poll().union(o.hold);
            for &(first, n, btn) in &o.script {
                if frame >= first && frame < first + n {
                    b = b.union(btn);
                }
            }
            m.pad = (b.0 & 0xFF) as u8;
            if let Err(e) = video.present(&shown) {
                *res.borrow_mut() = Some(e.to_string());
                std::panic::resume_unwind(Box::new(Quit));
            }
        }
        Event::FrameEnd => {
            // frames of time (loads included), as the console counts them
            frame = m.frames;
            if let Some(s) = m.sound.as_mut() {
                let samples = std::mem::take(&mut s.chips.samples);
                if let Some(a) = audio.as_mut() {
                    // keep at most ~1/5 s queued: drop rather than lag
                    if a.queued_frames() < rate as usize / 5 {
                        let _ = a.push(&samples);
                    }
                }
                if let Some(w) = wav.as_mut() {
                    w.extend_from_slice(&samples);
                }
            }
            for (f, p) in &o.shots {
                if *f == frame {
                    if let Err(e) = write_ppm(p, &shown) {
                        *res.borrow_mut() = Some(e.to_string());
                    }
                }
            }
            if !o.headless {
                let due = start + period * frame as u32;
                let now = Instant::now();
                if due > now {
                    std::thread::sleep(due - now);
                }
            }
            if platform.quit_requested() || o.frames.is_some_and(|n| frame >= n) {
                if let (Some(p), Some(w)) = (&wav_path, &wav) {
                    if let Err(e) = write_wav(p, rate, w) {
                        *res.borrow_mut() = Some(e.to_string());
                    }
                }
                if let Some(p) = &shot {
                    if let Err(e) = write_ppm(p, &shown) {
                        *res.borrow_mut() = Some(e.to_string());
                    }
                }
                std::panic::resume_unwind(Box::new(Quit));
            }
        }
    }));
    let pc = m.reset();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc)));
    drop(m); // closes the window (the hook owns it)
    match r {
        Err(p) if p.is::<Quit>() => {}
        Err(p) => {
            let msg = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "panic".into());
            return Err(format!("the translated game stopped: {msg}"));
        }
        Ok(()) => unreachable!("the game loop does not return"),
    }
    let err = result.borrow_mut().take();
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn write_ppm(path: &PathBuf, fb: &[u32]) -> std::io::Result<()> {
    let mut out = format!("P6\n{MAX_W} {H}\n255\n").into_bytes();
    for p in fb {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    std::fs::write(path, out)
}

/// Parses "FRAME+COUNT:BUTTONS,..." (buttons joined by '+': UP DOWN LEFT
/// RIGHT A B C START), e.g. "400+3:START,700+120:RIGHT+C".
pub fn parse_script(s: &str) -> Result<Vec<(u64, u64, Buttons)>, String> {
    let mut out = Vec::new();
    for item in s.split(',').filter(|x| !x.is_empty()) {
        let (when, keys) = item.split_once(':').ok_or(format!("bad script item {item}"))?;
        let (f, n) = when.split_once('+').ok_or(format!("bad script item {item}"))?;
        let mut b = Buttons::NONE;
        for k in keys.split('+') {
            b = b.union(match k {
                "UP" => Buttons::UP,
                "DOWN" => Buttons::DOWN,
                "LEFT" => Buttons::LEFT,
                "RIGHT" => Buttons::RIGHT,
                "A" => Buttons::A,
                "B" => Buttons::B,
                "C" => Buttons::C,
                "START" => Buttons::START,
                _ => return Err(format!("unknown button {k}")),
            });
        }
        out.push((f.parse().map_err(|e| format!("{item}: {e}"))?, n.parse().map_err(|e| format!("{item}: {e}"))?, b));
    }
    Ok(out)
}

/// 16-bit stereo PCM WAV.
fn write_wav(path: &std::path::Path, rate: u32, samples: &[i16]) -> std::io::Result<()> {
    let data = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b)
}
