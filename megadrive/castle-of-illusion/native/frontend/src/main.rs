//! `coi` — native frontend.
//!
//!   coi [--rom PATH] [--scale N] [--generated-player] [--mute] [--wav OUT.wav]  play the game
//!   coi --viewer [--level L --round R]                     round viewer
//!   ... --headless --frames N --screenshot out.ppm         offscreen (tests)
//!   ... --script "400+3:START,700+120:RIGHT" --shot 900:a.ppm  scripted input
//!
//! The game is the original's code translated from the user's ROM
//! (coi-recomp; `make recomp` before building), with the hand-translated
//! player (coi-gameplay) unless --generated-player. Controls: arrows,
//! A/S/D (or Z/X/C) = A/B/C, Enter = Start, Esc quits; gamepads as in
//! coi-platform. No sound yet (the Z80 sound driver is not run).
//!
//! The round viewer rebuilds a round's planes (coi_assets::rounds, static
//! reconstruction) and shows them in a 320x224 window with the fixed-step
//! loop at the console's NTSC rate. Viewer controls: D-pad / arrows
//! scroll, START / Enter next round, Esc quits.
//! Plane B follows the round's parallax routine (header +2, table
//! $00FB20; coi_gameplay::camera), from the viewer's free camera. The
//! viewer wraps plane B instead of clamping it, and rounds whose own
//! scroll routine moves the planes are not reproduced.

mod game;

use coi_assets::rom::Rom;
use coi_assets::rounds::{self, Plane, PlaneImage};
use coi_engine::input::{Buttons, PadFrame};
use coi_engine::timestep::{FixedTimestep, FrameRate};
use coi_platform::{Platform, Scaling, Video};
use std::path::PathBuf;
use std::time::Instant;

const W: usize = 320;
const H: usize = 224;

struct Args {
    rom: Option<PathBuf>,
    level: usize,
    round: usize,
    scale: usize,
    headless: bool,
    frames: Option<u64>,
    screenshot: Option<PathBuf>,
    hold: Buttons,
    viewer: bool,
    generated_player: bool,
    mute: bool,
    wav: Option<PathBuf>,
    script: String,
    shots: Vec<(u64, PathBuf)>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { rom: None, level: 0, round: 0, scale: 3, headless: false, frames: None, screenshot: None, hold: Buttons::NONE, viewer: false, generated_player: false, mute: false, wav: None, script: String::new(), shots: Vec::new() };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--rom" => a.rom = Some(val()?.into()),
            "--level" => a.level = val()?.parse().map_err(|e| format!("--level: {e}"))?,
            "--round" => a.round = val()?.parse().map_err(|e| format!("--round: {e}"))?,
            "--scale" => a.scale = val()?.parse().map_err(|e| format!("--scale: {e}"))?,
            "--frames" => a.frames = Some(val()?.parse().map_err(|e| format!("--frames: {e}"))?),
            "--screenshot" => a.screenshot = Some(val()?.into()),
            "--hold-right" => a.hold = a.hold.union(Buttons::RIGHT),
            "--headless" => a.headless = true,
            "--hold-start" => a.hold = a.hold.union(Buttons::START),
            "--viewer" => a.viewer = true,
            "--script" => a.script = val()?,
            "--shot" => {
                let v = val()?;
                let (f, p) = v.split_once(':').ok_or("--shot FRAME:PATH")?;
                a.shots.push((f.parse().map_err(|e| format!("--shot: {e}"))?, p.into()));
            }
            "--generated-player" => a.generated_player = true,
            "--mute" => a.mute = true,
            "--wav" => a.wav = Some(val()?.into()),
            "-h" | "--help" => return Err("usage: coi [--rom PATH] [--scale N] [--generated-player] [--mute] [--wav OUT.wav] | coi --viewer [--level L --round R]; [--headless --frames N --screenshot out.ppm]".into()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if a.level >= 6 || a.round >= rounds::ROUNDS_PER_LEVEL[a.level] {
        return Err(format!("no round {}-{}", a.level, a.round));
    }
    Ok(a)
}

struct Viewer {
    level: usize,
    round: usize,
    a: PlaneImage,
    b: PlaneImage,
    backdrop: u32,
    parallax: u16,
    cam_x: i32,
    cam_y: i32,
}

impl Viewer {
    fn load(rom: &Rom, level: usize, round: usize) -> Result<Viewer, String> {
        let s = rounds::build(&rom.data, level, round).map_err(|e| format!("round {level}-{round}: {e}"))?;
        let backdrop = coi_assets::palette::to_rgb(s.cram[0]);
        let a = rounds::render_plane(&rom.data, &s, Plane::A, u32::MAX);
        let b = rounds::render_plane(&rom.data, &s, Plane::B, backdrop);
        let hdr = rounds::round_header(&rom.data, level, round);
        let parallax = u16::from_be_bytes([rom.data[hdr + 2], rom.data[hdr + 3]]);
        Ok(Viewer { level, round, a, b, backdrop, parallax, cam_x: 0, cam_y: 0 })
    }

    fn step(&mut self, pad: PadFrame) -> bool {
        const SPEED: i32 = 4;
        let held = pad.held;
        if held.contains(Buttons::LEFT) { self.cam_x -= SPEED }
        if held.contains(Buttons::RIGHT) { self.cam_x += SPEED }
        if held.contains(Buttons::UP) { self.cam_y -= SPEED }
        if held.contains(Buttons::DOWN) { self.cam_y += SPEED }
        self.cam_x = self.cam_x.clamp(0, (self.a.width as i32 - W as i32).max(0));
        self.cam_y = self.cam_y.clamp(0, (self.a.height as i32 - H as i32).max(0));
        pad.pressed.contains(Buttons::START)
    }

    fn draw(&self, fb: &mut [u32]) {
        let (tx, ty) = coi_gameplay::camera::parallax_target(self.parallax, (self.cam_x as i16, self.cam_y as i16));
        let (box_, boy) = (tx.map_or(0, i32::from), ty.map_or(0, i32::from));
        for y in 0..H {
            for x in 0..W {
                let mut c = self.backdrop;
                let (bx, by) = (x as i32 + box_, y as i32 + boy);
                if self.b.width > 0 && self.b.height > 0 {
                    let bx = bx.rem_euclid(self.b.width as i32) as usize;
                    let by = by.rem_euclid(self.b.height as i32) as usize;
                    c = self.b.pixels[by * self.b.width + bx];
                }
                let (ax, ay) = (x as i32 + self.cam_x, y as i32 + self.cam_y);
                if (ax as usize) < self.a.width && (ay as usize) < self.a.height && ax >= 0 && ay >= 0 {
                    let p = self.a.pixels[ay as usize * self.a.width + ax as usize];
                    if p != u32::MAX {
                        c = p;
                    }
                }
                fb[y * W + x] = c;
            }
        }
    }
}

fn next_round(level: usize, round: usize) -> (usize, usize) {
    if round + 1 < rounds::ROUNDS_PER_LEVEL[level] {
        (level, round + 1)
    } else {
        ((level + 1) % 6, 0)
    }
}

fn write_ppm(path: &PathBuf, fb: &[u32]) -> std::io::Result<()> {
    let mut out = format!("P6\n{W} {H}\n255\n").into_bytes();
    for p in fb {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    std::fs::write(path, out)
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    if args.headless {
        std::env::set_var("SDL_VIDEO_DRIVER", "offscreen");
        std::env::set_var("SDL_AUDIO_DRIVER", "dummy");
    }
    let exe_dir = std::env::current_dir().map_err(|e| e.to_string())?;
    let rom = Rom::locate(args.rom.as_deref(), &[&exe_dir]).map_err(|e| e.to_string())?;
    if !args.viewer {
        return game::play(
            rom.data,
            game::Options {
                scale: args.scale,
                headless: args.headless,
                frames: args.frames,
                screenshot: args.screenshot,
                hold: args.hold,
                generated_player: args.generated_player,
                mute: args.mute,
                wav: args.wav,
                script: game::parse_script(&args.script)?,
                shots: args.shots,
            },
        );
    }
    let mut viewer = Viewer::load(&rom, args.level, args.round)?;
    let mut platform = Platform::init().map_err(|e| e.to_string())?;
    let mut video = Video::open(&platform, "Castle of Illusion (native) — round viewer", W, H, args.scale, Scaling::Integer)
        .map_err(|e| e.to_string())?;
    let mut fb = vec![0u32; W * H];
    let mut clock = FixedTimestep::new(FrameRate::NTSC);
    let mut prev = Buttons::NONE;
    let mut last = Instant::now();
    let mut frames: u64 = 0;
    loop {
        let now = Instant::now();
        let ticks = if args.headless { 1 } else { clock.advance((now - last).as_nanos() as u64) };
        last = now;
        for _ in 0..ticks {
            let held = platform.poll().union(args.hold);
            let pad = PadFrame::next(prev, held);
            prev = held;
            if viewer.step(pad) {
                let (l, r) = next_round(viewer.level, viewer.round);
                viewer = Viewer::load(&rom, l, r)?;
            }
            frames += 1;
        }
        viewer.draw(&mut fb);
        video.present(&fb).map_err(|e| e.to_string())?;
        if platform.quit_requested() || args.frames.is_some_and(|n| frames >= n) {
            break;
        }
        if !args.headless && ticks == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    if let Some(p) = &args.screenshot {
        write_ppm(p, &fb).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("coi: {e}");
        std::process::exit(1);
    }
}
