//! Plays the game headless from power-on to a frame and writes that frame
//! as PNG twice: the faithful picture (scaled up, nearest) and the same
//! frame with replacement planes from extracted/hd/backgrounds/L-R/
//! (plane_a_hd.png, plane_b_hd.png), composed at 4x with the game's
//! sprites, scrolling and priorities.
//!
//! usage: coi-hd-shot ROM OUT_PREFIX [--frame N] [--script S]

use coi_present::hd::{HdImage, HdPlane};
use coi_present::{console_palette, layers, MAX_W, H};
use coi_recomp::rt::Event;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

const S: usize = 4;

struct Stop;

fn parse_script(s: &str) -> Vec<(u64, u64, u8)> {
    s.split(',')
        .filter(|x| !x.is_empty())
        .map(|item| {
            let (when, keys) = item.split_once(':').unwrap();
            let (f, n) = when.split_once('+').unwrap();
            let mut b = 0u8;
            for k in keys.split('+') {
                b |= match k {
                    "UP" => 1,
                    "DOWN" => 2,
                    "LEFT" => 4,
                    "RIGHT" => 8,
                    "B" => 16,
                    "C" => 32,
                    "A" => 64,
                    "START" => 128,
                    _ => panic!("button {k}"),
                };
            }
            (f.parse().unwrap(), n.parse().unwrap(), b)
        })
        .collect()
}

fn write_png(path: &str, w: usize, h: usize, rgb: &[u32]) {
    let f = std::fs::File::create(path).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    let mut wr = e.write_header().unwrap();
    let data: Vec<u8> = rgb.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect();
    wr.write_image_data(&data).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("ROM");
    let out = args[2].clone();
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let frame: u64 = opt("--frame").map_or(3000, |v| v.parse().unwrap());
    let script = parse_script(&opt("--script").unwrap_or(
        "1000+10:START,1200+10:START,1400+10:START,1600+10:START,1800+10:START,2000+10:START,2200+10:START,2600+1400:RIGHT".into(),
    ));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");

    let mut m = coi_recomp::machine(rom.clone());
    m.native_player = true;
    let got = Rc::new(RefCell::new(None));
    let g = got.clone();
    let mut fr = 0u64;
    m.hook = Some(Box::new(move |m, e| match e {
        Event::FrameEnd => fr = m.frames,
        Event::VBlank => {
            m.pad = script.iter().filter(|(f, n, _)| fr >= *f && fr < f + n).fold(0, |a, s| a | s.2);
        }
        Event::FrameLogicDone => {
            if fr + 1 >= frame {
                *g.borrow_mut() = Some(());
                std::panic::resume_unwind(Box::new(Stop));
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
    m.hook = None;
    assert!(got.borrow().is_some());

    let stage = m.ram.u16(0xFF42);
    let (level, round) = (m.rom[0x9FF0 + 0] as usize, 0usize);
    let _ = (level, round);
    // camera: plane A in level coordinates
    let cam_x = m.ram.u16(0xFA84) as i64;
    let cam_y = m.ram.u16(0xFA80) as i64;
    eprintln!("frame {frame}: GameState {:02X}, Stage {stage}, PlaneA camera ({cam_x}, {cam_y}), plane size {:?}", m.ram.u16(0xF300), coi_present::plane_size(&m.vdp));

    let pal = console_palette(&m.vdp.cram);
    let lines: Vec<_> = (0..H).map(|y| layers(&m.vdp, y)).collect();

    // faithful picture, nearest 4x
    let mut base = vec![0u32; MAX_W * H];
    for (y, l) in lines.iter().enumerate() {
        coi_present::compose(l, &pal, &mut base[y * MAX_W..(y + 1) * MAX_W]);
    }
    let mut big = vec![0u32; MAX_W * S * H * S];
    for y in 0..H * S {
        for x in 0..MAX_W * S {
            big[y * MAX_W * S + x] = base[(y / S) * MAX_W + x / S];
        }
    }
    write_png(&format!("{out}_original.png"), MAX_W * S, H * S, &big);

    // how plane A's VDP coordinates relate to the level image
    let dir = root.join("extracted/hd/backgrounds/0-0");
    let orig_a = HdImage::load(&dir.join("plane_a.png")).expect("plane_a.png");
    let level_x = |sx: usize, l: &coi_present::Line| -> i64 {
        // plane A wraps every plane width; the level column is the one
        // congruent with the VDP column nearest the camera
        let (pw, _) = coi_present::plane_size(&m.vdp);
        let ax = l.a_xy[sx].0 as i64;
        let want = cam_x + sx as i64;
        want + (ax - want).rem_euclid(pw as i64) - if (ax - want).rem_euclid(pw as i64) > pw as i64 / 2 { pw as i64 } else { 0 }
    };
    let (mut same, mut diff) = (0, 0);
    for (y, l) in lines.iter().enumerate() {
        for x in 0..l.width {
            let p = l.a[x];
            if p.window || !p.opaque() {
                continue;
            }
            let lx = level_x(x, l);
            let ly = l.a_xy[x].1 as i64;
            if lx < 0 || lx >= orig_a.w as i64 || ly >= orig_a.h as i64 {
                diff += 1;
                continue;
            }
            let i = (ly as usize * orig_a.w + lx as usize) * 4;
            let c = &orig_a.px[i..i + 4];
            let rgb = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32;
            if rgb == pal[p.c as usize] {
                same += 1;
            } else {
                diff += 1;
            }
            let _ = y;
        }
    }
    eprintln!("plane A against plane_a.png at (level x, plane y): {same} pixels agree, {diff} differ");

    // HD planes
    let a_hd = HdImage::load(&dir.join("plane_a_hd.png")).expect("plane_a_hd.png");
    let b_hd = HdImage::load(&dir.join("plane_b_hd.png")).expect("plane_b_hd.png");
    let band = content_band(&a_hd);
    eprintln!("plane_a_hd.png content rows {}..{}", band.0, band.1);
    let hd_a = HdPlane {
        src: (0.0, band.0 as f32, a_hd.w as f32, (band.1 - band.0) as f32),
        size: (orig_a.w as f32, orig_a.h as f32),
        img: a_hd,
        key_black: Some(60.0),
    };
    let (pbw, pbh) = coi_present::plane_size(&m.vdp);
    let hd_b = HdPlane { src: (0.0, 0.0, b_hd.w as f32, b_hd.h as f32), size: (512.0, 256.0), img: b_hd, key_black: None };
    let _ = (pbw, pbh);

    let mut hd = vec![0u32; MAX_W * S * H * S];
    for oy in 0..H * S {
        let y = oy / S;
        let l = &lines[y];
        let fy = (oy % S) as f32 / S as f32 + 0.5 / S as f32;
        for ox in 0..MAX_W * S {
            let x = ox / S;
            let fx = (ox % S) as f32 / S as f32 + 0.5 / S as f32;
            let bg = pal[l.backdrop as usize];
            if !l.display || x >= l.width || (l.blank_left && x < 8) {
                hd[oy * MAX_W * S + ox] = bg;
                continue;
            }
            // plane B colour (HD, opaque background)
            let b = {
                let (bx, by) = l.b_xy[x];
                let p = hd_b.at((bx as f32 + fx).rem_euclid(512.0), (by as f32 + fy).rem_euclid(256.0));
                [p[0], p[1], p[2]]
            };
            // plane A colour (HD) unless window
            let a: Option<[f32; 4]> = if l.a[x].window {
                None
            } else {
                Some(hd_a.at(level_x(x, l) as f32 + fx, l.a_xy[x].1 as f32 + fy))
            };
            let over = |under: [f32; 3], p: [f32; 4]| [p[0] + under[0] * (1.0 - p[3]), p[1] + under[1] * (1.0 - p[3]), p[2] + under[2] * (1.0 - p[3])];
            let col = |c: u32| [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32];
            let s = l.s[x];
            let sprite = s.opaque().then(|| col(pal[s.c as usize]));
            let pa = l.a[x];
            // layers bottom to top: B, low sprite, A (low or high by the
            // original's priority), high sprite
            let mut c = b;
            if let Some(sc) = sprite.filter(|_| !s.pri) {
                c = sc;
            }
            match a {
                Some(p) => {
                    // the HD plane A covers low sprites only where the
                    // original plane A pixel had priority over them
                    if !(sprite.is_some() && !s.pri && !pa.pri) {
                        c = over(c, p)
                    }
                }
                None => {
                    if pa.opaque() && (pa.pri || !(sprite.is_some() && !s.pri)) {
                        c = col(pal[pa.c as usize]);
                    }
                }
            }
            if let Some(sc) = sprite.filter(|_| s.pri) {
                c = sc;
            }
            let u = |v: f32| v.round().clamp(0.0, 255.0) as u32;
            hd[oy * MAX_W * S + ox] = (u(c[0]) << 16) | (u(c[1]) << 8) | u(c[2]);
        }
    }
    write_png(&format!("{out}_hd.png"), MAX_W * S, H * S, &hd);
    eprintln!("wrote {out}_original.png and {out}_hd.png ({}x{})", MAX_W * S, H * S);
}

/// Rows of an image holding visible (non-transparent, non-black) pixels.
fn content_band(img: &HdImage) -> (usize, usize) {
    let rows: Vec<usize> = (0..img.h)
        .filter(|&y| (0..img.w).any(|x| {
            let p = &img.px[(y * img.w + x) * 4..][..4];
            p[3] > 0 && (p[0] as u32 + p[1] as u32 + p[2] as u32) > 30
        }))
        .collect();
    (rows[0], rows[rows.len() - 1] + 1)
}
