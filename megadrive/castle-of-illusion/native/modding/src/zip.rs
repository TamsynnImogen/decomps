//! Minimal zip reader for mod archives: stored and deflate entries, CRC-32
//! checked. Not supported (reported as errors, never guessed): encryption,
//! zip64, multi-disk archives, other compression methods.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipError(pub String);

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ZipError {}

fn err<T>(m: impl Into<String>) -> Result<T, ZipError> {
    Err(ZipError(m.into()))
}

#[derive(Debug, Clone)]
struct Entry {
    method: u16,
    crc: u32,
    csize: usize,
    usize_: usize,
    local: usize,
}

/// An archive held in memory, indexed by entry name.
pub struct Zip {
    data: Vec<u8>,
    entries: BTreeMap<String, Entry>,
}

fn u16le(d: &[u8], p: usize) -> Result<u16, ZipError> {
    d.get(p..p + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| ZipError("truncated".into()))
}
fn u32le(d: &[u8], p: usize) -> Result<u32, ZipError> {
    d.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| ZipError("truncated".into()))
}

impl Zip {
    pub fn parse(data: Vec<u8>) -> Result<Zip, ZipError> {
        // End of central directory: last occurrence, comment up to 64 KiB.
        let min = data.len().saturating_sub(22 + 0xFFFF);
        let eocd = (min..=data.len().saturating_sub(22))
            .rev()
            .find(|&p| data[p..p + 4] == [0x50, 0x4B, 0x05, 0x06])
            .ok_or_else(|| ZipError("not a zip (no end of central directory)".into()))?;
        if u16le(&data, eocd + 4)? != 0 || u16le(&data, eocd + 6)? != 0 {
            return err("multi-disk zip not supported");
        }
        let count = u16le(&data, eocd + 10)? as usize;
        let cd_off = u32le(&data, eocd + 16)?;
        if cd_off == 0xFFFF_FFFF || count == 0xFFFF {
            return err("zip64 not supported");
        }
        let mut p = cd_off as usize;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            if u32le(&data, p)? != 0x0201_4B50 {
                return err("bad central directory entry");
            }
            let flags = u16le(&data, p + 8)?;
            let method = u16le(&data, p + 10)?;
            let crc = u32le(&data, p + 16)?;
            let csize = u32le(&data, p + 20)?;
            let usz = u32le(&data, p + 24)?;
            let nlen = u16le(&data, p + 28)? as usize;
            let xlen = u16le(&data, p + 30)? as usize;
            let clen = u16le(&data, p + 32)? as usize;
            let local = u32le(&data, p + 42)?;
            let name = data.get(p + 46..p + 46 + nlen).ok_or_else(|| ZipError("truncated name".into()))?;
            let name = String::from_utf8_lossy(name).into_owned();
            if flags & 1 != 0 {
                return err(format!("{name}: encrypted entries not supported"));
            }
            if csize == 0xFFFF_FFFF || usz == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
                return err(format!("{name}: zip64 not supported"));
            }
            if !name.ends_with('/') {
                entries.insert(name, Entry { method, crc, csize: csize as usize, usize_: usz as usize, local: local as usize });
            }
            p += 46 + nlen + xlen + clen;
        }
        Ok(Zip { data, entries })
    }

    /// File names (directories excluded), sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>, ZipError> {
        let e = self.entries.get(name).ok_or_else(|| ZipError(format!("{name}: not in archive")))?;
        if u32le(&self.data, e.local)? != 0x0403_4B50 {
            return err(format!("{name}: bad local header"));
        }
        let start = e.local + 30 + u16le(&self.data, e.local + 26)? as usize + u16le(&self.data, e.local + 28)? as usize;
        let raw = self.data.get(start..start + e.csize).ok_or_else(|| ZipError(format!("{name}: truncated data")))?;
        let out = match e.method {
            0 => raw.to_vec(),
            8 => inflate(raw).map_err(|m| ZipError(format!("{name}: {m}")))?,
            m => return err(format!("{name}: compression method {m} not supported")),
        };
        if out.len() != e.usize_ {
            return err(format!("{name}: size {} != {}", out.len(), e.usize_));
        }
        if crc32(&out) != e.crc {
            return err(format!("{name}: CRC mismatch"));
        }
        Ok(out)
    }
}

pub fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in d {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

// ------------------------------------------------------------------ inflate

struct In<'a> {
    d: &'a [u8],
    pos: usize,
    bit: u32,
}

impl In<'_> {
    fn bits(&mut self, n: u32) -> Result<u32, &'static str> {
        let mut v = 0;
        for i in 0..n {
            let b = *self.d.get(self.pos).ok_or("unexpected end of deflate data")?;
            v |= u32::from((b >> self.bit) & 1) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
}

/// Canonical Huffman decoder: counts per length and symbols in code order.
struct Huff {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Result<Huff, &'static str> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + count[i - 1];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[usize::from(offs[usize::from(l)])] = s as u16;
                offs[usize::from(l)] += 1;
            }
        }
        Ok(Huff { count, symbol })
    }

    fn decode(&self, inp: &mut In) -> Result<u16, &'static str> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= inp.bits(1)? as i32;
            let c = i32::from(self.count[len]);
            if code - c < first {
                return Ok(self.symbol[(index + (code - first)) as usize]);
            }
            index += c;
            first += c;
            first <<= 1;
            code <<= 1;
        }
        Err("bad Huffman code")
    }
}

const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Raw DEFLATE (RFC 1951) decoder.
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut inp = In { d: data, pos: 0, bit: 0 };
    let mut out = Vec::new();
    loop {
        let last = inp.bits(1)?;
        match inp.bits(2)? {
            0 => {
                if inp.bit != 0 {
                    inp.bit = 0;
                    inp.pos += 1;
                }
                let p = inp.pos;
                let len = u16::from_le_bytes([*data.get(p).ok_or("eof")?, *data.get(p + 1).ok_or("eof")?]);
                let nlen = u16::from_le_bytes([*data.get(p + 2).ok_or("eof")?, *data.get(p + 3).ok_or("eof")?]);
                if len != !nlen {
                    return Err("stored block length check failed");
                }
                let b = data.get(p + 4..p + 4 + usize::from(len)).ok_or("eof")?;
                out.extend_from_slice(b);
                inp.pos = p + 4 + usize::from(len);
            }
            1 => {
                let mut l = [0u8; 288];
                l[..144].fill(8);
                l[144..256].fill(9);
                l[256..280].fill(7);
                l[280..].fill(8);
                codes(&mut inp, &mut out, &Huff::new(&l)?, &Huff::new(&[5u8; 30])?)?;
            }
            2 => {
                let hlit = inp.bits(5)? as usize + 257;
                let hdist = inp.bits(5)? as usize + 1;
                let hclen = inp.bits(4)? as usize + 4;
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(hclen) {
                    cl[o] = inp.bits(3)? as u8;
                }
                let clh = Huff::new(&cl)?;
                let mut lens = Vec::with_capacity(hlit + hdist);
                while lens.len() < hlit + hdist {
                    let s = clh.decode(&mut inp)?;
                    match s {
                        0..=15 => lens.push(s as u8),
                        16 => {
                            let prev = *lens.last().ok_or("repeat with no previous length")?;
                            for _ in 0..3 + inp.bits(2)? {
                                lens.push(prev);
                            }
                        }
                        17 => lens.extend(std::iter::repeat(0).take(3 + inp.bits(3)? as usize)),
                        _ => lens.extend(std::iter::repeat(0).take(11 + inp.bits(7)? as usize)),
                    }
                }
                if lens.len() > hlit + hdist {
                    return Err("code lengths overrun");
                }
                codes(&mut inp, &mut out, &Huff::new(&lens[..hlit])?, &Huff::new(&lens[hlit..])?)?;
            }
            _ => return Err("invalid block type"),
        }
        if last == 1 {
            return Ok(out);
        }
    }
}

fn codes(inp: &mut In, out: &mut Vec<u8>, lit: &Huff, dist: &Huff) -> Result<(), &'static str> {
    loop {
        let s = lit.decode(inp)?;
        if s < 256 {
            out.push(s as u8);
        } else if s == 256 {
            return Ok(());
        } else {
            let i = usize::from(s - 257);
            if i >= 29 {
                return Err("bad length symbol");
            }
            let len = usize::from(LBASE[i]) + inp.bits(u32::from(LEXT[i]))? as usize;
            let d = usize::from(dist.decode(inp)?);
            if d >= 30 {
                return Err("bad distance symbol");
            }
            let dist = usize::from(DBASE[d]) + inp.bits(u32::from(DEXT[d]))? as usize;
            if dist > out.len() {
                return Err("distance too far back");
            }
            let start = out.len() - dist;
            for k in 0..len {
                out.push(out[start + k]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made with Python's zipfile (deflate) and checked with `unzip -t`:
    // mod.json, assets/hello.txt (deflated, 600 bytes of a repeated line).
    const SAMPLE: &[u8] = include_bytes!("../tests/data/sample_mod.zip");

    #[test]
    fn inflate_dynamic_and_stored_blocks() {
        // zlib level 9 raw deflate of generated text (dynamic Huffman) and
        // level 0 (stored), made with Python's zlib.
        let d = inflate(include_bytes!("../tests/data/dynamic.deflate")).unwrap();
        assert_eq!(d, include_bytes!("../tests/data/dynamic.txt"));
        let s = inflate(include_bytes!("../tests/data/stored.deflate")).unwrap();
        assert_eq!(s, b"stored block test ".repeat(10));
    }

    #[test]
    fn crc_known() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn reads_sample() {
        let z = Zip::parse(SAMPLE.to_vec()).unwrap();
        let names: Vec<&str> = z.names().collect();
        assert_eq!(names, ["assets/hello.txt", "mod.json"]);
        let hello = z.read("assets/hello.txt").unwrap();
        assert_eq!(hello, b"hello from a zipped mod\n".repeat(25));
        assert!(String::from_utf8(z.read("mod.json").unwrap()).unwrap().contains("\"zip.sample\""));
    }

    #[test]
    fn rejects_damage() {
        let z = Zip::parse(SAMPLE.to_vec()).unwrap();
        let e = z.entries["assets/hello.txt"].clone();
        let start = e.local + 30 + u16le(SAMPLE, e.local + 26).unwrap() as usize + u16le(SAMPLE, e.local + 28).unwrap() as usize;
        let mut d = SAMPLE.to_vec();
        d[start + e.csize / 2] ^= 0x55;
        let z = Zip::parse(d).unwrap();
        assert!(z.read("assets/hello.txt").is_err(), "damage detected (CRC, size or stream error)");
        assert!(z.read("mod.json").is_ok());
        assert!(Zip::parse(b"not a zip at all, definitely not".to_vec()).is_err());
    }
}
