//! Renders a game frame at an integer scale with texture packs, beside the
//! classic picture (nearest-neighbour enlargement), and reports what was
//! replaced, load problems and timings.
//!
//! usage: coi-hd-render ROM OUT_PREFIX [--pack DIR ...] [--scale K]
//!        [--filter nearest|bilinear] [--frame N] [--script S]
//!        [--only CATEGORY,...] [--expect-classic] [--snap REC.snap [--index N]]
//!        [--fallback original|enhanced] [--no-sprites]
//!
//! Sprites are replaced from the objects of the frame before (the
//! previous snapshot, or a second run to frame N-1). Also writes
//! OUT_PREFIX_enhanced_x4.png (the Enhanced mode picture) at scale 4.
//!
//! --expect-classic: exit 1 unless the HD picture equals the classic one
//! (true for an untouched template pack: checks geometry end to end).

use coi_present::pack::{Category, Packs};
use coi_present::render_hd::{render, Filter, Options};
use coi_present::{console_palette, layers, compose, H, MAX_W};
use std::path::PathBuf;
use std::time::Instant;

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
    if args.len() < 3 {
        eprintln!("usage: coi-hd-render ROM OUT_PREFIX [--pack DIR ...] [--scale K] [--filter nearest|bilinear] [--frame N] [--script S] [--only CATS] [--expect-classic]");
        std::process::exit(2);
    }
    let rom = std::fs::read(&args[1]).expect("ROM");
    let out = &args[2];
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let packs_dirs: Vec<PathBuf> = args.windows(2).filter(|w| w[0] == "--pack").map(|w| PathBuf::from(&w[1])).collect();
    let scale: usize = opt("--scale").map_or(4, |v| v.parse().unwrap());
    let filter = match opt("--filter").as_deref() {
        Some("bilinear") => Filter::Bilinear,
        _ => Filter::Nearest,
    };
    let only: Option<Vec<Category>> = opt("--only").map(|v| v.split(',').map(|c| serde_json::from_str(&format!("\"{c}\"")).expect("category")).collect());
    let frame: u64 = opt("--frame").map_or(3000, |v| v.parse().unwrap());
    let script = coi_present::play::parse_script(&opt("--script").unwrap_or(coi_present::play::FOREST_SCRIPT.into()));

    // --snap REC.snap --index N: a recorded snapshot instead of playing
    let (m, objs) = match opt("--snap") {
        Some(p) => {
            let rec = coi_recomp::snapshot::Recording::load(p.as_ref()).expect("recording");
            let mut m = coi_recomp::machine(rom);
            let i: usize = opt("--index").map_or(150, |v| v.parse().unwrap());
            coi_recomp::snapshot::load(&mut m, &rec.snapshots[i.saturating_sub(1)]);
            let objs = coi_present::sprites::scan(&m);
            coi_recomp::snapshot::load(&mut m, &rec.snapshots[i]);
            (m, objs)
        }
        None => {
            let objs = coi_present::sprites::scan(&coi_present::play::play_to(rom.clone(), frame - 1, &script));
            (coi_present::play::play_to(rom, frame, &script), objs)
        }
    };
    let fallback = match opt("--fallback").as_deref() {
        Some("enhanced") => coi_present::render_hd::Fallback::Enhanced,
        _ => coi_present::render_hd::Fallback::Original,
    };
    let t = Instant::now();
    let packs = Packs::load(&packs_dirs);
    let load_ms = t.elapsed().as_secs_f64() * 1e3;
    let bytes: usize = packs.blocks.values().chain(packs.tiles.values()).chain(packs.sprites.values()).flatten().map(|a| a.img.px.len()).sum::<usize>()
        + packs.sections.iter().map(|s| s.asset.img.px.len()).sum::<usize>();
    println!(
        "packs {:?}: {} block keys, {} tile keys, {} sprite keys, {} sections; {:.1} MiB decoded, loaded in {load_ms:.0} ms",
        packs.names, packs.blocks.len(), packs.tiles.len(), packs.sprites.len(), packs.sections.len(), bytes as f64 / 1048576.0
    );
    for p in &packs.problems {
        println!("problem: {p}");
    }

    // classic
    let pal = console_palette(&m.vdp.cram);
    let mut line = [0u32; MAX_W];
    let mut classic = vec![0u32; MAX_W * scale * H * scale];
    for y in 0..H {
        compose(&layers(&m.vdp, y), &pal, &mut line);
        for (i, px) in classic.iter_mut().enumerate().skip(y * scale * MAX_W * scale).take(scale * MAX_W * scale) {
            *px = line[(i % (MAX_W * scale)) / scale];
        }
    }
    write_png(&format!("{out}_classic_x{scale}.png"), MAX_W * scale, H * scale, &classic);

    let enabled = |c: Category| only.as_ref().is_none_or(|o| o.contains(&c));
    let mut hd = Vec::new();
    let t = Instant::now();
    let mut o = Options::new(scale, filter, &enabled);
    o.fallback = fallback;
    if !args.iter().any(|a| a == "--no-sprites") {
        o.sprites = Some(&objs);
    }
    let (w, h, st) = render(&m, &packs, &o, &mut hd);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    write_png(&format!("{out}_hd_x{scale}.png"), w, h, &hd);
    let total = (st.section_px + st.block_px + st.tile_px + st.original_px).max(1) as f64;
    println!(
        "{} at {scale}x ({w}x{h}): rendered in {ms:.0} ms (CPU); plane samples from sections {:.1}%, blocks {:.1}%, tiles {:.1}%, original {:.1}%",
        opt("--snap").map_or(format!("frame {frame}"), |p| format!("{} snapshot {}", p.rsplit('/').next().unwrap_or(""), opt("--index").unwrap_or("150".into()))),
        100.0 * st.section_px as f64 / total, 100.0 * st.block_px as f64 / total, 100.0 * st.tile_px as f64 / total, 100.0 * st.original_px as f64 / total
    );
    for u in &st.sprites {
        println!("sprite {} slot ${:04X} type ${:02X} {}x{}: {:?}", u.key, u.slot, u.ty, u.w, u.h, u.status);
    }
    println!("sprite pixels: replaced {}, original {}; enhanced fallback pixels {}", st.sprite_hd_px, st.sprite_original_px, st.enhanced_px);
    if scale == 4 {
        let mut c1 = vec![0u32; MAX_W * H];
        for y in 0..H {
            compose(&layers(&m.vdp, y), &pal, &mut c1[y * MAX_W..][..MAX_W]);
        }
        write_png(&format!("{out}_enhanced_x4.png"), MAX_W * 4, H * 4, &coi_present::enhance::enhance(&c1, MAX_W, H, 4));
    }
    println!("camera: plane A x {} (level), plane B x {}", m.ram.u16(0xFA84), m.ram.u16(0xFAC4));
    let differ = hd.iter().zip(&classic).filter(|(a, b)| a != b).count();
    println!("output pixels differing from classic: {differ} of {}", hd.len());
    if args.iter().any(|a| a == "--expect-classic") && differ != 0 {
        std::process::exit(1);
    }
}
