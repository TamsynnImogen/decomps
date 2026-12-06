//! The user's ROM: located, read and identified by SHA-256. The engine
//! never ships or caches the ROM itself; only data derived from it.

use crate::sha256::{hex, sha256};
use std::path::{Path, PathBuf};

/// Images the asset decoders are verified against.
pub const KNOWN: &[(&str, &str)] = &[(
    "2d535ff7eda650a64a9093ba6fabf8d5ac87801b898a76b591db41a1c8e47c4f",
    "usa-europe-rev00",
)];

pub const DEFAULT_NAME: &str = "Castle of Illusion Starring Mickey Mouse (USA, Europe).md";

#[derive(Debug)]
pub enum RomError {
    NotFound(Vec<PathBuf>),
    Io(PathBuf, std::io::Error),
    Unknown { path: PathBuf, sha256: String },
}

impl std::fmt::Display for RomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RomError::NotFound(p) => write!(f, "ROM not found (looked at {p:?}; set COI_ROM)"),
            RomError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            RomError::Unknown { path, sha256 } => write!(
                f,
                "{}: unrecognised image (sha256 {sha256}); only {} is supported",
                path.display(),
                KNOWN[0].1
            ),
        }
    }
}
impl std::error::Error for RomError {}

pub struct Rom {
    pub path: PathBuf,
    pub data: Vec<u8>,
    pub sha256: String,
    pub revision: &'static str,
}

impl Rom {
    /// Explicit path, then $COI_ROM, then the default file name in `search`.
    pub fn locate(explicit: Option<&Path>, search: &[&Path]) -> Result<Rom, RomError> {
        let mut tried = Vec::new();
        let mut cands: Vec<PathBuf> = Vec::new();
        if let Some(p) = explicit {
            cands.push(p.to_path_buf());
        }
        if let Ok(p) = std::env::var("COI_ROM") {
            cands.push(PathBuf::from(p));
        }
        for d in search {
            cands.push(d.join(DEFAULT_NAME));
        }
        for p in cands {
            if p.is_file() {
                return Rom::load(&p);
            }
            tried.push(p);
        }
        Err(RomError::NotFound(tried))
    }

    pub fn load(path: &Path) -> Result<Rom, RomError> {
        let data = std::fs::read(path).map_err(|e| RomError::Io(path.into(), e))?;
        let sha = hex(&sha256(&data));
        match KNOWN.iter().find(|(h, _)| *h == sha) {
            Some((_, rev)) => Ok(Rom { path: path.into(), data, sha256: sha, revision: rev }),
            None => Err(RomError::Unknown { path: path.into(), sha256: sha }),
        }
    }

    pub fn u16(&self, a: usize) -> u16 {
        u16::from_be_bytes([self.data[a], self.data[a + 1]])
    }

    pub fn u32(&self, a: usize) -> u32 {
        u32::from_be_bytes(self.data[a..a + 4].try_into().unwrap())
    }
}
