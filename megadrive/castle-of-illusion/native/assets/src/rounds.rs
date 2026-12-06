//! Rounds: replay a round's load recipe (data/round_recipes.txt, made by
//! tools/assets/round_recipes.py) against the ROM into virtual work RAM,
//! VRAM and CRAM, and draw its background planes.
//!
//! This is the *static* reconstruction (render_round.py `execute=False`):
//! the level-start loads plus the loads found in the round setup code. It
//! does not replay the data patches a few setup routines make after
//! loading, nor tile animation beyond the first tick (docs/levels.md).
//! The output matches the Python static renderer for every round and plane
//! (tests/rounds.rs).

use crate::compression::{enigma, nemesis, DecodeError};
use crate::palette;

pub const RECIPES: &str = include_str!("../data/round_recipes.txt");

const ART_LISTS: usize = 0x003D1C;
const MAP_TABLE_END: usize = 0x00E55A;
const INDEXED_ART_END: usize = 0x00A950;
const RAM_ART_FIRST: usize = 0x00E4CE;
const ROUND_HEADERS: usize = 0x00E8F2;
/// Rounds per level (levels 0-5).
pub const ROUNDS_PER_LEVEL: [usize; 6] = [6, 4, 4, 10, 4, 1];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Art(u32),
    ArtList,
    Palette(u32),
    Maps(u32),
    RamArt(u32),
    PokeL(u32, u32),
    Anim(u32, u32, u32),
}

/// The recipe of (level, round), from the embedded table.
pub fn recipe(level: usize, round: usize) -> Option<Vec<Op>> {
    let mut cur: Option<Vec<Op>> = None;
    for line in RECIPES.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let h = |i: usize| u32::from_str_radix(f[i], 16).unwrap();
        if f[0] == "R" {
            if cur.is_some() {
                return cur;
            }
            if f[1].parse::<usize>().unwrap() == level && f[2].parse::<usize>().unwrap() == round {
                cur = Some(Vec::new());
            }
            continue;
        }
        if let Some(ops) = cur.as_mut() {
            ops.push(match f[0] {
                "art" => Op::Art(h(1)),
                "art_list" => Op::ArtList,
                "palette" => Op::Palette(h(1)),
                "maps" => Op::Maps(h(1)),
                "ram_art" => Op::RamArt(h(1)),
                "poke_l" => Op::PokeL(h(1), h(2)),
                "anim" => Op::Anim(h(1), h(2), h(3)),
                other => panic!("recipe op {other}"),
            });
        }
    }
    cur
}

fn u16_at(d: &[u8], a: usize) -> u16 {
    u16::from_be_bytes([d[a], d[a + 1]])
}
fn u32_at(d: &[u8], a: usize) -> u32 {
    u32::from_be_bytes([d[a], d[a + 1], d[a + 2], d[a + 3]])
}

/// Index bytes of a packed register value, low byte first, zeros skipped.
fn packed(v: u32) -> impl Iterator<Item = usize> {
    (0..4).map(move |i| (v >> (8 * i)) as usize & 0xFF).filter(|&b| b != 0)
}

/// The machine state a round's loads produce.
pub struct RoundState {
    pub ram: Vec<u8>,   // $FF0000-$FFFFFF
    pub vram: Vec<u8>,  // 64 KiB
    pub cram: [u16; 64],
    pub level: usize,
    pub round: usize,
}

fn copy_into(dst: &mut [u8], at: usize, src: &[u8]) {
    let n = src.len().min(dst.len().saturating_sub(at));
    dst[at..at + n].copy_from_slice(&src[..n]);
}

fn vram_addr(cmd: u32) -> usize {
    ((cmd >> 16 & 0x3FFF) | (cmd & 3) << 14) as usize
}

pub fn round_header(rom: &[u8], level: usize, round: usize) -> usize {
    let lst = u32_at(rom, ROUND_HEADERS + 4 * level) as usize;
    usize::from(u16_at(rom, lst + 2 * round))
}

/// Replay the recipe of (level, round).
pub fn build(rom: &[u8], level: usize, round: usize) -> Result<RoundState, DecodeError> {
    let ops = recipe(level, round).ok_or(DecodeError::PastEnd)?;
    let mut s = RoundState { ram: vec![0; 0x10000], vram: vec![0; 0x10000], cram: [0; 64], level, round };
    for op in ops {
        match op {
            Op::ArtList => {
                let g = ART_LISTS + usize::from(u16_at(rom, ART_LISTS + 2 * level));
                let cnt = usize::from(u16_at(rom, g + 4 * round));
                let off = usize::from(u16_at(rom, g + 4 * round + 2));
                for j in 0..=cnt {
                    let e = g + off + 8 * j;
                    let (tiles, _) = nemesis(rom, u32_at(rom, e + 4) as usize)?;
                    copy_into(&mut s.vram, vram_addr(u32_at(rom, e)), &tiles);
                }
            }
            Op::Art(v) => {
                for i in packed(v) {
                    let e = INDEXED_ART_END + 8 * i - 8;
                    let (tiles, _) = nemesis(rom, u32_at(rom, e + 4) as usize)?;
                    copy_into(&mut s.vram, vram_addr(u32_at(rom, e)), &tiles);
                }
            }
            Op::Maps(v) => {
                for i in packed(v) {
                    let e = MAP_TABLE_END + 10 * i - 10;
                    let (ptr, dest, base) = (u32_at(rom, e), u32_at(rom, e + 4), u16_at(rom, e + 8));
                    let data = if ptr & 1 != 0 {
                        nemesis(rom, (ptr & !1) as usize)?.0
                    } else {
                        enigma(rom, ptr as usize, base)?.0.iter().flat_map(|w| w.to_be_bytes()).collect()
                    };
                    copy_into(&mut s.ram, (dest & 0xFFFF) as usize, &data);
                }
            }
            Op::Palette(a) => {
                let (e, _) = palette::sparse(rom, a as usize).ok_or(DecodeError::PastEnd)?;
                palette::apply(&mut s.cram, &e);
            }
            Op::RamArt(v) => {
                for i in packed(v) {
                    let e = RAM_ART_FIRST + 8 * i - 8;
                    let (data, _) = nemesis(rom, u32_at(rom, e) as usize)?;
                    copy_into(&mut s.ram, (u32_at(rom, e + 4) & 0xFFFF) as usize, &data);
                }
            }
            Op::PokeL(dest, val) => copy_into(&mut s.ram, (dest & 0xFFFF) as usize, &val.to_be_bytes()),
            Op::Anim(a1, d7, base) => {
                let hdr = round_header(rom, level, round) + 14;
                let map_ptr = (u32_at(rom, hdr + 8) & 0xFFFF) as usize;
                let width = usize::from(u16_at(rom, hdr + 14));
                anim_first_tick(rom, &mut s, a1 as usize, d7 as usize, base as usize, map_ptr, width);
            }
        }
    }
    Ok(s)
}

/// The slot records SetupAnimSlots ($00F472) copies, and the first tick
/// of the slot runner: tile slots copy frame 0 into VRAM, map slots write
/// their block ids into the plane A map ($00F224).
fn anim_first_tick(rom: &[u8], s: &mut RoundState, a1: usize, count_minus_1: usize, vram_base: usize, map_ptr: usize, width: usize) {
    let rd = |ram: &[u8], addr: usize, n: usize| -> Vec<u8> {
        let a = addr & 0xFF_FFFF;
        if a >= 0xFF_0000 {
            let o = a & 0xFFFF;
            ram[o..(o + n).min(ram.len())].to_vec()
        } else {
            rom[a..(a + n).min(rom.len())].to_vec()
        }
    };
    let mut p = a1;
    let mut d5 = vram_base;
    for _ in 0..=count_minus_1 {
        let table = u32_at(rom, p) as usize;
        let index = usize::from(u16_at(rom, p + 4));
        let flags = rom[p + 6];
        let (w, h) = (usize::from(u16_at(rom, p + 10)), usize::from(u16_at(rom, p + 12)));
        p += 14;
        let (mut x, mut y, mut vram) = (0, 0, 0);
        if flags & 1 != 0 {
            x = usize::from(u16_at(rom, p));
            y = usize::from(u16_at(rom, p + 2));
            p += 6;
        } else {
            vram = d5;
            d5 = (d5 + w * h * 128) & 0xFFFF;
        }
        let frames = u32_at(rom, p) as usize;
        p += 4;
        let k = usize::from(rd(&s.ram, frames, 1)[0]);
        let n = w * h;
        let src = u32::from_be_bytes(rd(&s.ram, table + 4 * index, 4).try_into().unwrap()) as usize & 0xFF_FFFF;
        if flags & 1 == 0 {
            let data = rd(&s.ram, src + k * n * 128, n * 128);
            copy_into(&mut s.vram, vram, &data);
        } else {
            let data = rd(&s.ram, src + k * n, n);
            for row in 0..h {
                let o = map_ptr + (y + row) * width + x;
                copy_into(&mut s.ram, o, &data[row * w..(row + 1) * w]);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    A,
    B,
}

/// A whole plane drawn from 16x16 blocks: 0x00RRGGBB pixels, transparent
/// pixels (colour index 0) left as `background`.
pub struct PlaneImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

pub fn render_plane(rom: &[u8], s: &RoundState, plane: Plane, background: u32) -> PlaneImage {
    let hdr = round_header(rom, s.level, s.round) + if plane == Plane::A { 14 } else { 30 };
    let map = (u32_at(rom, hdr + 8) & 0xFFFF) as usize;
    let rows = usize::from(u16_at(rom, hdr + 12));
    let width = usize::from(u16_at(rom, hdr + 14));
    let defs = if plane == Plane::A { 0x0000 } else { 0x0800 };
    let pal: Vec<u32> = s.cram.iter().map(|&c| palette::to_rgb(c)).collect();
    let (w, h) = (width * 16, rows * 16);
    let mut px = vec![background; w * h];
    for by in 0..rows {
        for bx in 0..width {
            let blk = usize::from(s.ram[(map + by * width + bx) & 0xFFFF]);
            for k in 0..4 {
                let word = u16_at(&s.ram, (defs + 8 * blk + 2 * k) & 0xFFFF);
                let tile = usize::from(word & 0x7FF);
                let line = usize::from(word >> 13 & 3);
                let (hf, vf) = (word & 0x800 != 0, word & 0x1000 != 0);
                let (ox, oy) = (bx * 16 + (k & 1) * 8, by * 16 + (k >> 1) * 8);
                for y in 0..8 {
                    let ty = if vf { 7 - y } else { y };
                    for x in 0..8 {
                        let tx = if hf { 7 - x } else { x };
                        let b = s.vram[(tile * 32 + ty * 4 + tx / 2) & 0xFFFF];
                        let c = if tx & 1 == 0 { b >> 4 } else { b & 15 };
                        if c != 0 {
                            px[(oy + y) * w + ox + x] = pal[line * 16 + usize::from(c)];
                        }
                    }
                }
            }
        }
    }
    PlaneImage { width: w, height: h, pixels: px }
}
