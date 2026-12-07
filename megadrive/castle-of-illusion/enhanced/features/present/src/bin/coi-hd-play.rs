//! Plays the translated game with the HD renderer drawing every frame:
//! Classic, Enhanced, HD Remastered or Hybrid, in a window or headless,
//! with keyboard/gamepad, a script or the stage 0-0 bot. Records frame
//! timings, CPU/RAM (and GPU where the kernel reports it), what every
//! frame drew from the packs (coverage), a digest of the game's RAM
//! (gameplay must not depend on the graphics mode) and screenshots.
//!
//! usage: coi-hd-play ROM [--pack DIR ...] [--mode classic|enhanced|hd]
//!        [--off CAT,...] [--fallback original|enhanced] [--threads N]
//!        [--bot stage00 | --script S] [--frames N] [--headless] [--mute]
//!        [--shots F,F,... --shot-dir DIR] [--report FILE.json]
//!        [--missing DIR]
//!
//! --off: Hybrid mode, categories drawn from the fallback instead of the
//! packs (foreground, background, player, enemies, objects, collectibles,
//! effects, hud). --bot stage00 stops 120 frames after the stage ends.
//! --missing DIR: the original art of everything drawn without a
//! replacement (sprite frames, plane and HUD cells) with metadata.
//! --all-sprites: with --missing, export every sprite frame shown (for
//! redrawing), not only those without a replacement.
//! --hud-tiles T,T,...: with --missing, also these VRAM tiles (palette
//! line 0) as HUD cells when no pack replaces them, even if not drawn in
//! this run (e.g. score digits the run never showed).

use coi_platform::{Audio, Platform, Scaling, Video};
use coi_present::enhance::enhance;
use coi_present::export::Img;
use coi_present::pack::{tile_key, Category, Packs};
use coi_present::play::{parse_script, StageBot};
use coi_present::render_hd::{render, Fallback, Filter, Options, SpriteStatus};
use coi_present::sprites::{mapping, render_mapping, scan, ObjFrame};
use coi_present::{compose, console_palette, layers, H, MAX_W};
use coi_recomp::rt::{Event, M};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Classic,
    Enhanced,
    Hd,
}

struct Quit;

fn write_png(path: &PathBuf, w: usize, h: usize, rgb: &[u32]) {
    let f = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    let mut wr = e.write_header().unwrap();
    let data: Vec<u8> = rgb.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect();
    wr.write_image_data(&data).unwrap();
}

fn classic_1x(m: &M) -> Vec<u32> {
    let pal = console_palette(&m.vdp.cram);
    let mut c = vec![0u32; MAX_W * H];
    for y in 0..H {
        compose(&layers(&m.vdp, y), &pal, &mut c[y * MAX_W..][..MAX_W]);
    }
    c
}

fn nearest(src: &[u32], s: usize) -> Vec<u32> {
    let mut out = vec![0u32; MAX_W * s * H * s];
    for (i, px) in out.iter_mut().enumerate() {
        let (x, y) = (i % (MAX_W * s), i / (MAX_W * s));
        *px = src[(y / s) * MAX_W + x / s];
    }
    out
}

fn proc_status(field: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with(field)).and_then(|l| l.split_whitespace().nth(1)?.parse().ok()))
        .unwrap_or(0)
}

/// utime + stime of this process, seconds.
fn cpu_seconds() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let rest = s.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = rest.split_whitespace().collect();
    let t = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (t(11) + t(12)) / 100.0
}

fn gpu_busy() -> Option<u32> {
    std::fs::read_to_string("/sys/class/drm/card1/device/gpu_busy_percent").ok()?.trim().parse().ok()
}

fn vram_used() -> Option<u64> {
    std::fs::read_to_string("/sys/class/drm/card1/device/mem_info_vram_used").ok()?.trim().parse().ok()
}

fn stats_ms(v: &[f64]) -> Value {
    if v.is_empty() {
        return json!(null);
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = s.iter().sum::<f64>() / s.len() as f64;
    let p99 = s[((s.len() as f64 * 0.99) as usize).min(s.len() - 1)];
    // 1% low: average of the slowest 1% of frames
    let n = (s.len() / 100).max(1);
    let worst = s[s.len() - n..].iter().sum::<f64>() / n as f64;
    json!({"frames": s.len(), "avg_ms": avg, "p99_ms": p99, "max_ms": s[s.len() - 1], "fps_equivalent_avg": 1000.0 / avg, "one_percent_low_fps": 1000.0 / worst})
}

#[derive(Default)]
struct SpriteAgg {
    frames: u64,
    status: BTreeMap<String, u64>,
    types: BTreeSet<u16>,
    w: usize,
    h: usize,
    category: Option<Category>,
    first: u64,
    best: Option<(f64, Img, (i32, i32), ObjFrame, BTreeSet<u8>)>,
    images: BTreeSet<u64>,
}

#[derive(Default)]
struct CellAgg {
    frames: u64,
    first: u64,
    animated: bool,
    best: Option<(f64, [[u8; 4]; 64])>,
}

#[derive(Default)]
struct Cov {
    frames_in_level: u64,
    plane: [u64; 6],
    sprite_hd_px: u64,
    sprite_original_px: u64,
    unowned_sprite_px: u64,
    sprites: BTreeMap<String, SpriteAgg>,
    cells: BTreeMap<(u8, String), (u16, u8, CellAgg)>,
}

fn brightness(px: &[[u8; 4]]) -> f64 {
    px.iter().filter(|p| p[3] != 0).map(|p| p[0] as f64 + p[1] as f64 + p[2] as f64).sum::<f64>()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: coi-hd-play ROM [--pack DIR ...] [--mode classic|enhanced|hd] [--off CATS] [--fallback original|enhanced] [--bot stage00|--script S] [--frames N] [--headless] [--shots F,... --shot-dir DIR] [--report FILE] [--missing DIR]");
        std::process::exit(2);
    }
    let rom = std::fs::read(&args[1]).expect("ROM");
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let flag = |k: &str| args.iter().any(|a| a == k);
    let pack_dirs: Vec<PathBuf> = args.windows(2).filter(|w| w[0] == "--pack").map(|w| PathBuf::from(&w[1])).collect();
    let mode = match opt("--mode").as_deref() {
        Some("classic") => Mode::Classic,
        Some("enhanced") => Mode::Enhanced,
        _ => Mode::Hd,
    };
    let off: Vec<Category> = opt("--off").map_or(vec![], |v| v.split(',').filter(|c| !c.is_empty()).map(|c| serde_json::from_str(&format!("\"{c}\"")).expect("category")).collect());
    let fallback = if opt("--fallback").as_deref() == Some("enhanced") { Fallback::Enhanced } else { Fallback::Original };
    let threads: usize = opt("--threads").map_or(0, |v| v.parse().unwrap());
    let headless = flag("--headless");
    let max_frames: u64 = opt("--frames").map_or(u64::MAX, |v| v.parse().unwrap());
    let script = opt("--script").map(|s| parse_script(&s));
    let use_bot = opt("--bot").as_deref() == Some("stage00");
    let shots: BTreeSet<u64> = opt("--shots").map_or(BTreeSet::new(), |v| v.split(',').filter(|x| !x.is_empty()).map(|x| x.parse().unwrap()).collect());
    let shot_dir = PathBuf::from(opt("--shot-dir").unwrap_or("build/m8/shots".into()));
    if !shots.is_empty() {
        std::fs::create_dir_all(&shot_dir).unwrap();
    }
    let report_path = opt("--report").map(PathBuf::from);
    let missing_dir = opt("--missing").map(PathBuf::from);
    let scale = 4;
    let (ow, oh) = (MAX_W * scale, H * scale);

    let rss_before = proc_status("VmRSS:");
    let t = Instant::now();
    let packs = Packs::load(&pack_dirs);
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    let decoded_at_load = coi_present::hd::DECODED.load(Ordering::Relaxed);
    let bytes: usize = packs.blocks.values().chain(packs.tiles.values()).chain(packs.sprites.values()).flatten().map(|a| a.img.px.len()).sum::<usize>()
        + packs.sections.iter().map(|s| s.asset.img.px.len()).sum::<usize>();
    let rss_packs = proc_status("VmRSS:");
    eprintln!("packs {:?}: {} sections, {} block keys, {} tile keys, {} sprite keys; {:.1} MiB decoded in {load_ms:.0} ms", packs.names, packs.sections.len(), packs.blocks.len(), packs.tiles.len(), packs.sprites.len(), bytes as f64 / 1048576.0);
    for p in &packs.problems {
        eprintln!("pack problem: {p}");
    }

    let mut platform = if headless { None } else { Some(Platform::init().expect("SDL")) };
    let vram0 = vram_used();
    let mut video = platform.as_ref().map(|p| Video::open(p, "Castle of Illusion HD test", ow, oh, 1, Scaling::Letterbox).expect("window"));
    let vram1 = vram_used();
    let mut m = coi_recomp::machine(rom.clone());
    m.native_player = true;
    let rate = coi_sound::YM_RATE.round() as u32;
    let mut audio = None;
    if !headless && !flag("--mute") {
        m.sound = Some(Box::new(coi_sound::Sound::new(rom)));
        audio = platform.as_ref().and_then(|p| Audio::open(p, rate).ok());
    }

    struct St {
        frame: u64,
        pad: u8,
        prev_objs: Vec<ObjFrame>,
        out: Vec<u32>,
        render_ms: Vec<f64>,
        present_gap_ms: Vec<f64>,
        last_present: Option<Instant>,
        gpu: Vec<u32>,
        digest: u64,
        stage_end: Option<u64>,
        level_start: Option<u64>,
        cov: Cov,
        log: Vec<Value>,
        last_unowned: usize,
    }
    let st = Rc::new(RefCell::new(St {
        frame: 0,
        pad: 0,
        prev_objs: vec![],
        out: vec![0; ow * oh],
        render_ms: vec![],
        present_gap_ms: vec![],
        last_present: None,
        gpu: vec![],
        digest: 0xcbf29ce484222325,
        stage_end: None,
        level_start: None,
        cov: Cov::default(),
        log: vec![],
        last_unowned: 0,
    }));
    let mut bot = StageBot::new();
    let s2 = st.clone();
    let enabled_off = off.clone();
    let packs_ref: &'static Packs = Box::leak(Box::new(packs));
    let period = Duration::from_secs_f64(1.0 / 59.922743);
    let start = Instant::now();
    let cpu0 = cpu_seconds();
    let missing_on = missing_dir.is_some();
    let all_sprites = flag("--all-sprites");
    let hud_tiles: Vec<u16> = opt("--hud-tiles").map_or(vec![], |v| v.split(',').filter(|x| !x.is_empty()).map(|x| x.parse().unwrap()).collect());
    let trace_path = opt("--trace").map(PathBuf::from);
    let trace = trace_path.as_ref().map(|_| Rc::new(RefCell::new(Vec::<String>::new())));
    let trace_out = trace.clone();
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameLogicDone => {
            let mut s = s2.borrow_mut();
            let f = s.frame + 1;
            let gs = m.ram.u16(0xF300);
            let in_level = matches!(gs, 0x0C | 0x0E);
            // draw
            let t = Instant::now();
            let enabled = |c: Category| !enabled_off.contains(&c);
            let mut stats: Option<coi_present::render_hd::Stats> = None;
            match mode {
                Mode::Classic => s.out = nearest(&classic_1x(m), scale),
                Mode::Enhanced => s.out = enhance(&classic_1x(m), MAX_W, H, scale),
                Mode::Hd => {
                    let mut o = Options::new(scale, Filter::Nearest, &enabled);
                    o.fallback = fallback;
                    o.threads = threads;
                    let objs = std::mem::take(&mut s.prev_objs);
                    o.sprites = Some(&objs);
                    let mut out = std::mem::take(&mut s.out);
                    let (_, _, stt) = render(m, packs_ref, &o, &mut out);
                    s.out = out;
                    s.prev_objs = objs;
                    stats = Some(stt);
                }
            }
            s.render_ms.push(t.elapsed().as_secs_f64() * 1e3);
            // coverage (stage 0-0 play only)
            s.last_unowned = stats.as_ref().map_or(0, |x| x.unowned_sprite_px);
            if let Some(stt) = stats.filter(|_| in_level && m.ram.u16(0xFF42) == 0 && gs == 0x0E) {
                let pal = console_palette(&m.vdp.cram);
                let c = &mut s.cov;
                c.frames_in_level += 1;
                for (i, v) in [stt.section_px, stt.block_px, stt.tile_px, stt.original_px, stt.enhanced_px, 0].iter().enumerate() {
                    c.plane[i] += *v as u64;
                }
                c.sprite_hd_px += stt.sprite_hd_px as u64;
                c.sprite_original_px += stt.sprite_original_px as u64;
                c.unowned_sprite_px += stt.unowned_sprite_px as u64;
                for u in &stt.sprites {
                    let a = c.sprites.entry(u.key.clone()).or_default();
                    if a.frames == 0 {
                        a.first = f;
                    }
                    a.frames += 1;
                    *a.status.entry(format!("{:?}", u.status)).or_default() += 1;
                    a.types.insert(u.ty);
                    (a.w, a.h, a.category) = (u.w, u.h, u.category.or(a.category));
                    if missing_on || a.images.len() < 64 {
                        if let Some(mp) = mapping(&m.rom, u.obj.table as usize, u.obj.anim, u.obj.frame) {
                            if let Some((img, org, lines)) = render_mapping(&m.vdp.vram[..], &pal, &mp, u.obj.base) {
                                a.images.insert(coi_present::pack::fnv64(img.px.iter().map(|p| (p[3] != 0) as u8)));
                                let b = brightness(&img.px);
                                if missing_on && (all_sprites || u.status != SpriteStatus::Replaced) && a.best.as_ref().is_none_or(|x| b > x.0) {
                                    a.best = Some((b, img, org, u.obj.clone(), lines));
                                }
                            }
                        }
                    }
                }
                for &t in &hud_tiles {
                    let pat = &m.vdp.vram[(t as usize & 0x7FF) * 32..][..32];
                    let key = tile_key(pat, 0);
                    if missing_on && Packs::pick(packs_ref.tiles.get(&key), Some(0), &|_| true).is_none() && !c.cells.contains_key(&(2, key.clone())) {
                        c.cells.insert((2, key), (t, 0, CellAgg::default()));
                    }
                }
                let animated = c_animated(packs_ref, 0);
                let listed: Vec<(u8, u16)> = c.cells.iter().filter(|(_, v)| v.2.frames == 0).map(|(k, v)| (k.0, v.0)).collect();
                for &(plane, entry) in stt.original_cells.iter().chain(listed.iter()) {
                    let pat = &m.vdp.vram[(entry as usize & 0x7FF) * 32..][..32];
                    let line = ((entry >> 13) & 3) as u8;
                    let key = tile_key(pat, line);
                    let e = c.cells.entry((plane, key)).or_insert((entry & 0x7FF, line, CellAgg::default()));
                    let drawn = stt.original_cells.contains(&(plane, entry));
                    if drawn {
                        if e.2.frames == 0 {
                            e.2.first = f;
                        }
                        e.2.frames += 1;
                    }
                    e.2.animated = animated.contains(&(entry & 0x7FF));
                    if missing_on {
                        let mut px = [[0u8; 4]; 64];
                        for (i, p) in px.iter_mut().enumerate() {
                            let b = pat[i / 2];
                            let v = if i % 2 == 0 { b >> 4 } else { b & 15 };
                            if v != 0 {
                                let col = pal[line as usize * 16 + v as usize];
                                *p = [(col >> 16) as u8, (col >> 8) as u8, col as u8, 255];
                            }
                        }
                        let b = brightness(&px);
                        if e.2.best.as_ref().is_none_or(|x| b > x.0) {
                            e.2.best = Some((b, px));
                        }
                    }
                }
            }
            if shots.contains(&f) {
                let c1 = classic_1x(m);
                write_png(&shot_dir.join(format!("f{f:05}_1_classic.png")), ow, oh, &nearest(&c1, scale));
                write_png(&shot_dir.join(format!("f{f:05}_2_enhanced.png")), ow, oh, &enhance(&c1, MAX_W, H, scale));
                write_png(&shot_dir.join(format!("f{f:05}_3_{:?}.png", mode).to_lowercase()), ow, oh, &s.out);
                s.log.push(json!({"frame": f, "game_state": format!("${gs:02X}"), "stage": m.ram.u16(0xFF42), "camera_x": m.ram.u16(0xFA84), "camera_y": m.ram.u16(0xFA80), "plane_b_x": m.ram.u16(0xFAC4), "player_x": m.ram.u16(0xDC10), "player_y": m.ram.u16(0xDC14), "power": m.ram.u16(0xF322), "tries": m.ram.u16(0xF324)}));
            }
            s.prev_objs = scan(m);
            if let Some(tr) = trace.as_ref() {
                tr.borrow_mut().push(format!("{f} {gs:02X} {} {} {} {} {} {} {} {} {} {}", s.last_unowned, m.ram.u16(0xFF42), m.ram.u16(0xFA84), m.ram.u16(0xFAC4), m.ram.u16(0xDC10) as i16, m.ram.u16(0xDC14) as i16, m.ram.u16(0xDC1C) as i16, m.ram.u8(0xDC0A), m.ram.u16(0xF322), m.ram.u16(0xF324)));
            }
            // the game's state after this frame's logic
            let mut d = s.digest;
            for &b in m.ram.0.iter() {
                d ^= b as u64;
                d = d.wrapping_mul(0x100000001b3);
            }
            s.digest = d;
            // input for the next frame
            s.pad = if use_bot {
                if gs == 0x0E && m.ram.u16(0xFF42) == 0 {
                    s.level_start.get_or_insert(f);
                }
                if s.level_start.is_some() && m.ram.u16(0xFF42) != 0 {
                    s.stage_end.get_or_insert(f);
                }
                bot.step(m, f)
            } else if let Some(sc) = &script {
                sc.iter().filter(|(a, n, _)| f >= *a && f < a + n).fold(0, |a, x| a | x.2)
            } else {
                s.pad
            };
            if f >= max_frames || s.stage_end.is_some_and(|e| f >= e + 120) {
                std::panic::resume_unwind(Box::new(Quit));
            }
        }
        Event::VBlank => {
            let mut s = s2.borrow_mut();
            if let Some(p) = platform.as_mut() {
                let b = p.poll();
                if !use_bot && script.is_none() {
                    s.pad = (b.0 & 0xFF) as u8;
                }
                if p.quit_requested() {
                    std::panic::resume_unwind(Box::new(Quit));
                }
            }
            m.pad = s.pad;
            if let Some(v) = video.as_mut() {
                let _ = v.present(&s.out);
                let now = Instant::now();
                if let Some(l) = s.last_present {
                    s.present_gap_ms.push((now - l).as_secs_f64() * 1e3);
                }
                s.last_present = Some(now);
                if s.frame % 30 == 0 {
                    if let Some(g) = gpu_busy() {
                        s.gpu.push(g);
                    }
                }
            }
        }
        Event::FrameEnd => {
            let mut s = s2.borrow_mut();
            s.frame = m.frames;
            if let Some(snd) = m.sound.as_mut() {
                let samples = std::mem::take(&mut snd.chips.samples);
                if let Some(a) = audio.as_mut() {
                    if a.queued_frames() < rate as usize / 5 {
                        let _ = a.push(&samples);
                    }
                }
            }
            if !headless {
                let due = start + period * m.frames as u32;
                let now = Instant::now();
                if due > now {
                    std::thread::sleep(due - now);
                }
            }
        }
    }));
    let pc = m.reset();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.run_from(pc)));
    let wall = start.elapsed().as_secs_f64();
    let cpu = cpu_seconds() - cpu0;
    if let Err(p) = r {
        if !p.is::<Quit>() {
            std::panic::resume_unwind(p);
        }
    }
    m.hook = None;
    if let (Some(p), Some(t)) = (&trace_path, &trace_out) {
        std::fs::write(p, "frame unowned_sprite_px state stage cam_x plane_b_x player_x player_y player_vy anim power tries\n".to_string() + &t.borrow().join("\n")).unwrap();
    }
    let s = st.borrow();
    let decoded_during_play = coi_present::hd::DECODED.load(Ordering::Relaxed) - decoded_at_load;
    let mut report = json!({
        "mode": format!("{mode:?}"),
        "off": off.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>(),
        "fallback": format!("{fallback:?}"),
        "packs": packs_ref.names,
        "pack_problems": packs_ref.problems,
        "frames": s.frame,
        "stage_00": {"level_start_frame": s.level_start, "stage_end_frame": s.stage_end},
        "ram_digest": format!("{:016x}", s.digest),
        "performance": {
            "output": format!("{ow}x{oh}"),
            "threads": if threads == 0 { std::thread::available_parallelism().map_or(0, |n| n.get()) } else { threads },
            "render": stats_ms(&s.render_ms),
            "presented_frame_interval": stats_ms(&s.present_gap_ms),
            "wall_seconds": wall,
            "cpu_seconds": cpu,
            "cpu_percent_of_one_core": 100.0 * cpu / wall.max(1e-9),
            "texture_load_ms": load_ms,
            "png_files_decoded_at_load": decoded_at_load,
            "png_files_decoded_during_play": decoded_during_play,
            "decoded_texture_mib": bytes as f64 / 1048576.0,
            "rss_mib": {"before_packs": rss_before as f64 / 1024.0, "after_packs": rss_packs as f64 / 1024.0, "end": proc_status("VmRSS:") as f64 / 1024.0, "peak": proc_status("VmHWM:") as f64 / 1024.0},
            "gpu_busy_percent_samples": s.gpu,
            "system_vram_used_mib": {"before_window": vram0.map(|v| v as f64 / 1048576.0), "after_window": vram1.map(|v| v as f64 / 1048576.0)},
            "uploads_per_frame": if headless { "none (headless)".to_string() } else { format!("one {ow}x{oh} XRGB8888 streaming texture ({:.1} MiB)", (ow * oh * 4) as f64 / 1048576.0) },
        },
        "shots": s.log,
    });
    if mode == Mode::Hd {
        let c = &s.cov;
        let tot: u64 = c.plane[..4].iter().sum::<u64>().max(1);
        let sprites: Vec<Value> = c
            .sprites
            .iter()
            .map(|(k, a)| json!({"key": k, "frames": a.frames, "first_frame": a.first, "status": a.status, "object_types": a.types.iter().map(|t| format!("${t:02X}")).collect::<Vec<_>>(), "size": [a.w, a.h], "category": a.category.map(|c| format!("{c:?}")), "distinct_silhouettes_seen": a.images.len()}))
            .collect();
        let cells: Vec<Value> = c
            .cells
            .iter()
            .map(|((p, k), (t, l, a))| json!({"plane": (["B", "A", "window"][*p as usize]), "key": k, "vram_tile": t, "palette_line": l, "animated": a.animated, "frames": a.frames, "first_frame": a.first}))
            .collect();
        report["coverage_stage_00"] = json!({
            "frames": c.frames_in_level,
            "plane_samples": {"sections": c.plane[0], "blocks": c.plane[1], "tiles": c.plane[2], "original": c.plane[3], "share_replaced": (c.plane[0] + c.plane[1] + c.plane[2]) as f64 / tot as f64},
            "output_pixels_from_enhanced_fallback": c.plane[4],
            "sprite_output_pixels": {"replaced": c.sprite_hd_px, "original": c.sprite_original_px},
            "unowned_sprite_pixels_1x": c.unowned_sprite_px,
            "sprite_frames": sprites,
            "original_cells": cells,
        });
        if let Some(dir) = &missing_dir {
            write_missing(dir, c);
        }
    }
    let text = serde_json::to_string_pretty(&report).unwrap();
    match &report_path {
        Some(p) => std::fs::write(p, &text).unwrap(),
        None => println!("{text}"),
    }
    eprintln!("{} frames, RAM digest {:016x}, render avg {:.2} ms", s.frame, s.digest, s.render_ms.iter().sum::<f64>() / s.render_ms.len().max(1) as f64);
}

fn c_animated(p: &Packs, stage: u16) -> std::collections::HashSet<u16> {
    p.animated_tiles.get(&stage).cloned().unwrap_or_default()
}

fn save_rgba(path: &PathBuf, w: usize, h: usize, px: &[[u8; 4]]) {
    let f = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(&px.iter().flatten().copied().collect::<Vec<u8>>()).unwrap();
}

fn mask_and_template(dir: &PathBuf, name: &str, w: usize, h: usize, px: &[[u8; 4]]) {
    save_rgba(&dir.join(format!("{name}.png")), w, h, px);
    let mask: Vec<[u8; 4]> = px.iter().map(|p| if p[3] != 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] }).collect();
    save_rgba(&dir.join(format!("{name}_mask.png")), w, h, &mask);
    let mut big = vec![[0u8; 4]; w * h * 16];
    for y in 0..h * 4 {
        for x in 0..w * 4 {
            big[y * w * 4 + x] = px[(y / 4) * w + x / 4];
        }
    }
    save_rgba(&dir.join(format!("{name}_x4_template.png")), w * 4, h * 4, &big);
}

/// Original art of everything drawn without a replacement in stage 0-0.
fn write_missing(dir: &PathBuf, c: &Cov) {
    let sd = dir.join("sprites");
    let td = dir.join("tiles");
    std::fs::create_dir_all(&sd).unwrap();
    std::fs::create_dir_all(&td).unwrap();
    let mut meta_s = vec![];
    for (k, a) in &c.sprites {
        let Some((_, img, org, o, lines)) = &a.best else { continue };
        mask_and_template(&sd, k, img.w, img.h, &img.px);
        meta_s.push(json!({
            "key": k, "file": format!("sprites/{k}_x4_template.png"), "original": format!("sprites/{k}.png"), "mask": format!("sprites/{k}_mask.png"),
            "size": [img.w, img.h], "replacement_size_at_4x": [img.w * 4, img.h * 4], "origin": [org.0, org.1],
            "object_types": a.types.iter().map(|t| format!("${t:02X}")).collect::<Vec<_>>(), "animation_table": format!("${:06X}", o.table), "animation_id": o.anim, "frame": o.frame,
            "mapping": format!("${:06X}", o.mapping), "mirrored": o.mirrored, "tile_base": format!("${:04X}", o.base), "palette_lines": lines.iter().collect::<Vec<_>>(),
            "frames_seen_in_stage_00": a.frames, "first_frame": a.first, "status": a.status,
        }));
    }
    let mut meta_t = vec![];
    for ((p, k), (t, l, a)) in &c.cells {
        let Some((_, px)) = &a.best else { continue };
        let name = format!("{}_{k}", ["B", "A", "HUD"][*p as usize]);
        mask_and_template(&td, &name, 8, 8, px);
        meta_t.push(json!({"key": k, "plane": (["B", "A", "window (HUD)"][*p as usize]), "file": format!("tiles/{name}_x4_template.png"), "original": format!("tiles/{name}.png"), "mask": format!("tiles/{name}_mask.png"), "size": [8, 8], "replacement_size_at_4x": [32, 32], "vram_tile": t, "palette_line": l, "animated": a.animated, "frames_seen_in_stage_00": a.frames, "first_frame": a.first}));
    }
    std::fs::write(dir.join("missing_sprites.json"), serde_json::to_string_pretty(&meta_s).unwrap()).unwrap();
    std::fs::write(dir.join("missing_tiles.json"), serde_json::to_string_pretty(&meta_t).unwrap()).unwrap();
}
