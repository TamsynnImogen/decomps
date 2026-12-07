//! Measures how a game frame is built: plane sizes and scroll modes, the
//! window (HUD) rows, name-table entries, distinct tile patterns, flips,
//! priorities, palette lines, sprites, and whether plane A's 16x16 cell
//! groups are the round's block definitions ($FF0000, 4 words each).
//!
//! usage: coi-gfx-survey ROM [--frame N] [--script S]

use coi_present::{layers, plane_size, H};
use std::collections::{BTreeMap, BTreeSet};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).expect("ROM");
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let frame: u64 = opt("--frame").map_or(3000, |v| v.parse().unwrap());
    let script = coi_present::play::parse_script(&opt("--script").unwrap_or(coi_present::play::FOREST_SCRIPT.into()));
    let m = coi_present::play::play_to(rom, frame, &script);
    let v = &m.vdp;
    let r = &v.reg;
    println!("frame {frame}: GameState ${:02X}, Stage {}", m.ram.u16(0xF300), m.ram.u16(0xFF42));
    println!("mode: H{} cells, plane size {:?} px, hscroll mode {} (reg11 {:02X}), vscroll {}", if r[12] & 0x81 != 0 { 40 } else { 32 }, plane_size(v), r[11] & 3, r[11], if r[11] & 4 != 0 { "per 16 px column" } else { "whole plane" });
    println!("bases: A ${:04X} B ${:04X} window ${:04X} sprites ${:04X} hscroll ${:04X}", (r[2] as usize & 0x38) << 10, (r[4] as usize & 7) << 13, (r[3] as usize & 0x3C) << 10, (r[5] as usize & 0x7E) << 9, (r[13] as usize & 0x3F) << 10);
    let win_rows: Vec<usize> = (0..H).filter(|&y| layers(v, y).a[0].window).collect();
    println!("window (reg17 {:02X}, reg18 {:02X}): lines {:?}", r[17], r[18], win_rows.first().zip(win_rows.last()));

    let (pw, ph) = plane_size(v);
    let word = |a: usize| u16::from_be_bytes([v.vram[a & 0xFFFE], v.vram[(a & 0xFFFE) + 1]]);
    let pattern = |t: usize| -> [u8; 32] { v.vram[(t * 32) & 0xFFFF..][..32].try_into().unwrap() };
    for (name, base) in [("A", (r[2] as usize & 0x38) << 10), ("B", (r[4] as usize & 7) << 13)] {
        let (mut entries, mut pats, mut flips, mut pri, mut lines) = (BTreeSet::new(), BTreeSet::new(), [0usize; 4], 0usize, BTreeMap::new());
        let cells = (pw / 8) * (ph / 8);
        for c in 0..cells {
            let e = word(base + c * 2);
            entries.insert(e);
            pats.insert(pattern((e & 0x7FF) as usize));
            flips[((e >> 11) & 3) as usize] += 1;
            pri += (e >> 15) as usize;
            *lines.entry(e >> 13 & 3).or_insert(0usize) += 1;
        }
        println!(
            "plane {name}: {cells} cells, {} distinct entries, {} distinct tile patterns; flips none/H/V/HV {:?}; priority set on {pri}; palette lines {:?}",
            entries.len(), pats.len(), flips, lines
        );
    }
    // plane A cell groups against the block definitions
    let a_base = (r[2] as usize & 0x38) << 10;
    let defs: Vec<[u16; 4]> = (0..256).map(|b| [0, 1, 2, 3].map(|k| m.ram.u16((b * 8 + k * 2) as u16))).collect();
    let (mut found, mut missing) = (0, 0);
    for by in 0..ph / 16 {
        for bx in 0..pw / 16 {
            let at = |dx: usize, dy: usize| word(a_base + (((by * 2 + dy) * (pw / 8)) + bx * 2 + dx) * 2);
            let g = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
            if defs.contains(&g) {
                found += 1
            } else {
                missing += 1
            }
        }
    }
    println!("plane A 16x16 groups equal to a block definition at $FF0000 (order TL TR BL BR): {found}, other {missing}");
    // sprites
    let sat = (r[5] as usize & 0x7E) << 9;
    let (mut n, mut sizes, mut link) = (0, BTreeMap::new(), 0usize);
    loop {
        let e = sat + link * 8;
        let sz = v.vram[e + 2];
        *sizes.entry(format!("{}x{}", ((sz >> 2) & 3) * 8 + 8, (sz & 3) * 8 + 8)).or_insert(0) += 1;
        n += 1;
        link = (v.vram[e + 3] & 0x7F) as usize;
        if link == 0 || n >= 80 {
            break;
        }
    }
    println!("sprites in the link list: {n}, sizes {sizes:?}");
}
