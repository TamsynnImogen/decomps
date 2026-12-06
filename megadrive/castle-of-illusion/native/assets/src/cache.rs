//! Cache of data derived from the ROM (decoded art, maps, ...).
//!
//! Layout: `<root>/<rom sha256[..16]>-v<FORMAT>/<name>` plus `<name>.sha256`.
//! An entry is used only if its stored hash matches its bytes; otherwise
//! (missing, damaged, edited) it is rebuilt from the ROM. A new FORMAT
//! version or a different ROM uses a fresh directory, so stale data is
//! never read. The cache holds the user's derived game data: it lives in a
//! per-user directory and is never part of the repository.

use crate::sha256::{hex, sha256};
use std::path::{Path, PathBuf};

/// Bump when any cached encoding changes.
pub const FORMAT: u32 = 1;

pub struct Cache {
    dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Cached,
    Built,
}

impl Cache {
    pub fn open(root: &Path, rom_sha256: &str) -> std::io::Result<Cache> {
        let dir = root.join(format!("{}-v{FORMAT}", &rom_sha256[..16]));
        std::fs::create_dir_all(&dir)?;
        Ok(Cache { dir })
    }

    /// Default root: $COI_CACHE, else $XDG_CACHE_HOME/coi, else ~/.cache/coi.
    pub fn default_root() -> PathBuf {
        if let Ok(p) = std::env::var("COI_CACHE") {
            return p.into();
        }
        if let Ok(p) = std::env::var("XDG_CACHE_HOME") {
            return Path::new(&p).join("coi");
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        Path::new(&home).join(".cache/coi")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The bytes stored under `name`, building and storing them if absent
    /// or invalid.
    pub fn get_or_build(
        &self,
        name: &str,
        build: impl FnOnce() -> Vec<u8>,
    ) -> std::io::Result<(Vec<u8>, Source)> {
        let data = self.dir.join(name);
        let sum = self.dir.join(format!("{name}.sha256"));
        if let (Ok(d), Ok(s)) = (std::fs::read(&data), std::fs::read_to_string(&sum)) {
            if hex(&sha256(&d)) == s.trim() {
                return Ok((d, Source::Cached));
            }
        }
        let d = build();
        if let Some(parent) = data.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&data, &d)?;
        std::fs::write(&sum, hex(&sha256(&d)))?;
        Ok((d, Source::Built))
    }

    /// Check every entry; returns the names whose bytes no longer match.
    pub fn validate(&self) -> std::io::Result<Vec<String>> {
        let mut bad = Vec::new();
        let mut stack = vec![self.dir.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d)? {
                let p = e?.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "sha256") {
                    let data = p.with_extension("");
                    let ok = std::fs::read(&data)
                        .map(|b| hex(&sha256(&b)) == std::fs::read_to_string(&p).unwrap_or_default().trim())
                        .unwrap_or(false);
                    if !ok {
                        bad.push(data.strip_prefix(&self.dir).unwrap().display().to_string());
                    }
                }
            }
        }
        bad.sort();
        Ok(bad)
    }

    /// Remove everything (the next use rebuilds).
    pub fn clear(&self) -> std::io::Result<()> {
        std::fs::remove_dir_all(&self.dir)?;
        std::fs::create_dir_all(&self.dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_reuse_detect_damage() {
        let root = std::env::temp_dir().join(format!("coi-cache-test-{}", std::process::id()));
        let c = Cache::open(&root, "0123456789abcdef0123").unwrap();
        let (d, s) = c.get_or_build("a/b.bin", || vec![1, 2, 3]).unwrap();
        assert_eq!((d.as_slice(), s), (&[1u8, 2, 3][..], Source::Built));
        let (_, s) = c.get_or_build("a/b.bin", || unreachable!()).unwrap();
        assert_eq!(s, Source::Cached);
        std::fs::write(c.dir().join("a/b.bin"), [9]).unwrap();
        assert_eq!(c.validate().unwrap(), vec!["a/b.bin".to_string()]);
        let (d, s) = c.get_or_build("a/b.bin", || vec![1, 2, 3]).unwrap();
        assert_eq!((d.len(), s), (3, Source::Built));
        assert!(c.validate().unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
