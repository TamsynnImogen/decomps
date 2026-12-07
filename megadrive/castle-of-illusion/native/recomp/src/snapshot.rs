//! Whole-machine snapshots of the original game taken at WaitVBlank
//! (tools/trace_analyser/frame_snapshots.py, NAME.snap in build/m7/frames):
//! loading one into a machine and comparing a machine with one.

use crate::rt::M;
use std::path::Path;

pub const RECORD: usize = 18 * 4 + 0x10000 + 0x10000 + 128 + 80 + 32 + 0x2000;

pub struct Snapshot {
    /// Libretro frame (from the scenario's start) the snapshot was taken in.
    pub frame: i32,
    pub data: Vec<u8>,
}

pub struct Recording {
    pub name: String,
    /// Pad byte per libretro frame (JoyHeld layout).
    pub pads: Vec<u8>,
    /// RAM writes the scenario made before a libretro frame: (frame,
    /// address in $FFxxxx, bytes).
    pub pokes: Vec<(u32, u16, Vec<u8>)>,
    pub snapshots: Vec<Snapshot>,
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

impl Recording {
    pub fn load(path: &Path) -> Result<Recording, String> {
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        if &data[..4] != b"COIS" || be32(&data[4..]) != 2 {
            return Err(format!("{}: not a version 2 snapshot file", path.display()));
        }
        let mut pos = 12 + be32(&data[8..]) as usize;
        let nf = be32(&data[pos..]) as usize;
        let pads = data[pos + 4..pos + 4 + nf].to_vec();
        pos += 4 + nf;
        let np = be32(&data[pos..]) as usize;
        pos += 4;
        let mut pokes = Vec::with_capacity(np);
        for _ in 0..np {
            let f = be32(&data[pos..]);
            let a = u16::from_be_bytes([data[pos + 4], data[pos + 5]]);
            let l = u16::from_be_bytes([data[pos + 6], data[pos + 7]]) as usize;
            pokes.push((f, a, data[pos + 8..pos + 8 + l].to_vec()));
            pos += 8 + l;
        }
        let mut snapshots = Vec::new();
        let mut prev = vec![0u8; RECORD];
        while pos < data.len() {
            let frame = be32(&data[pos..]) as i32;
            let zl = be32(&data[pos + 4..]) as usize;
            // zlib: 2-byte header, raw DEFLATE, Adler-32
            let x = coi_modding::zip::inflate(&data[pos + 8 + 2..pos + 8 + zl - 4])
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if x.len() != RECORD {
                return Err(format!("{}: bad record size", path.display()));
            }
            for (p, v) in prev.iter_mut().zip(x) {
                *p ^= v;
            }
            snapshots.push(Snapshot { frame, data: prev.clone() });
            pos += 8 + zl;
        }
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        Ok(Recording { name, pads, pokes, snapshots })
    }
}

/// Parts of a snapshot record.
pub struct Parts<'a> {
    pub regs: [u32; 18],
    pub ram: &'a [u8],
    pub vram: &'a [u8],
    pub cram: &'a [u8],
    pub vsram: &'a [u8],
    pub vdp_reg: &'a [u8],
    pub zram: &'a [u8],
}

pub fn parts(r: &[u8]) -> Parts<'_> {
    let mut regs = [0u32; 18];
    for (i, v) in regs.iter_mut().enumerate() {
        *v = be32(&r[i * 4..]);
    }
    let mut p = 72;
    let mut take = |n: usize| {
        let s = &r[p..p + n];
        p += n;
        s
    };
    let ram = take(0x10000);
    let vram = take(0x10000);
    let cram = take(128);
    let vsram = take(80);
    let vdp_reg = take(32);
    let zram = take(0x2000);
    Parts { regs, ram, vram, cram, vsram, vdp_reg, zram }
}

/// Puts the machine into the snapshot's state (the CPU about to execute
/// WaitVBlank).
pub fn load(m: &mut M, s: &Snapshot) {
    let p = parts(&s.data);
    m.d.copy_from_slice(&p.regs[..8]);
    m.a.copy_from_slice(&p.regs[8..16]);
    m.set_sr(p.regs[17]);
    m.ram.0.copy_from_slice(p.ram);
    m.vdp.vram.copy_from_slice(p.vram);
    for i in 0..64 {
        m.vdp.cram[i] = u16::from_be_bytes([p.cram[2 * i], p.cram[2 * i + 1]]);
    }
    for i in 0..40 {
        m.vdp.vsram[i] = u16::from_be_bytes([p.vsram[2 * i], p.vsram[2 * i + 1]]);
    }
    m.vdp.reg.copy_from_slice(p.vdp_reg);
    m.zram.copy_from_slice(p.zram);
    if let Some(s) = m.sound.as_mut() {
        s.chips.ram.copy_from_slice(p.zram);
    }
}

/// The machine's state in snapshot layout (registers as at WaitVBlank:
/// pc $0095B8).
pub fn capture(m: &M) -> Vec<u8> {
    let mut r = Vec::with_capacity(RECORD);
    for v in m.d.iter().chain(m.a.iter()) {
        r.extend_from_slice(&v.to_be_bytes());
    }
    r.extend_from_slice(&0x0095B8u32.to_be_bytes());
    r.extend_from_slice(&m.sr().to_be_bytes());
    r.extend_from_slice(&m.ram.0[..]);
    r.extend_from_slice(&m.vdp.vram[..]);
    for c in m.vdp.cram {
        r.extend_from_slice(&c.to_be_bytes());
    }
    for v in &m.vdp.vsram[..40] {
        r.extend_from_slice(&v.to_be_bytes());
    }
    r.extend_from_slice(&m.vdp.reg);
    match m.sound.as_ref() {
        Some(s) => r.extend_from_slice(&s.chips.ram[..]),
        None => r.extend_from_slice(&m.zram[..]),
    }
    r
}

/// RAM that depends on CPU timing, which the translated code does not
/// model: LagFrameCount ($FFF370, VBlanks during long loads) and the
/// stack below the stack pointer ($FC00 up to SP: dead data, e.g. the
/// return address an interrupt pushed, which depends on the instruction
/// it interrupted). `diff` leaves these out; `timing_diff` reports them.
pub fn timing_only(addr: usize, sp: u32) -> bool {
    (0xF370..0xF372).contains(&addr) || (0xFC00..(sp & 0xFFFF) as usize).contains(&addr)
}

/// Differences in timing-only RAM (see `timing_only`), as a count.
pub fn timing_diff(native: &[u8], original: &[u8]) -> usize {
    let (a, b) = (parts(native), parts(original));
    (0..0x10000).filter(|&i| timing_only(i, b.regs[15]) && a.ram[i] != b.ram[i]).count()
}

/// Differences between a machine state and a snapshot, as readable lines
/// (Z80 RAM excluded: the sound CPU is not run; timing-only RAM excluded,
/// see `timing_only`).
pub fn diff(native: &[u8], original: &[u8], limit: usize) -> Vec<String> {
    diff_with(native, original, limit, true)
}

/// `diff`, optionally without the CPU registers.
pub fn diff_with(native: &[u8], original: &[u8], limit: usize, regs: bool) -> Vec<String> {
    let (a, b) = (parts(native), parts(original));
    let sp = b.regs[15];
    let mut ram_a = a.ram.to_vec();
    for (i, v) in ram_a.iter_mut().enumerate() {
        if timing_only(i, sp) {
            *v = b.ram[i];
        }
    }
    let mut out = Vec::new();
    let names = ["d0", "d1", "d2", "d3", "d4", "d5", "d6", "d7", "a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "pc", "sr"];
    for i in (0..18).filter(|_| regs) {
        // the 68000 SR's unused bits and the trace bit are not modelled
        let (x, y) = if i == 17 { (a.regs[i] & 0xA71F, b.regs[i] & 0xA71F) } else { (a.regs[i], b.regs[i]) };
        if x != y {
            out.push(format!("{}: native {:08X} original {:08X}", names[i], x, y));
        }
    }
    let mut mem = |name: &str, x: &[u8], y: &[u8], base: u32| {
        let mut n = 0;
        let mut i = 0;
        while i < x.len() {
            if x[i] != y[i] {
                let start = i;
                while i < x.len() && x[i] != y[i] && i - start < 16 {
                    i += 1;
                }
                n += 1;
                if n <= limit {
                    out.push(format!(
                        "{name} ${:04X}: native {} original {}",
                        base + start as u32,
                        hex(&x[start..i]),
                        hex(&y[start..i])
                    ));
                }
            } else {
                i += 1;
            }
        }
        if n > limit {
            out.push(format!("{name}: {} more differing runs", n - limit));
        }
    };
    mem("RAM", &ram_a, b.ram, 0);
    mem("VRAM", a.vram, b.vram, 0);
    mem("CRAM", a.cram, b.cram, 0);
    mem("VSRAM", a.vsram, b.vsram, 0);
    mem("VDP reg", a.vdp_reg, b.vdp_reg, 0);
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// Pictures of the original (NAME.video, frame_snapshots.py --video):
/// (libretro frame, width, height, RGB565 pixels).
pub fn load_video(path: &Path) -> Result<Vec<(i32, usize, usize, Vec<u16>)>, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let f = be32(&data[pos..]) as i32;
        let w = u16::from_be_bytes([data[pos + 4], data[pos + 5]]) as usize;
        let h = u16::from_be_bytes([data[pos + 6], data[pos + 7]]) as usize;
        let zl = be32(&data[pos + 8..]) as usize;
        let raw = coi_modding::zip::inflate(&data[pos + 12 + 2..pos + 12 + zl - 4])
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let px = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        out.push((f, w, h, px));
        pos += 12 + zl;
    }
    Ok(out)
}

/// Compares a rendered frame (0x00RRGGBB, `render::MAX_W` wide) with the
/// original's RGB565 picture at the MD's 3-bit colour levels. Returns the
/// number of differing pixels.
pub fn picture_diff(native: &[u32], w: usize, h: usize, original: &[u16]) -> usize {
    let mut n = 0;
    for y in 0..h {
        for x in 0..w {
            let c = native[y * crate::render::MAX_W + x];
            let a = ((c >> 21) & 7, (c >> 13) & 7, (c >> 5) & 7);
            let o = original[y * w + x] as u32;
            let b = ((o >> 13) & 7, (o >> 8) & 7, (o >> 2) & 7);
            if a != b {
                n += 1;
            }
        }
    }
    n
}
