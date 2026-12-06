//! Minimal semantic versions and requirements (no pre-release tags).
//!
//! Requirement syntax, comma-separated clauses that must all hold:
//!   `*`          any
//!   `1.2.3`      `=1.2.3` exact
//!   `>=1.2`      `>`, `<`, `<=` likewise (missing parts are 0)
//!   `^1.2`       compatible: >=1.2.0, <2.0.0 (for 0.x: <0.(x+1).0)
//!   `~1.2`       patch updates: >=1.2.0, <1.3.0

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Version { major, minor, patch }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionError(pub String);

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid version '{}'", self.0)
    }
}

impl std::error::Error for VersionError {}

/// Parses 1, 2 or 3 dot-separated numbers; missing parts are zero.
fn parse_partial(s: &str) -> Result<(Version, usize), VersionError> {
    let parts: Vec<&str> = s.trim().split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(VersionError(s.into()));
    }
    let mut n = [0u32; 3];
    for (i, p) in parts.iter().enumerate() {
        n[i] = p.parse().map_err(|_| VersionError(s.into()))?;
    }
    Ok((Version::new(n[0], n[1], n[2]), parts.len()))
}

impl FromStr for Version {
    type Err = VersionError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match parse_partial(s)? {
            (v, 3) => Ok(v),
            _ => Err(VersionError(s.into())),
        }
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    clauses: Vec<(Op, Version)>,
    text: String,
}

impl VersionReq {
    pub fn any() -> Self {
        VersionReq { clauses: vec![], text: "*".into() }
    }

    pub fn matches(&self, v: Version) -> bool {
        self.clauses.iter().all(|&(op, c)| match op {
            Op::Eq => v == c,
            Op::Gt => v > c,
            Op::Ge => v >= c,
            Op::Lt => v < c,
            Op::Le => v <= c,
        })
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl FromStr for VersionReq {
    type Err = VersionError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut clauses = Vec::new();
        for raw in s.split(',') {
            let c = raw.trim();
            if c == "*" || c.is_empty() {
                continue;
            }
            let (op, rest) = if let Some(r) = c.strip_prefix(">=") {
                ("ge", r)
            } else if let Some(r) = c.strip_prefix("<=") {
                ("le", r)
            } else if let Some(r) = c.strip_prefix('>') {
                ("gt", r)
            } else if let Some(r) = c.strip_prefix('<') {
                ("lt", r)
            } else if let Some(r) = c.strip_prefix('=') {
                ("eq", r)
            } else if let Some(r) = c.strip_prefix('^') {
                ("caret", r)
            } else if let Some(r) = c.strip_prefix('~') {
                ("tilde", r)
            } else {
                ("eq", c)
            };
            let (v, n) = parse_partial(rest).map_err(|_| VersionError(s.into()))?;
            match op {
                "ge" => clauses.push((Op::Ge, v)),
                "le" => clauses.push((Op::Le, v)),
                "gt" => clauses.push((Op::Gt, v)),
                "lt" => clauses.push((Op::Lt, v)),
                "eq" if n == 3 => clauses.push((Op::Eq, v)),
                "eq" | "tilde" => {
                    // "1.2" (= any 1.2.x) and "~1.2" both mean the same range.
                    clauses.push((Op::Ge, v));
                    let upper = if n == 1 {
                        Version::new(v.major + 1, 0, 0)
                    } else {
                        Version::new(v.major, v.minor + 1, 0)
                    };
                    clauses.push((Op::Lt, upper));
                }
                "caret" => {
                    clauses.push((Op::Ge, v));
                    let upper = if v.major > 0 || n == 1 {
                        Version::new(v.major + 1, 0, 0)
                    } else {
                        Version::new(0, v.minor + 1, 0)
                    };
                    clauses.push((Op::Lt, upper));
                }
                _ => unreachable!(),
            }
        }
        Ok(VersionReq { clauses, text: s.trim().to_string() })
    }
}

impl<'de> Deserialize<'de> for VersionReq {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl Serialize for VersionReq {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }
    fn req(s: &str) -> VersionReq {
        s.parse().unwrap()
    }

    #[test]
    fn requirements() {
        assert!(req("*").matches(v("9.9.9")));
        assert!(req("^1.2").matches(v("1.9.0")));
        assert!(!req("^1.2").matches(v("2.0.0")));
        assert!(!req("^1.2").matches(v("1.1.9")));
        assert!(req("^0.3").matches(v("0.3.7")));
        assert!(!req("^0.3").matches(v("0.4.0")));
        assert!(req("~1.2").matches(v("1.2.9")));
        assert!(!req("~1.2").matches(v("1.3.0")));
        assert!(req(">=1.0, <1.5").matches(v("1.4.99")));
        assert!(!req(">=1.0, <1.5").matches(v("1.5.0")));
        assert!(req("1.2.3").matches(v("1.2.3")));
        assert!(!req("1.2.3").matches(v("1.2.4")));
    }

    #[test]
    fn rejects_garbage() {
        assert!("1.x".parse::<Version>().is_err());
        assert!("1.2".parse::<Version>().is_err());
        assert!(">=banana".parse::<VersionReq>().is_err());
    }
}
