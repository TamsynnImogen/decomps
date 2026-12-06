//! Input recordings and behavioural comparison.
//!
//! A recording is the per-frame controller state plus enough metadata to
//! know what it was recorded against. Replaying it through the simulation
//! and comparing per-frame snapshots against a reference run (another build
//! of the engine, or values captured from the original game in an emulator)
//! finds the **earliest frame** at which behaviour diverges.
//!
//! File format (little-endian, version 1):
//!   magic   b"COIR"
//!   version u16
//!   rate    u8      0 = NTSC, 1 = PAL
//!   flags   u8      reserved, 0
//!   rom     [u8;32] SHA-256 of the ROM the recording targets
//!   start   u32     start-point id (0 = power on)
//!   frames  u32     total frame count
//!   runs    u32     number of (count u32, buttons u16) runs follow

use crate::input::Buttons;

const MAGIC: &[u8; 4] = b"COIR";
const VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Ntsc,
    Pal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    pub region: Region,
    pub rom_sha256: [u8; 32],
    pub start_point: u32,
    pub frames: Vec<Buttons>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplayError {
    BadMagic,
    UnsupportedVersion(u16),
    Truncated,
    BadRegion(u8),
    FrameCountMismatch { header: u32, runs: u64 },
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ReplayError {}

impl Recording {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.push(match self.region {
            Region::Ntsc => 0,
            Region::Pal => 1,
        });
        out.push(0);
        out.extend_from_slice(&self.rom_sha256);
        out.extend_from_slice(&self.start_point.to_le_bytes());
        out.extend_from_slice(&(self.frames.len() as u32).to_le_bytes());
        let runs = run_lengths(&self.frames);
        out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
        for (count, b) in runs {
            out.extend_from_slice(&count.to_le_bytes());
            out.extend_from_slice(&b.0.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(data: &[u8]) -> Result<Recording, ReplayError> {
        let mut r = Reader { data, pos: 0 };
        if r.take(4)? != MAGIC {
            return Err(ReplayError::BadMagic);
        }
        let version = r.u16()?;
        if version != VERSION {
            return Err(ReplayError::UnsupportedVersion(version));
        }
        let region = match r.u8()? {
            0 => Region::Ntsc,
            1 => Region::Pal,
            x => return Err(ReplayError::BadRegion(x)),
        };
        r.u8()?;
        let mut rom_sha256 = [0u8; 32];
        rom_sha256.copy_from_slice(r.take(32)?);
        let start_point = r.u32()?;
        let frame_count = r.u32()?;
        let runs = r.u32()?;
        let mut frames = Vec::with_capacity(frame_count as usize);
        let mut total: u64 = 0;
        for _ in 0..runs {
            let count = r.u32()?;
            let b = Buttons(r.u16()?);
            total += count as u64;
            if total > frame_count as u64 {
                return Err(ReplayError::FrameCountMismatch { header: frame_count, runs: total });
            }
            frames.extend(std::iter::repeat(b).take(count as usize));
        }
        if total != frame_count as u64 {
            return Err(ReplayError::FrameCountMismatch { header: frame_count, runs: total });
        }
        Ok(Recording { region, rom_sha256, start_point, frames })
    }
}

fn run_lengths(frames: &[Buttons]) -> Vec<(u32, Buttons)> {
    let mut runs: Vec<(u32, Buttons)> = Vec::new();
    for &b in frames {
        match runs.last_mut() {
            Some((n, prev)) if *prev == b && *n < u32::MAX => *n += 1,
            _ => runs.push((1, b)),
        }
    }
    runs
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ReplayError> {
        let end = self.pos.checked_add(n).ok_or(ReplayError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(ReplayError::Truncated)?;
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, ReplayError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ReplayError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, ReplayError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
}

/// Named values observed at the end of one frame (player x, camera y,
/// RNG seed, ...). Field order must be the same in both runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub fields: Vec<(String, i64)>,
}

impl Snapshot {
    pub fn with(mut self, name: &str, value: i64) -> Self {
        self.fields.push((name.to_string(), value));
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Divergence {
    /// A field differs at `frame` (the first one, in field order).
    Value { frame: usize, field: String, expected: i64, actual: i64 },
    /// The two runs record different fields at `frame`.
    Shape { frame: usize },
    /// One run ended early; frames before `frame` matched.
    Length { frame: usize, expected_len: usize, actual_len: usize },
}

/// Earliest divergence between a reference run and a candidate run.
pub fn first_divergence(expected: &[Snapshot], actual: &[Snapshot]) -> Option<Divergence> {
    for (frame, (e, a)) in expected.iter().zip(actual).enumerate() {
        if e.fields.len() != a.fields.len() {
            return Some(Divergence::Shape { frame });
        }
        for ((en, ev), (an, av)) in e.fields.iter().zip(&a.fields) {
            if en != an {
                return Some(Divergence::Shape { frame });
            }
            if ev != av {
                return Some(Divergence::Value {
                    frame,
                    field: en.clone(),
                    expected: *ev,
                    actual: *av,
                });
            }
        }
    }
    if expected.len() != actual.len() {
        return Some(Divergence::Length {
            frame: expected.len().min(actual.len()),
            expected_len: expected.len(),
            actual_len: actual.len(),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Recording {
        let mut frames = vec![Buttons::NONE; 100];
        frames.extend(vec![Buttons::RIGHT; 50]);
        frames.extend(vec![Buttons::RIGHT.union(Buttons::C); 3]);
        Recording { region: Region::Ntsc, rom_sha256: [7; 32], start_point: 0, frames }
    }

    #[test]
    fn round_trip() {
        let r = sample();
        let bytes = r.to_bytes();
        assert_eq!(Recording::from_bytes(&bytes).unwrap(), r);
        // 3 runs only.
        assert_eq!(bytes.len(), 4 + 2 + 1 + 1 + 32 + 4 + 4 + 4 + 3 * 6);
    }

    #[test]
    fn rejects_corruption() {
        let mut bytes = sample().to_bytes();
        bytes[0] = b'X';
        assert_eq!(Recording::from_bytes(&bytes), Err(ReplayError::BadMagic));
        let bytes = sample().to_bytes();
        assert_eq!(Recording::from_bytes(&bytes[..bytes.len() - 1]), Err(ReplayError::Truncated));
    }

    #[test]
    fn finds_earliest_divergence() {
        let run = |bad_frame: usize| -> Vec<Snapshot> {
            (0..10)
                .map(|f| {
                    let x = if f >= bad_frame { f as i64 + 1 } else { f as i64 };
                    Snapshot::default().with("seed", 1).with("player_x", x)
                })
                .collect()
        };
        assert_eq!(first_divergence(&run(99), &run(99)), None);
        assert_eq!(
            first_divergence(&run(99), &run(4)),
            Some(Divergence::Value { frame: 4, field: "player_x".into(), expected: 4, actual: 5 })
        );
        let short: Vec<_> = run(99).into_iter().take(6).collect();
        assert_eq!(
            first_divergence(&run(99), &short),
            Some(Divergence::Length { frame: 6, expected_len: 10, actual_len: 6 })
        );
    }
}
