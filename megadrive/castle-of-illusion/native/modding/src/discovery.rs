//! Finding installed mods and the user's enable/disable profile.
//!
//! A mod is a directory containing `mod.json`. Archive support (zip) is
//! planned behind the same interface; see docs/modding.md.
//!
//! The profile is `profile.json` in the mods directory:
//! `{ "enabled": ["id.one", "id.two"] }`, order = user preference.

use crate::manifest::{Manifest, ManifestError};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct InstalledMod {
    pub manifest: Manifest,
    pub root: PathBuf,
    /// Asset paths relative to `root`, forward slashes, sorted; `mod.json`
    /// itself is excluded.
    pub files: Vec<String>,
}

#[derive(Debug)]
pub enum DiscoveryError {
    Io(PathBuf, std::io::Error),
    Manifest(PathBuf, ManifestError),
    Profile(PathBuf, serde_json::Error),
}

impl std::fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoveryError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            DiscoveryError::Manifest(p, e) => write!(f, "{}: {e}", p.display()),
            DiscoveryError::Profile(p, e) => write!(f, "{}: {e}", p.display()),
        }
    }
}

impl std::error::Error for DiscoveryError {}

/// Scan `dir` for mod directories. Broken mods are returned as errors next
/// to the good ones so one bad mod does not hide the rest.
pub fn scan(dir: &Path) -> (Vec<InstalledMod>, Vec<DiscoveryError>) {
    let mut mods = Vec::new();
    let mut errors = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return (mods, vec![DiscoveryError::Io(dir.into(), e)]),
    };
    let mut roots: Vec<PathBuf> =
        entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("mod.json").is_file()).collect();
    roots.sort();
    for root in roots {
        let mpath = root.join("mod.json");
        let text = match fs::read_to_string(&mpath) {
            Ok(t) => t,
            Err(e) => {
                errors.push(DiscoveryError::Io(mpath, e));
                continue;
            }
        };
        let manifest = match Manifest::parse(&text) {
            Ok(m) => m,
            Err(e) => {
                errors.push(DiscoveryError::Manifest(mpath, e));
                continue;
            }
        };
        let mut files = Vec::new();
        if let Err(e) = walk(&root, &root, &mut files) {
            errors.push(e);
            continue;
        }
        files.retain(|f| f != "mod.json");
        files.sort();
        mods.push(InstalledMod { manifest, root, files });
    }
    (mods, errors)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), DiscoveryError> {
    let rd = fs::read_dir(dir).map_err(|e| DiscoveryError::Io(dir.into(), e))?;
    for entry in rd {
        let entry = entry.map_err(|e| DiscoveryError::Io(dir.into(), e))?;
        let ft = entry.file_type().map_err(|e| DiscoveryError::Io(entry.path(), e))?;
        // Symlinks are skipped: they could point outside the mod.
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            walk(root, &p, out)?;
        } else if ft.is_file() {
            let rel = p.strip_prefix(root).unwrap();
            let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            out.push(parts.join("/"));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    #[serde(default)]
    pub enabled: Vec<String>,
}

impl Profile {
    pub fn load(path: &Path) -> Result<Profile, DiscoveryError> {
        match fs::read_to_string(path) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| DiscoveryError::Profile(path.into(), e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Profile::default()),
            Err(e) => Err(DiscoveryError::Io(path.into(), e)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), DiscoveryError> {
        let text = serde_json::to_string_pretty(self).expect("profile serialises");
        fs::write(path, text + "\n").map_err(|e| DiscoveryError::Io(path.into(), e))
    }

    /// Enable at the end of the order (highest priority); no-op if enabled.
    pub fn enable(&mut self, id: &str) {
        if !self.enabled.iter().any(|e| e == id) {
            self.enabled.push(id.to_string());
        }
    }

    pub fn disable(&mut self, id: &str) {
        self.enabled.retain(|e| e != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("coi-modding-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn scans_good_and_reports_bad() {
        let d = tmpdir("scan");
        fs::create_dir_all(d.join("good/sprites")).unwrap();
        fs::write(d.join("good/mod.json"), r#"{"id":"good.mod","name":"G","version":"1.0.0"}"#).unwrap();
        fs::write(d.join("good/sprites/a.png"), b"x").unwrap();
        fs::create_dir_all(d.join("bad")).unwrap();
        fs::write(d.join("bad/mod.json"), r#"{"id":"BAD","name":"B","version":"1.0.0"}"#).unwrap();
        fs::create_dir_all(d.join("not-a-mod")).unwrap();

        let (mods, errs) = scan(&d);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].files, vec!["sprites/a.png"]);
        assert_eq!(errs.len(), 1);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn profile_round_trip() {
        let d = tmpdir("profile");
        let p = d.join("profile.json");
        let mut prof = Profile::load(&p).unwrap();
        assert!(prof.enabled.is_empty());
        prof.enable("a.mod");
        prof.enable("b.mod");
        prof.enable("a.mod");
        prof.disable("b.mod");
        prof.save(&p).unwrap();
        assert_eq!(Profile::load(&p).unwrap().enabled, vec!["a.mod"]);
        fs::remove_dir_all(&d).unwrap();
    }
}
