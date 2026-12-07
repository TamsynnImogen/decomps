//! Raw exports for the HD artwork kit (tools/hd_kit.py assembles them):
//!
//! * stages: every stage from its recording (build/m7/frames/
//!   stage_NN_idle.snap, 600 frames from the round start): coi-hd-export
//!   templates at 2x/4x/8x from one settled frame, blocks of every other
//!   animated-tile state, palette states, animated tile frames, plane and
//!   scroll facts, classic/enhanced/HD screenshots;
//! * sprites: every displayed object's current animation frame, drawn
//!   from the game's VRAM and CRAM of that frame, in all recordings and in
//!   two native runs (a chain through every stage to the ending, ported
//!   from tools/build/shift_test.py --chain/--ending, and a game over);
//! * player: every frame of Mickey's 40 animations with the art the game
//!   streams for it (docs/sprites.md, "Player art");
//! * screens: settled pictures of every non-level screen met in those
//!   runs (title, story, menus, level complete, game over, ending), with
//!   their planes, sprite layer, palette and the tiles on screen.
//!
//! usage: coi-hd-kit ROM OUT_DIR

use coi_present::export::{self, Img, Style};
use coi_present::pack::{fnv64, tile_key, Packs};
use coi_present::play::{self, Changes};
use coi_present::render_hd::{render, Filter, Options};
use coi_present::{compose, console_palette, layers, plane_size, H, MAX_W};
use coi_recomp::rt::M;
use coi_recomp::snapshot::{self, Recording, Snapshot};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;
const B: u8 = 16;
const C: u8 = 32;
const A: u8 = 64;
const START: u8 = 128;
const _: u8 = UP;

fn u16r(rom: &[u8], a: usize) -> u16 {
    u16::from_be_bytes([rom[a], rom[a + 1]])
}

fn rgba(c: u32) -> [u8; 4] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
}

fn in_level(m: &M) -> bool {
    matches!(m.ram.u16(0xF300), 0x0C | 0x0E)
}

fn stage_name(m: &M) -> String {
    format!("stage_{:02}_{}-{}", m.ram.u16(0xFF42), m.ram.u16(0xFF44), m.ram.u16(0xFF46))
}

/// The classic picture, 1x, opaque.
fn picture(m: &M) -> Img {
    let pal = console_palette(&m.vdp.cram);
    let mut img = Img::new(MAX_W, H);
    let mut line = [0u32; MAX_W];
    for y in 0..H {
        compose(&layers(&m.vdp, y), &pal, &mut line);
        for x in 0..MAX_W {
            img.px[y * MAX_W + x] = rgba(line[x]);
        }
    }
    img
}

fn save(img: &Img, p: &Path) {
    img.save(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
}

fn write_json(p: &Path, v: &Value) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, serde_json::to_string_pretty(v).unwrap()).unwrap();
}

// ------------------------------------------------------------------ sprites

#[derive(Clone)]
struct Piece {
    dy: i8,
    size: u8,
    tile: u16,
    dx: i8,
}

impl Piece {
    fn w(&self) -> i32 {
        ((self.size >> 2 & 3) as i32 + 1) * 8
    }
    fn h(&self) -> i32 {
        ((self.size & 3) as i32 + 1) * 8
    }
}

struct Mapping {
    mirrored: bool,
    header: [u8; 5],
    pieces: Vec<Piece>,
    addr: usize,
}

/// Animation (count, delay, frame words) as sprites.py `animation`.
fn animation(rom: &[u8], table: usize, anim: u8) -> Option<(u8, u8, Vec<u16>)> {
    let off = table.checked_add(anim as usize)?;
    if off + 2 > rom.len() {
        return None;
    }
    let a = table + u16r(rom, off) as usize;
    if a + 2 > rom.len() {
        return None;
    }
    let (count, delay) = (rom[a], rom[a + 1]);
    if a + 2 + 2 * count as usize > rom.len() {
        return None;
    }
    Some((count, delay, (0..count as usize).map(|i| u16r(rom, a + 2 + 2 * i)).collect()))
}

/// Mapping of one frame, as sprites.py `frame_mapping`.
fn mapping(rom: &[u8], table: usize, anim: u8, frame: u8) -> Option<Mapping> {
    let a = table + u16r(rom, table + anim as usize) as usize;
    let base = a + 2;
    let w = u16r(rom, base + 2 * frame as usize);
    let mp = base + ((w.wrapping_sub(2)) & 0x7FFF) as usize;
    if mp + 6 > rom.len() {
        return None;
    }
    let n = rom[mp];
    let mut header = [0u8; 5];
    header.copy_from_slice(&rom[mp + 1..mp + 6]);
    let mut pieces = vec![];
    if n & 0x80 == 0 {
        if n > 40 || mp + 6 + 5 * (n as usize + 1) > rom.len() {
            return None;
        }
        for k in 0..=n as usize {
            let p = mp + 6 + 5 * k;
            pieces.push(Piece { dy: rom[p] as i8, size: rom[p + 1], tile: u16r(rom, p + 2), dx: rom[p + 4] as i8 });
        }
    }
    Some(Mapping { mirrored: w & 0x8000 != 0, header, pieces, addr: mp })
}

/// RGBA image of a mapping frame and the origin (object position) in it;
/// sprites.py `render_frame` with transparency.
fn render_mapping(vram: &[u8], pal: &[u32; 64], mp: &Mapping, base: u16) -> Option<(Img, (i32, i32), BTreeSet<u8>)> {
    let ents: Vec<(i32, i32, &Piece, u16)> = mp
        .pieces
        .iter()
        .map(|p| {
            if mp.mirrored {
                (-(p.dx as i32 + p.w()), p.dy as i32, p, (p.tile ^ 0x0800).wrapping_add(base))
            } else {
                (p.dx as i32, p.dy as i32, p, p.tile.wrapping_add(base))
            }
        })
        .collect();
    if ents.is_empty() {
        return None;
    }
    let x0 = ents.iter().map(|e| e.0).min().unwrap();
    let y0 = ents.iter().map(|e| e.1).min().unwrap();
    let x1 = ents.iter().map(|e| e.0 + e.2.w()).max().unwrap();
    let y1 = ents.iter().map(|e| e.1 + e.2.h()).max().unwrap();
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if w > 512 || h > 512 {
        return None;
    }
    let mut img = Img::new(w, h);
    let mut lines = BTreeSet::new();
    for &(x, y, p, tw) in ents.iter().rev() {
        let (tile, line, hf, vf) = ((tw & 0x7FF) as i32, (tw >> 13 & 3) as u8, tw & 0x800 != 0, tw & 0x1000 != 0);
        lines.insert(line);
        let (cols, rows) = (p.w() / 8, p.h() / 8);
        for cx in 0..cols {
            for cy in 0..rows {
                let t = (tile + cx * rows + cy) as usize;
                let ox = x - x0 + 8 * if hf { cols - 1 - cx } else { cx };
                let oy = y - y0 + 8 * if vf { rows - 1 - cy } else { cy };
                for py in 0..8 {
                    let ty = if vf { 7 - py } else { py };
                    for px in 0..8 {
                        let tx = if hf { 7 - px } else { px };
                        let b = vram[(t * 32 + ty * 4 + tx / 2) & 0xFFFF];
                        let v = if tx % 2 == 0 { b >> 4 } else { b & 15 };
                        if v != 0 {
                            img.px[(oy as usize + py) * w + ox as usize + px] = rgba(pal[line as usize * 16 + v as usize]);
                        }
                    }
                }
            }
        }
    }
    img.px.iter().any(|p| p[3] != 0).then_some((img, (-x0, -y0), lines))
}

struct SpriteRender {
    img: Img,
    origin: (i32, i32),
    table: u32,
    anim: u8,
    frame: u8,
    base: u16,
    mirrored: bool,
    header: [u8; 5],
    mapping_addr: usize,
    pieces: Vec<Piece>,
    lines: BTreeSet<u8>,
    types: BTreeSet<u16>,
    seen_in: BTreeSet<String>,
    sightings: usize,
    first: String,
}

#[derive(Default)]
struct SpriteDb {
    renders: HashMap<String, SpriteRender>,
    /// (table, anim, frame, base, palette hash) -> render key -> sightings
    slots: HashMap<(u32, u8, u8, u16, u64), HashMap<String, usize>>,
    objects_seen: BTreeMap<u16, BTreeSet<String>>,
}

const SLOTS: [(u16, usize); 2] = [(0xD000, 48), (0xDC40, 15)];

impl SpriteDb {
    fn observe(&mut self, m: &M, ctx: &str, when: &str) {
        let rom = &m.rom;
        let pal = console_palette(&m.vdp.cram);
        for (start, n) in SLOTS {
            for k in 0..n {
                let s = start + (k as u16) * 0x40;
                let ty = m.ram.u16(s);
                if ty == 0 || m.ram.u8(s + 2) & 4 != 0 {
                    continue;
                }
                self.objects_seen.entry(ty).or_default().insert(ctx.to_string());
                let table = m.ram.u32(s + 6) as usize;
                let (anim, frame, base) = (m.ram.u8(s + 0xA), m.ram.u8(s + 0xB), m.ram.u16(s + 4));
                if table == 0 || table + 0x200 > rom.len() || anim & 1 != 0 {
                    continue;
                }
                let Some((count, _, _)) = animation(rom, table, anim) else { continue };
                if frame >= count {
                    continue;
                }
                let Some(mp) = mapping(rom, table, anim, frame) else { continue };
                let Some((img, origin, lines)) = render_mapping(&m.vdp.vram[..], &pal, &mp, base) else { continue };
                let pal_hash = fnv64(lines.iter().flat_map(|l| m.vdp.cram[*l as usize * 16..][..16].iter().flat_map(|c| c.to_be_bytes())));
                let key = format!(
                    "s{:016x}",
                    fnv64(img.px.iter().flatten().copied().chain((img.w as u32).to_be_bytes()).chain(origin.0.to_be_bytes()).chain(origin.1.to_be_bytes()))
                );
                *self.slots.entry((table as u32, anim, frame, base, pal_hash)).or_default().entry(key.clone()).or_default() += 1;
                let r = self.renders.entry(key).or_insert_with(|| SpriteRender {
                    img,
                    origin,
                    table: table as u32,
                    anim,
                    frame,
                    base,
                    mirrored: mp.mirrored,
                    header: mp.header,
                    mapping_addr: mp.addr,
                    pieces: mp.pieces.clone(),
                    lines,
                    types: BTreeSet::new(),
                    seen_in: BTreeSet::new(),
                    sightings: 0,
                    first: when.to_string(),
                });
                r.types.insert(ty);
                r.seen_in.insert(ctx.to_string());
                r.sightings += 1;
            }
        }
    }

    /// Per (table, anim, frame, base, palette) the render seen most often
    /// (a frame drawn while its streamed art is still the previous one is
    /// seen once and dropped); every other render is listed as rejected.
    fn write(&self, out: &Path, rom: &[u8]) -> (usize, usize) {
        let mut keep: BTreeSet<String> = BTreeSet::new();
        let mut rejected = 0;
        for renders in self.slots.values() {
            let best = renders.iter().max_by_key(|(k, n)| (**n, std::cmp::Reverse((*k).clone()))).unwrap().0;
            keep.insert(best.clone());
            rejected += renders.len() - 1;
        }
        let mut frames = vec![];
        let mut anims: BTreeMap<(u32, u8), Value> = BTreeMap::new();
        for key in &keep {
            let r = &self.renders[key];
            save(&r.img, &out.join(format!("frames/{key}.png")));
            frames.push(json!({
                "key": key, "file": format!("frames/{key}.png"), "w": r.img.w, "h": r.img.h,
                "origin": [r.origin.0, r.origin.1], "animation_table": format!("${:06X}", r.table),
                "animation_id": r.anim, "frame": r.frame, "tile_base": format!("${:04X}", r.base),
                "mirrored": r.mirrored, "mapping": format!("${:06X}", r.mapping_addr),
                "header_bytes": r.header.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>(),
                "pieces": r.pieces.iter().map(|p| json!({"dx": p.dx, "dy": p.dy, "w": p.w(), "h": p.h(), "tile_word": format!("${:04X}", p.tile)})).collect::<Vec<_>>(),
                "palette_lines": r.lines, "object_types": r.types.iter().map(|t| format!("${t:02X}")).collect::<Vec<_>>(),
                "seen_in": r.seen_in, "sightings": r.sightings, "first_seen": r.first,
            }));
            anims.entry((r.table, r.anim)).or_insert_with(|| {
                let (count, delay, words) = animation(rom, r.table as usize, r.anim).unwrap();
                json!({"animation_table": format!("${:06X}", r.table), "animation_id": r.anim, "frame_count": count,
                    "delay_frames": delay, "loops": "the frame index returns to 0 after the last frame ($001ADA); objects may change animation themselves",
                    "frames": words.iter().map(|w| json!({"mirrored": w & 0x8000 != 0})).collect::<Vec<_>>()})
            });
        }
        write_json(
            &out.join("sprites.json"),
            &json!({
                "about": "Every object animation frame displayed in the recordings and native runs, drawn from that frame's VRAM and CRAM. origin = the object's position inside the image. Sprite replacement is not implemented in the renderer; keys are provisional (FNV-1a 64 of the drawn RGBA, size and origin).",
                "frames": frames, "animations": anims.values().collect::<Vec<_>>(),
                "object_types_seen": self.objects_seen.iter().map(|(t, s)| (format!("${t:02X}"), s.iter().take(12).collect::<Vec<_>>())).collect::<BTreeMap<_, _>>(),
                "rejected_renders": rejected,
            }),
        );
        (keep.len(), rejected)
    }
}

// ------------------------------------------------------------------ screens

struct Screens {
    kept: Vec<(String, Vec<u8>, Img)>,
    last: Option<Img>,
    last_cram: [u16; 64],
    stable: u32,
    per_key: HashMap<String, usize>,
}

impl Default for Screens {
    fn default() -> Self {
        Screens { kept: vec![], last: None, last_cram: [0; 64], stable: 0, per_key: HashMap::new() }
    }
}

impl Screens {
    /// Keeps settled non-level pictures that differ from the last kept one.
    fn observe(&mut self, m: &M, source: &str, frame: u64) {
        if m.vdp.cram == self.last_cram {
            self.stable += 1;
        } else {
            self.stable = 0;
            self.last_cram = m.vdp.cram;
        }
        if in_level(m) || m.vdp.reg[1] & 0x40 == 0 || self.stable < 8 || frame % 10 != 0 {
            return;
        }
        let gs = m.ram.u16(0xF300);
        let seg = format!("{source}_gs{gs:02X}");
        if self.per_key.get(&seg).copied().unwrap_or(0) >= 40 || self.kept.len() >= 600 {
            return;
        }
        let pic = picture(m);
        if pic.px.iter().all(|p| *p == pic.px[0]) {
            return;
        }
        if let Some(l) = &self.last {
            let d = l.px.iter().zip(&pic.px).filter(|(a, b)| a != b).count();
            if d * 100 < pic.px.len() {
                return;
            }
        }
        if self.kept.iter().any(|(_, _, p)| p.px == pic.px) {
            self.last = Some(pic);
            return;
        }
        *self.per_key.entry(seg.clone()).or_default() += 1;
        self.kept.push((format!("{seg}_f{frame:05}"), snapshot::capture(m), Img { w: pic.w, h: pic.h, px: pic.px.clone() }));
        self.last = Some(pic);
    }
}

/// A whole plane (or the window) as the VDP holds it, 1x RGBA.
fn plane_img(m: &M, base: usize, cw: usize, chh: usize) -> Img {
    let pal = console_palette(&m.vdp.cram);
    let mut img = Img::new(cw * 8, chh * 8);
    for cy in 0..chh {
        for cx in 0..cw {
            let a = base + (cy * cw + cx) * 2;
            let e = u16::from_be_bytes([m.vdp.vram[a & 0xFFFF], m.vdp.vram[(a + 1) & 0xFFFF]]);
            export::draw_cell(m, &pal, e, &mut img, cx * 8, cy * 8);
        }
    }
    img
}

struct TileUse {
    img: Img,
    categories: BTreeSet<&'static str>,
    screens: BTreeSet<String>,
}

fn write_screens(rom: &[u8], scr: &Screens, out: &Path, tiles: &mut BTreeMap<String, TileUse>) -> usize {
    let mut m = coi_recomp::machine(rom.to_vec());
    let mut list = vec![];
    for (id, cap, _) in &scr.kept {
        snapshot::load(&mut m, &Snapshot { frame: 0, data: cap.clone() });
        let d = out.join(id);
        let pic = picture(&m);
        save(&pic, &d.join("screenshot_1x.png"));
        save(&pic.enlarge(4), &d.join("screenshot_4x_nearest.png"));
        let r = &m.vdp.reg;
        let (pw, ph) = plane_size(&m.vdp);
        let a_base = (r[2] as usize & 0x38) << 10;
        let b_base = (r[4] as usize & 7) << 13;
        let w_base = (r[3] as usize & 0x3C) << 10;
        save(&plane_img(&m, a_base, pw / 8, ph / 8), &d.join("plane_a_full.png"));
        save(&plane_img(&m, b_base, pw / 8, ph / 8), &d.join("plane_b_full.png"));
        save(&plane_img(&m, w_base, 64, 32), &d.join("window_full.png"));
        let pal = console_palette(&m.vdp.cram);
        let mut spr = Img::new(MAX_W, H);
        let mut sw = Img::new(64 * 4, 16);
        for (i, c) in pal.iter().enumerate() {
            for y in 0..16 {
                for x in 0..4 {
                    sw.px[y * sw.w + i * 4 + x] = rgba(*c);
                }
            }
        }
        save(&sw.enlarge(2), &d.join("palette.png"));
        // tiles actually on screen, per layer
        let word = |a: usize| u16::from_be_bytes([m.vdp.vram[a & 0xFFFE], m.vdp.vram[(a & 0xFFFE) + 1]]);
        let mut on_screen: BTreeMap<(u16, &'static str), ()> = BTreeMap::new();
        for y in 0..H {
            let l = layers(&m.vdp, y);
            for x in 0..l.width {
                if l.s[x].opaque() {
                    spr.px[y * MAX_W + x] = rgba(pal[l.s[x].c as usize]);
                }
                let (bx, by) = l.b_xy[x];
                on_screen.insert((word(b_base + ((by as usize / 8) * (pw / 8) + bx as usize / 8) * 2), "background"), ());
                if l.a[x].window {
                    on_screen.insert((word(w_base + ((y / 8) * 64 + x / 8) * 2), "hud"), ());
                } else {
                    let (ax, ay) = l.a_xy[x];
                    on_screen.insert((word(a_base + ((ay as usize / 8) * (pw / 8) + ax as usize / 8) * 2), "foreground"), ());
                }
            }
        }
        save(&spr, &d.join("sprite_layer.png"));
        let mut keys = BTreeSet::new();
        for (e, cat) in on_screen.keys() {
            let pat = export::pattern(&m, *e);
            if pat.iter().all(|b| *b == 0) {
                continue;
            }
            let key = tile_key(pat, ((e >> 13) & 3) as u8);
            keys.insert(key.clone());
            let t = tiles.entry(key).or_insert_with(|| {
                let mut img = Img::new(8, 8);
                export::draw_cell(&m, &pal, e & !0x1800, &mut img, 0, 0);
                TileUse { img, categories: BTreeSet::new(), screens: BTreeSet::new() }
            });
            t.categories.insert(cat);
            t.screens.insert(id.clone());
        }
        let info = json!({
            "id": id, "game_state": format!("${:02X}", m.ram.u16(0xF300)),
            "plane_size_px": [pw, ph], "h40": r[12] & 0x81 != 0, "hscroll_mode": r[11] & 3, "vscroll_per_column": r[11] & 4 != 0,
            "window_reg17_18": [format!("${:02X}", r[17]), format!("${:02X}", r[18])],
            "palette": pal.iter().map(|c| format!("#{c:06X}")).collect::<Vec<_>>(),
            "tiles_on_screen": keys,
        });
        write_json(&d.join("info.json"), &info);
        list.push(info);
    }
    write_json(&out.join("screens.json"), &json!({"screens": list}));
    scr.kept.len()
}

// ------------------------------------------------------------------ player

fn player(rom: &[u8], reference: &M, out: &Path) -> usize {
    const ANIMS: usize = 0x021A56;
    const ART: usize = 0x016B80;
    // the table ends where the first animation starts (export_player.py)
    let mut n_anims = 80;
    let mut k = 0;
    while k < n_anims {
        n_anims = n_anims.min(u16r(rom, ANIMS + 2 * k) as usize / 2);
        k += 1;
    }
    let pal = console_palette(&reference.vdp.cram);
    let base = reference.ram.u16(0xDC04);
    let mut vram = reference.vdp.vram.clone();
    let mut anims = vec![];
    let mut n = 0;
    for k in 0..n_anims {
        let aid = (2 * k) as u8;
        let Some((count, delay, words)) = animation(rom, ANIMS, aid) else { continue };
        let mut frames = vec![];
        for f in 0..count {
            let Some(mp) = mapping(rom, ANIMS, aid, f) else { continue };
            let art = mp.header[4];
            let mut j = json!({"frame": f, "art_id": art, "mirrored": words[f as usize] & 0x8000 != 0, "mapping": format!("${:06X}", mp.addr)});
            if art != 0 {
                let p = u32::from_be_bytes(rom[ART + 4 * (art as usize - 1)..][..4].try_into().unwrap()) as usize;
                vram[0x0800..0x0C00].copy_from_slice(&rom[p..p + 0x400]);
                if let Some((img, origin, lines)) = render_mapping(&vram[..], &pal, &mp, base) {
                    let file = format!("frames/A{aid:02X}_F{f:02X}.png");
                    save(&img, &out.join(&file));
                    j["file"] = json!(file);
                    j["w"] = json!(img.w);
                    j["h"] = json!(img.h);
                    j["origin"] = json!([origin.0, origin.1]);
                    j["palette_lines"] = json!(lines);
                    j["pieces"] = json!(mp.pieces.iter().map(|p| json!({"dx": p.dx, "dy": p.dy, "w": p.w(), "h": p.h(), "tile_word": format!("${:04X}", p.tile)})).collect::<Vec<_>>());
                    j["header_bytes"] = json!(mp.header.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>());
                    n += 1;
                }
            } else {
                j["note"] = json!("art id 0: this frame's art is put in place by other code; not drawn");
            }
            frames.push(j);
        }
        anims.push(json!({"animation_id": aid, "frame_count": count, "delay_frames": delay, "frames": frames}));
    }
    write_json(
        &out.join("player.json"),
        &json!({"animation_table": "$021A56", "art_table": "$016B80", "tile_base": format!("${base:04X}"), "palette": "forest 0-0 (line 0)",
            "about": "Mickey's animations (docs/sprites.md): each frame drawn with the 32 tiles the game streams for it to VRAM $0800. origin = the player's position (feet centre) in the image.",
            "animations": anims}),
    );
    n
}

// ------------------------------------------------------------------ stages

fn stages(rom: &[u8], root: &Path, out: &Path, report: &mut Vec<Value>, sprites: &mut SpriteDb) {
    let mut m = coi_recomp::machine(rom.to_vec());
    for st in 0..28u16 {
        let path = root.join(format!("build/m7/frames/stage_{st:02}_idle.snap"));
        let rec = match Recording::load(&path) {
            Ok(r) => r,
            Err(e) => {
                report.push(json!({"stage": st, "error": e}));
                continue;
            }
        };
        // pass 1: changes frame to frame
        let mut ch = Changes::default();
        let mut prev: Option<(Box<[u8; 0x10000]>, [u16; 64])> = None;
        let mut cram_states: Vec<(usize, [u16; 64])> = vec![];
        for (i, s) in rec.snapshots.iter().enumerate() {
            snapshot::load(&mut m, s);
            if !in_level(&m) {
                continue;
            }
            sprites.observe(&m, &stage_name(&m), &format!("{} frame {}", rec.name, s.frame));
            if let Some((v, c)) = &prev {
                ch.tiles.extend((0..2048u16).filter(|&t| v[t as usize * 32..][..32] != m.vdp.vram[t as usize * 32..][..32]));
                ch.colours.extend((0..64).filter(|&k| c[k] != m.vdp.cram[k]));
                ch.frames_watched += 1;
            }
            if !cram_states.iter().any(|(_, c)| *c == m.vdp.cram) {
                cram_states.push((i, m.vdp.cram));
            }
            prev = Some((m.vdp.vram.clone(), m.vdp.cram));
        }
        let primary = 150.min(rec.snapshots.len() - 1);
        snapshot::load(&mut m, &rec.snapshots[primary]);
        let name = stage_name(&m);
        let (anim_tiles, _) = export::animated(&m, &ch);
        // pass 2: distinct states of the animated plane tiles
        // (settled frames only: the first ~100 are the round's fade-in)
        let mut states: Vec<(u64, usize)> = vec![];
        for (i, s) in rec.snapshots.iter().enumerate().skip(120) {
            snapshot::load(&mut m, s);
            let h = fnv64(anim_tiles.iter().flat_map(|t| m.vdp.vram[*t as usize * 32..][..32].to_vec()));
            if !states.iter().any(|x| x.0 == h) {
                states.push((h, i));
            }
        }
        snapshot::load(&mut m, &rec.snapshots[primary]);
        let primary_hash = fnv64(anim_tiles.iter().flat_map(|t| m.vdp.vram[*t as usize * 32..][..32].to_vec()));
        let d = out.join(&name);
        for s in [2, 4, 8] {
            snapshot::load(&mut m, &rec.snapshots[primary]);
            export::export(&m, &ch, &d.join(format!("primary_x{s}")), s, Style::Nearest).unwrap();
            for (k, (h, i)) in states.iter().enumerate().filter(|(_, (h, _))| *h != primary_hash).take(16) {
                let _ = h;
                snapshot::load(&mut m, &rec.snapshots[*i]);
                export::export(&m, &ch, &d.join(format!("var{k:02}_x{s}")), s, Style::Nearest).unwrap();
            }
        }
        // animated tile frames
        let mut anim_json = vec![];
        for &t in &anim_tiles {
            let mut pats: Vec<Vec<u8>> = vec![];
            for s in &rec.snapshots {
                snapshot::load(&mut m, s);
                let p = m.vdp.vram[t as usize * 32..][..32].to_vec();
                if pats.last() != Some(&p) && !pats.contains(&p) {
                    pats.push(p);
                }
            }
            snapshot::load(&mut m, &rec.snapshots[primary]);
            let pal = console_palette(&m.vdp.cram);
            let line = {
                let r = &m.vdp.reg;
                let (pw, ph) = plane_size(&m.vdp);
                let mut l = 0u16;
                for base in [(r[2] as usize & 0x38) << 10, (r[4] as usize & 7) << 13] {
                    for c in 0..(pw / 8) * (ph / 8) {
                        let e = u16::from_be_bytes([m.vdp.vram[base + c * 2], m.vdp.vram[base + c * 2 + 1]]);
                        if e & 0x7FF == t {
                            l = (e >> 13) & 3;
                        }
                    }
                }
                l
            };
            let mut files = vec![];
            for (k, p) in pats.iter().enumerate() {
                m.vdp.vram[t as usize * 32..][..32].copy_from_slice(p);
                let mut img = Img::new(8, 8);
                export::draw_cell(&m, &pal, t | (line << 13), &mut img, 0, 0);
                let f = format!("animated_tiles/tile{t:04}_state{k:02}.png");
                save(&img, &d.join(&f));
                files.push(json!({"file": f, "key": tile_key(p, line as u8)}));
            }
            anim_json.push(json!({"vram_tile": t, "palette_line": line, "states": files}));
        }
        // screenshots
        snapshot::load(&mut m, &rec.snapshots[primary]);
        let pic = picture(&m);
        save(&pic, &out.join(format!("../screenshots/original/{name}_1x.png")));
        save(&pic.enlarge(4), &out.join(format!("../screenshots/original/{name}_4x.png")));
        let enh = d.join("enhanced_x4");
        export::export(&m, &ch, &enh, 4, Style::Scale2x).unwrap();
        let mut man: Value = serde_json::from_str(&std::fs::read_to_string(enh.join("manifest.json")).unwrap()).unwrap();
        let meta: Value = serde_json::from_str(&std::fs::read_to_string(enh.join("metadata.json")).unwrap()).unwrap();
        man["sections"] = meta["section_manifest_entries"].clone();
        std::fs::write(enh.join("manifest.json"), man.to_string()).unwrap();
        let packs = Packs::load(&[enh.clone()]);
        let mut buf = vec![];
        let (w, h, _) = render(&m, &packs, &Options { scale: 4, filter: Filter::Nearest, enabled: &|_| true }, &mut buf);
        let mut img = Img::new(w, h);
        for (o, c) in img.px.iter_mut().zip(&buf) {
            *o = rgba(*c);
        }
        save(&img, &out.join(format!("../screenshots/enhanced/{name}_4x_scale2x.png")));
        let hd_bg = root.join("build/m8/user_bg_x4");
        if st == 0 && hd_bg.join("manifest.json").exists() {
            let packs = Packs::load(&[enh.clone(), hd_bg]);
            render(&m, &packs, &Options { scale: 4, filter: Filter::Nearest, enabled: &|_| true }, &mut buf);
            for (o, c) in img.px.iter_mut().zip(&buf) {
                *o = rgba(*c);
            }
            save(&img, &out.join(format!("../screenshots/hd/{name}_4x_user_background.png")));
        }
        // facts
        let r = &m.vdp.reg;
        let planes = export::planes(&m);
        let info = json!({
            "stage": st, "name": name, "level": m.ram.u16(0xFF44), "round": m.ram.u16(0xFF46),
            "recording": rec.name, "primary_snapshot": primary, "frames_watched": ch.frames_watched,
            "vdp_plane_size_px": plane_size(&m.vdp), "h40": r[12] & 0x81 != 0,
            "hscroll_mode": r[11] & 3, "vscroll_per_column": r[11] & 4 != 0,
            "window_reg17_18": [format!("${:02X}", r[17]), format!("${:02X}", r[18])],
            "planes": planes.iter().map(|p| json!({"plane": p.name, "map_blocks": [p.width, p.rows], "size_px": [p.width * 16, p.rows * 16]})).collect::<Vec<_>>(),
            "camera_clamps_a": {"min_y": m.ram.u16(0xFAA0), "min_x": m.ram.u16(0xFAA2), "max_y": m.ram.u16(0xFAA4), "max_x": m.ram.u16(0xFAA6)},
            "camera_clamps_b": {"min_y": m.ram.u16(0xFAE0), "min_x": m.ram.u16(0xFAE2), "max_y": m.ram.u16(0xFAE4), "max_x": m.ram.u16(0xFAE6)},
            "parallax_routine": m.ram.u16(0x9802), "plane_b_unclamped": m.ram.u8(0x9800) & 1 != 0,
            "animated_tiles": anim_json, "animated_tile_states": states.len(),
            "palette_states": cram_states.iter().map(|(i, c)| json!({"first_snapshot": i, "colours": console_palette(c).iter().map(|x| format!("#{x:06X}")).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "changing_palette_entries": ch.colours,
        });
        write_json(&d.join("info.json"), &info);
        println!("{name}: {} animated tiles in {} states, {} palette states", anim_tiles.len(), states.len(), cram_states.len());
        report.push(json!({"stage": st, "name": name, "ok": true}));
    }
}

// ------------------------------------------------------------------ runs

struct Run {
    sprites: SpriteDb,
    screens: Screens,
    stages_reached: BTreeSet<u16>,
    states_seen: BTreeSet<u16>,
    since: Option<u64>,
    fight: Option<(u64, usize, bool)>,
    done_at: Option<u64>,
    poked: bool,
}

fn run_new() -> Run {
    Run { sprites: SpriteDb::default(), screens: Screens::default(), stages_reached: BTreeSet::new(), states_seen: BTreeSet::new(), since: None, fight: None, done_at: None, poked: false }
}

fn script_pad(f: u64) -> u8 {
    play::parse_script(play::FOREST_SCRIPT).iter().filter(|(s, n, _)| f >= *s && f < s + n).fold(0, |a, s| a | s.2)
}

/// shift_test.py `fight`: teleport above a live object every 100 frames
/// and bounce, until the player walks off by himself.
fn fight(m: &mut M, f: u64, r: &mut Run) -> u8 {
    let (start, mut kk, mut hands_now) = *r.fight.get_or_insert((f, 0, false));
    let i = f - start;
    let gs = m.ram.u16(0xF300);
    if matches!(gs, 0x0C | 0x0E) && !hands_now {
        m.ram.set_u16(0xF322, 3);
        m.ram.set_u16(0xF324, 3);
        m.ram.set_u16(0xF320, 9);
        if m.ram.u16(0xDC02) & 0xFF >= 0x2C {
            hands_now = true;
        }
    }
    let ret = if !matches!(gs, 0x0C | 0x0E) || hands_now {
        if !matches!(gs, 0x0C | 0x0E) && i % 400 == 399 {
            START
        } else {
            0
        }
    } else {
        if i % 100 == 0 {
            let live: Vec<u16> = SLOTS
                .iter()
                .flat_map(|&(s, n)| (0..n as u16).map(move |j| s + j * 0x40))
                .filter(|&s| m.ram.u16(s) != 0 && (m.ram.u16(s + 2) >> 8) & 4 == 0)
                .collect();
            if !live.is_empty() {
                let s = live[kk % live.len()];
                kk += 1;
                let (x, y) = (m.ram.u16(s + 0x10) as i16 as i32, m.ram.u16(s + 0x14) as i16 as i32);
                m.ram.set_u32(0xDC10, ((x.max(16) as u32) & 0xFFFF) << 16);
                m.ram.set_u32(0xDC14, (((y - 72).max(16) as u32) & 0xFFFF) << 16);
                for o in 0..8 {
                    m.ram.set_u8(0xDC18 + o, 0);
                }
            }
        }
        let j = i % 100;
        if j < 2 {
            C
        } else if j < 60 {
            DOWN
        } else if (80..83).contains(&j) {
            A | B
        } else {
            0
        }
    };
    r.fight = Some((start, kk, hands_now));
    ret
}

/// shift_test.py `--chain` from the first real round, natively.
fn chain_step(m: &mut M, f: u64, r: &mut Run) -> Option<u8> {
    let gs = m.ram.u16(0xF300);
    r.states_seen.insert(gs);
    let real = matches!(gs, 0x0C | 0x0E) && m.ram.u8(0xF40A) == 0;
    let ctx = if real { stage_name(m) } else { format!("screen_gs{gs:02X}") };
    if real {
        r.stages_reached.insert(m.ram.u16(0xFF42));
    }
    r.sprites.observe(m, &ctx, &format!("chain frame {f}"));
    r.screens.observe(m, "chain", f);
    if r.stages_reached.contains(&27) && !real && r.fight.is_some() && gs == 0x02 {
        r.done_at.get_or_insert(f);
    }
    if r.done_at.is_some_and(|d| f > d + 600) || f > 150_000 {
        return None;
    }
    if r.stages_reached.is_empty() {
        return Some(script_pad(f));
    }
    let stage = m.ram.u16(0xFF42);
    if r.fight.is_some() || (gs == 0x0E && stage == 27 && real) {
        return Some(fight(m, f, r));
    }
    if gs != 0x0E {
        r.since = None;
        return Some(if (f / 30) % 8 == 0 && !matches!(gs, 0x0C | 0x20 | 0x22) { START } else { 0 });
    }
    let since = *r.since.get_or_insert(f);
    m.ram.set_u16(0xF322, 3);
    m.ram.set_u16(0xF324, 3);
    if m.ram.u16(0xFF44) != 5 {
        m.ram.set_u8(0xF446, 0x5B);
    }
    if f - since == 600 {
        m.ram.set_u8(0xF44F, 1);
    }
    let mut keys = if (f / 600) % 5 != 4 { RIGHT } else { LEFT };
    if f % 90 < 20 {
        keys |= C;
    }
    Some(keys)
}

/// A game over: in forest 0-0 POWER and TRIES are set to 1 after 300
/// frames of play (as shift_test.py --gameover), then play walks right.
fn gameover_step(m: &mut M, f: u64, r: &mut Run) -> Option<u8> {
    let gs = m.ram.u16(0xF300);
    r.states_seen.insert(gs);
    let real = matches!(gs, 0x0C | 0x0E) && m.ram.u8(0xF40A) == 0;
    r.sprites.observe(m, &if real { stage_name(m) } else { format!("screen_gs{gs:02X}") }, &format!("gameover frame {f}"));
    r.screens.observe(m, "gameover", f);
    if matches!(gs, 0x18 | 0x1A) {
        r.done_at.get_or_insert(f);
    }
    if r.done_at.is_some_and(|d| f > d + 1500) || f > 30_000 {
        return None;
    }
    if !real {
        return Some(if r.since.is_none() { script_pad(f) } else { 0 });
    }
    let since = *r.since.get_or_insert(f);
    if f - since == 300 && !r.poked {
        m.ram.set_u16(0xF322, 1);
        m.ram.set_u16(0xF324, 1);
        r.poked = true;
    }
    let mut keys = RIGHT;
    if f % 90 < 20 {
        keys |= C;
    }
    Some(keys)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: coi-hd-kit ROM OUT_DIR");
        std::process::exit(2);
    }
    let rom = std::fs::read(&args[1]).expect("ROM");
    let out = PathBuf::from(&args[2]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut report = vec![];
    if args.get(3).map(String::as_str) == Some("stages") {
        stages(&rom, &root, &out.join("stages"), &mut report, &mut SpriteDb::default());
        return;
    }
    if args.get(3).map(String::as_str) == Some("player") {
        let mut m = coi_recomp::machine(rom.clone());
        let rec = Recording::load(&root.join("build/m7/frames/stage_00_idle.snap")).unwrap();
        snapshot::load(&mut m, &rec.snapshots[150]);
        println!("player frames: {}", player(&rom, &m, &out.join("player")));
        return;
    }

    let mut sprites = SpriteDb::default();
    stages(&rom, &root, &out.join("stages"), &mut report, &mut sprites);

    // other recordings: sprites and screens
    let mut screens = Screens::default();
    let mut m = coi_recomp::machine(rom.clone());
    for name in ["attract", "forest_run", "forest_moves", "boss_0_5", "boss_5_0"] {
        let Ok(rec) = Recording::load(&root.join(format!("build/m7/frames/{name}.snap"))) else {
            report.push(json!({"recording": name, "error": "missing"}));
            continue;
        };
        for s in &rec.snapshots {
            snapshot::load(&mut m, s);
            let gs = m.ram.u16(0xF300);
            let ctx = if in_level(&m) { stage_name(&m) } else { format!("screen_gs{gs:02X}") };
            sprites.observe(&m, &ctx, &format!("{name} frame {}", s.frame));
            screens.observe(&m, name, s.frame as u64);
        }
        println!("recording {name}: {} snapshots", rec.snapshots.len());
    }

    // native runs
    let chain = Rc::new(RefCell::new(run_new()));
    let c2 = chain.clone();
    let end = play::drive(rom.clone(), move |m, f| chain_step(m, f, &mut c2.borrow_mut()));
    let chain = Rc::try_unwrap(chain).ok().unwrap().into_inner();
    println!(
        "chain run: {} frames, stages reached {:?}, game states {:?}, ending reached {}",
        end.frames, chain.stages_reached, chain.states_seen.iter().map(|s| format!("{s:02X}")).collect::<Vec<_>>(), chain.done_at.is_some()
    );
    report.push(json!({"run": "chain", "frames": end.frames, "stages_reached": chain.stages_reached, "game_states": chain.states_seen.iter().map(|s| format!("${s:02X}")).collect::<Vec<_>>(), "returned_to_title_after_ending": chain.done_at.is_some()}));
    let go = Rc::new(RefCell::new(run_new()));
    let g2 = go.clone();
    let end = play::drive(rom.clone(), move |m, f| gameover_step(m, f, &mut g2.borrow_mut()));
    let go = Rc::try_unwrap(go).ok().unwrap().into_inner();
    println!("game-over run: {} frames, game states {:?}, game over reached {}", end.frames, go.states_seen.iter().map(|s| format!("{s:02X}")).collect::<Vec<_>>(), go.done_at.is_some());
    report.push(json!({"run": "gameover", "frames": end.frames, "game_states": go.states_seen.iter().map(|s| format!("${s:02X}")).collect::<Vec<_>>(), "game_over_reached": go.done_at.is_some()}));

    // merge sprite observations of the runs
    for db in [chain.sprites, go.sprites] {
        for (k, v) in db.renders {
            match sprites.renders.get_mut(&k) {
                Some(r) => {
                    r.sightings += v.sightings;
                    r.types.extend(v.types);
                    r.seen_in.extend(v.seen_in);
                }
                None => {
                    sprites.renders.insert(k, v);
                }
            }
        }
        for (k, v) in db.slots {
            let e = sprites.slots.entry(k).or_default();
            for (kk, n) in v {
                *e.entry(kk).or_default() += n;
            }
        }
        for (t, s) in db.objects_seen {
            sprites.objects_seen.entry(t).or_default().extend(s);
        }
    }
    let (n_sprites, rejected) = sprites.write(&out.join("sprites"), &rom);
    println!("sprites: {n_sprites} frames kept, {rejected} renders rejected, {} object types seen", sprites.objects_seen.len());

    // screens of all sources
    let mut all = screens;
    for s in [chain.screens, go.screens] {
        for k in s.kept {
            if !all.kept.iter().any(|x| x.2.px == k.2.px) {
                all.kept.push(k);
            }
        }
    }
    let mut tiles = BTreeMap::new();
    let n_screens = write_screens(&rom, &all, &out.join("screens"), &mut tiles);
    for (k, t) in &tiles {
        save(&t.img, &out.join(format!("screen_tiles/{k}.png")));
    }
    write_json(
        &out.join("screen_tiles/screen_tiles.json"),
        &json!({"tiles": tiles.iter().map(|(k, t)| json!({"key": k, "file": format!("{k}.png"), "categories": t.categories, "screens": t.screens})).collect::<Vec<_>>()}),
    );
    println!("screens: {n_screens}, distinct screen tiles {}", tiles.len());

    // player, with the forest palette
    let rec = Recording::load(&root.join("build/m7/frames/stage_00_idle.snap")).unwrap();
    snapshot::load(&mut m, &rec.snapshots[150]);
    let n_player = player(&rom, &m, &out.join("player"));
    println!("player frames: {n_player}");
    report.push(json!({"sprites_kept": n_sprites, "sprite_renders_rejected": rejected, "screens": n_screens, "screen_tiles": tiles.len(), "player_frames": n_player}));
    write_json(&out.join("report.json"), &json!(report));
}
