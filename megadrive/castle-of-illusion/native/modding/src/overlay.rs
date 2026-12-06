//! Asset overrides: which file wins for each logical asset path.
//!
//! Layers, lowest first: the base asset cache generated from the user's ROM,
//! then each mod in load order. The last layer providing a path wins. Every
//! path provided by more than one mod is reported as a conflict (not an
//! error: overriding is the point, but users should see it).
//!
//! Logical paths are normalised: forward slashes, no leading slash, no
//! `.`/`..` segments, no empty segments. Anything else is rejected so a mod
//! cannot address files outside its own directory.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Base,
    Mod(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathError(pub String);

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid asset path '{}'", self.0)
    }
}

impl std::error::Error for PathError {}

pub fn normalise(path: &str) -> Result<String, PathError> {
    let p = path.replace('\\', "/");
    if p.starts_with('/') || p.contains(':') {
        return Err(PathError(path.into()));
    }
    let mut out = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." | ".." => return Err(PathError(path.into())),
            s => out.push(s),
        }
    }
    Ok(out.join("/"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub path: String,
    /// Providers in load order; the last one wins.
    pub providers: Vec<String>,
    pub overrides_base: bool,
}

#[derive(Default, Debug)]
pub struct Overlay {
    winners: BTreeMap<String, Source>,
    providers: BTreeMap<String, Vec<String>>,
    base: std::collections::BTreeSet<String>,
}

impl Overlay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_base<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) -> Result<(), PathError> {
        for p in paths {
            let n = normalise(p)?;
            self.base.insert(n.clone());
            self.winners.entry(n).or_insert(Source::Base);
        }
        Ok(())
    }

    /// Add one mod's files. Call in load order.
    pub fn add_mod<'a>(
        &mut self,
        id: &str,
        paths: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), PathError> {
        for p in paths {
            let n = normalise(p)?;
            self.providers.entry(n.clone()).or_default().push(id.to_string());
            self.winners.insert(n, Source::Mod(id.to_string()));
        }
        Ok(())
    }

    pub fn lookup(&self, path: &str) -> Option<&Source> {
        normalise(path).ok().and_then(|n| self.winners.get(&n))
    }

    pub fn conflicts(&self) -> Vec<Conflict> {
        self.providers
            .iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(p, v)| Conflict {
                path: p.clone(),
                providers: v.clone(),
                overrides_base: self.base.contains(p),
            })
            .collect()
    }

    /// Paths where a mod replaces an original asset.
    pub fn base_overrides(&self) -> Vec<(&str, &Source)> {
        self.winners
            .iter()
            .filter(|(p, s)| self.base.contains(*p) && **s != Source::Base)
            .map(|(p, s)| (p.as_str(), s))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalisation() {
        assert_eq!(normalise("sprites\\mickey/walk.png").unwrap(), "sprites/mickey/walk.png");
        for bad in ["/etc/passwd", "../x", "a/../../x", "a//b", "c:/x", "a/./b", ""] {
            assert!(normalise(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn last_mod_wins_and_conflicts_reported() {
        let mut o = Overlay::new();
        o.add_base(["sprites/mickey.png", "audio/bgm01.ogg"]).unwrap();
        o.add_mod("hd.base", ["sprites/mickey.png", "ui/font.png"]).unwrap();
        o.add_mod("hd.mickey", ["sprites/mickey.png"]).unwrap();
        assert_eq!(o.lookup("sprites/mickey.png"), Some(&Source::Mod("hd.mickey".into())));
        assert_eq!(o.lookup("audio/bgm01.ogg"), Some(&Source::Base));
        assert_eq!(o.lookup("missing.png"), None);
        let c = o.conflicts();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].providers, vec!["hd.base", "hd.mickey"]);
        assert!(c[0].overrides_base);
        assert_eq!(o.base_overrides().len(), 1);
    }

    #[test]
    fn rejects_escaping_paths() {
        let mut o = Overlay::new();
        assert!(o.add_mod("evil", ["../../home/user/.ssh/id_rsa"]).is_err());
    }
}
