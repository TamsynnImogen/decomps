//! Nemesis (tile art) and Enigma (tilemaps), ported from
//! tools/assets/compression.py, which was checked by running the game's
//! own routines (NemesisDecToVDP $07FBAE / NemesisDecToRAM $07FBC0,
//! EnigmaDec $07FCEE). The Rust ports are checked against that code's
//! output for every block in the asset inventory (tests/decode_all.rs).

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    PastEnd,
    NoNemesisCode(usize),
    EnigmaIndexWidth(i32),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DecodeError {}

/// MSB-first bit reader.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Bits { data, pos, bit: 0 }
    }

    fn read(&mut self, n: u32) -> Result<u32, DecodeError> {
        let mut v = 0;
        for _ in 0..n {
            let byte = *self.data.get(self.pos).ok_or(DecodeError::PastEnd)?;
            v = v << 1 | (u32::from(byte) >> (7 - self.bit)) & 1;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }

    fn peek(&mut self, n: u32) -> Result<u32, DecodeError> {
        let save = (self.pos, self.bit);
        let v = self.read(n);
        (self.pos, self.bit) = save;
        v
    }

    /// Bytes touched so far (a partly read byte counts).
    fn end(&self) -> usize {
        self.pos + usize::from(self.bit != 0)
    }
}

fn byte(data: &[u8], p: usize) -> Result<u8, DecodeError> {
    data.get(p).copied().ok_or(DecodeError::PastEnd)
}

/// Decode Nemesis data at `offset`: (4bpp tiles, bytes consumed).
pub fn nemesis(data: &[u8], offset: usize) -> Result<(Vec<u8>, usize), DecodeError> {
    let mut p = offset;
    let header = u16::from_be_bytes([byte(data, p)?, byte(data, p + 1)?]);
    p += 2;
    let xor_mode = header & 0x8000 != 0;
    let total = usize::from(header & 0x7FFF) * 8 * 4;

    // codes[length][code] = (nibble, run) for lengths 1..=8.
    let mut codes = vec![[None::<(u8, u8)>; 256]; 9];
    let mut nibble = 0u8;
    let mut b = byte(data, p)?;
    p += 1;
    while b != 0xFF {
        if b & 0x80 != 0 {
            nibble = b & 0x0F;
            b = byte(data, p)?;
            p += 1;
            continue;
        }
        let length = usize::from(b & 0x0F);
        let run = (b & 0x70) >> 4;
        let code = byte(data, p)?;
        p += 1;
        if length <= 8 {
            codes[length][usize::from(code)] = Some((nibble, run));
        }
        b = byte(data, p)?;
        p += 1;
    }

    let mut bits = Bits::new(data, p);
    let mut out = Vec::with_capacity(total);
    let (mut row, mut prev, mut in_row) = (0u32, 0u32, 0u32);
    while out.len() < total {
        let (n, run) = if bits.peek(6)? == 0x3F {
            bits.read(6)?;
            let run = bits.read(3)? as u8;
            (bits.read(4)? as u8, run)
        } else {
            let mut found = None;
            for length in 1..=8u32 {
                if let Some(e) = codes[length as usize][bits.peek(length)? as usize] {
                    bits.read(length)?;
                    found = Some(e);
                    break;
                }
            }
            found.ok_or(DecodeError::NoNemesisCode(bits.pos))?
        };
        for _ in 0..=run {
            row = row << 4 | u32::from(n);
            in_row += 1;
            if in_row == 8 {
                let value = if xor_mode { row ^ prev } else { row };
                prev = value;
                out.extend_from_slice(&value.to_be_bytes());
                row = 0;
                in_row = 0;
            }
            if out.len() >= total {
                break;
            }
        }
    }
    Ok((out, bits.end() - offset))
}

/// Decode Enigma data at `offset` with the caller's base tile word:
/// (map words, bytes consumed as the ROM leaves a0: word aligned).
pub fn enigma(data: &[u8], offset: usize, base: u16) -> Result<(Vec<u16>, usize), DecodeError> {
    let p = offset;
    let index_bits = i32::from(byte(data, p)? as i8);
    let flags = byte(data, p + 1)? & 0x1F;
    let w = |a| -> Result<u16, DecodeError> { Ok(u16::from_be_bytes([byte(data, a)?, byte(data, a + 1)?])) };
    let mut inc = w(p + 2)?.wrapping_add(base);
    let common = w(p + 4)?.wrapping_add(base);
    let mut bits = Bits::new(data, p + 6);
    let mut out = Vec::new();

    let inline = |bits: &mut Bits| -> Result<u16, DecodeError> {
        let mut d3 = base;
        if flags & 0x10 != 0 && bits.read(1)? != 0 {
            d3 |= 0x8000;
        }
        if flags & 0x08 != 0 && bits.read(1)? != 0 {
            d3 = d3.wrapping_add(0x4000);
        }
        if flags & 0x04 != 0 && bits.read(1)? != 0 {
            d3 = d3.wrapping_add(0x2000);
        }
        if flags & 0x02 != 0 && bits.read(1)? != 0 {
            d3 |= 0x1000;
        }
        if flags & 0x01 != 0 && bits.read(1)? != 0 {
            d3 |= 0x0800;
        }
        if !(1..=16).contains(&index_bits) {
            return Err(DecodeError::EnigmaIndexWidth(index_bits));
        }
        Ok((bits.read(index_bits as u32)? as u16).wrapping_add(d3))
    };

    loop {
        let op = if bits.peek(1)? == 0 { bits.read(2)? } else { bits.read(3)? };
        let count = bits.read(4)?;
        match op {
            0 => {
                for _ in 0..=count {
                    out.push(inc);
                    inc = inc.wrapping_add(1);
                }
            }
            1 => out.extend(std::iter::repeat(common).take(count as usize + 1)),
            4 => {
                let v = inline(&mut bits)?;
                out.extend(std::iter::repeat(v).take(count as usize + 1));
            }
            5 | 6 => {
                let mut v = inline(&mut bits)?;
                for _ in 0..=count {
                    out.push(v);
                    v = if op == 5 { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                }
            }
            _ => {
                if count == 0xF {
                    break;
                }
                for _ in 0..=count {
                    out.push(inline(&mut bits)?);
                }
            }
        }
    }
    let mut end = bits.end();
    end += end & 1;
    Ok((out, end - offset))
}
