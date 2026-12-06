//! `mod.json`: the manifest every mod directory or archive carries.
//!
//! ```json
//! {
//!   "id": "example.hd-mickey",
//!   "name": "HD Mickey",
//!   "version": "1.0.0",
//!   "engine": "^0.1",
//!   "authors": ["someone"],
//!   "description": "Replacement player sprites.",
//!   "dependencies": [{ "id": "example.hd-base", "version": "^1.0" }],
//!   "optional_dependencies": [],
//!   "conflicts": ["other.mickey-recolour"],
//!   "load_after": ["example.palette-fix"],
//!   "load_before": [],
//!   "gameplay_affecting": false
//! }
//! ```
//!
//! Ids are lowercase reverse-domain-ish strings: `[a-z0-9_.-]`, 3..64 chars,
//! starting with a letter. `gameplay_affecting` must be true for any mod
//! that changes simulation data (collision, object definitions, balance);
//! replays and regression comparisons record which such mods were active.

use crate::version::{Version, VersionReq};
use serde::Deserialize;
use std::fmt;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    #[serde(default = "VersionReq::any")]
    pub version: VersionReq,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: Version,
    /// Engine versions this mod supports.
    #[serde(default = "VersionReq::any")]
    pub engine: VersionReq,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub optional_dependencies: Vec<Dependency>,
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub load_after: Vec<String>,
    #[serde(default)]
    pub load_before: Vec<String>,
    #[serde(default)]
    pub gameplay_affecting: bool,
}

#[derive(Debug)]
pub enum ManifestError {
    Json(serde_json::Error),
    BadId(String),
    SelfReference(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Json(e) => write!(f, "mod.json: {e}"),
            ManifestError::BadId(id) => write!(f, "invalid mod id '{id}'"),
            ManifestError::SelfReference(id) => {
                write!(f, "mod '{id}' lists itself as a dependency, conflict or ordering constraint")
            }
        }
    }
}

impl std::error::Error for ManifestError {}

pub fn valid_id(id: &str) -> bool {
    let len_ok = (3..=64).contains(&id.len());
    let first_ok = id.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    let chars_ok = id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'));
    len_ok && first_ok && chars_ok
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Manifest, ManifestError> {
        let m: Manifest = serde_json::from_str(json).map_err(ManifestError::Json)?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        let refs = self
            .dependencies
            .iter()
            .chain(&self.optional_dependencies)
            .map(|d| &d.id)
            .chain(&self.conflicts)
            .chain(&self.load_after)
            .chain(&self.load_before);
        for id in std::iter::once(&self.id).chain(refs.clone()) {
            if !valid_id(id) {
                return Err(ManifestError::BadId(id.clone()));
            }
        }
        if refs.into_iter().any(|r| r == &self.id) {
            return Err(ManifestError::SelfReference(self.id.clone()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_manifest() {
        let m = Manifest::parse(
            r#"{"id":"example.hd-mickey","name":"HD Mickey","version":"1.0.0",
                "engine":"^0.1","dependencies":[{"id":"example.base","version":"^1.0"}],
                "conflicts":["other.recolour"],"gameplay_affecting":false}"#,
        )
        .unwrap();
        assert_eq!(m.version, Version::new(1, 0, 0));
        assert_eq!(m.dependencies[0].id, "example.base");
        assert!(m.engine.matches(Version::new(0, 1, 5)));
    }

    #[test]
    fn minimal_manifest_defaults() {
        let m = Manifest::parse(r#"{"id":"abc","name":"A","version":"0.1.0"}"#).unwrap();
        assert!(m.dependencies.is_empty());
        assert!(!m.gameplay_affecting);
    }

    #[test]
    fn rejects_bad_ids_unknown_fields_and_self_refs() {
        assert!(matches!(
            Manifest::parse(r#"{"id":"Bad Id","name":"x","version":"1.0.0"}"#),
            Err(ManifestError::BadId(_))
        ));
        assert!(matches!(
            Manifest::parse(r#"{"id":"abc","name":"x","version":"1.0.0","typo":1}"#),
            Err(ManifestError::Json(_))
        ));
        assert!(matches!(
            Manifest::parse(r#"{"id":"abc","name":"x","version":"1.0.0","load_after":["abc"]}"#),
            Err(ManifestError::SelfReference(_))
        ));
    }
}
