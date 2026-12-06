//! Turning "these mods are enabled" into a validated load order.
//!
//! Rules:
//! * Every enabled mod must support the running engine version.
//! * Required dependencies must be installed, enabled and version-compatible.
//!   (They are never enabled implicitly: the user sees why a mod cannot load.)
//! * Optional dependencies only add ordering when they are enabled.
//! * A conflict declared by either side blocks loading both.
//! * Order: dependencies first, then `load_after`/`load_before` constraints;
//!   ties are broken by the user's order in the profile, so the result is
//!   deterministic. Later mods override earlier ones.
//! * All problems are reported at once, not just the first.

use crate::manifest::Manifest;
use crate::version::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    DuplicateId(String),
    UnknownMod(String),
    IncompatibleEngine { id: String, requires: String, engine: Version },
    MissingDependency { id: String, dependency: String },
    DependencyDisabled { id: String, dependency: String },
    DependencyVersion { id: String, dependency: String, requires: String, found: Version },
    Conflict { a: String, b: String },
    Cycle(Vec<String>),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use ResolveError::*;
        match self {
            DuplicateId(id) => write!(f, "two installed mods use the id '{id}'"),
            UnknownMod(id) => write!(f, "'{id}' is enabled but not installed"),
            IncompatibleEngine { id, requires, engine } => {
                write!(f, "'{id}' requires engine {requires}, this is {engine}")
            }
            MissingDependency { id, dependency } => {
                write!(f, "'{id}' needs '{dependency}', which is not installed")
            }
            DependencyDisabled { id, dependency } => {
                write!(f, "'{id}' needs '{dependency}', which is installed but disabled")
            }
            DependencyVersion { id, dependency, requires, found } => {
                write!(f, "'{id}' needs '{dependency}' {requires}, found {found}")
            }
            Conflict { a, b } => write!(f, "'{a}' and '{b}' conflict"),
            Cycle(ids) => write!(f, "load-order cycle between: {}", ids.join(", ")),
        }
    }
}

impl std::error::Error for ResolveError {}

/// Compute the load order for `enabled` (profile order) among `installed`.
pub fn resolve(
    installed: &[Manifest],
    enabled: &[String],
    engine: Version,
) -> Result<Vec<String>, Vec<ResolveError>> {
    let mut errors = Vec::new();
    let mut by_id: BTreeMap<&str, &Manifest> = BTreeMap::new();
    for m in installed {
        if by_id.insert(&m.id, m).is_some() {
            errors.push(ResolveError::DuplicateId(m.id.clone()));
        }
    }

    // Profile order -> rank; duplicates in the profile keep the first.
    let mut rank: BTreeMap<&str, usize> = BTreeMap::new();
    for id in enabled {
        let n = rank.len();
        rank.entry(id.as_str()).or_insert(n);
    }
    let on: BTreeSet<&str> = rank.keys().copied().collect();

    for &id in &on {
        let Some(m) = by_id.get(id) else {
            errors.push(ResolveError::UnknownMod(id.to_string()));
            continue;
        };
        if !m.engine.matches(engine) {
            errors.push(ResolveError::IncompatibleEngine {
                id: id.into(),
                requires: m.engine.to_string(),
                engine,
            });
        }
        for d in &m.dependencies {
            check_dep(id, &d.id, &d.version, &by_id, &on, &mut errors, true);
        }
        for d in &m.optional_dependencies {
            if on.contains(d.id.as_str()) {
                check_dep(id, &d.id, &d.version, &by_id, &on, &mut errors, false);
            }
        }
        for c in &m.conflicts {
            if on.contains(c.as_str()) {
                let (a, b) = if id < c.as_str() { (id, c.as_str()) } else { (c.as_str(), id) };
                let e = ResolveError::Conflict { a: a.into(), b: b.into() };
                if !errors.contains(&e) {
                    errors.push(e);
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // Edges: (must load first, loads later), only between enabled mods.
    let mut edges: Vec<(&str, &str)> = Vec::new();
    for &id in &on {
        let m = by_id[id];
        for d in m.dependencies.iter().chain(&m.optional_dependencies) {
            edges.push((d.id.as_str(), id));
        }
        for x in &m.load_after {
            edges.push((x.as_str(), id));
        }
        for x in &m.load_before {
            edges.push((id, x.as_str()));
        }
    }
    let mut after: BTreeMap<&str, BTreeSet<&str>> = on.iter().map(|&i| (i, BTreeSet::new())).collect();
    let mut indegree: BTreeMap<&str, usize> = on.iter().map(|&i| (i, 0)).collect();
    for (a, b) in edges {
        let (Some(&a), Some(&b)) = (on.get(a), on.get(b)) else { continue };
        if after.get_mut(a).unwrap().insert(b) {
            *indegree.get_mut(b).unwrap() += 1;
        }
    }

    // Kahn's algorithm, ready set ordered by profile rank.
    let mut ready: BTreeSet<(usize, &str)> =
        indegree.iter().filter(|(_, &d)| d == 0).map(|(&i, _)| (rank[i], i)).collect();
    let mut order = Vec::new();
    while let Some(&first) = ready.iter().next() {
        ready.remove(&first);
        let id = first.1;
        order.push(id.to_string());
        for &next in &after[id] {
            let d = indegree.get_mut(next).unwrap();
            *d -= 1;
            if *d == 0 {
                ready.insert((rank[next], next));
            }
        }
    }
    if order.len() != on.len() {
        let stuck: Vec<String> =
            indegree.iter().filter(|(_, &d)| d > 0).map(|(&i, _)| i.to_string()).collect();
        return Err(vec![ResolveError::Cycle(stuck)]);
    }
    Ok(order)
}

fn check_dep(
    id: &str,
    dep: &str,
    req: &VersionReq,
    by_id: &BTreeMap<&str, &Manifest>,
    on: &BTreeSet<&str>,
    errors: &mut Vec<ResolveError>,
    required: bool,
) {
    match by_id.get(dep) {
        None => errors.push(ResolveError::MissingDependency { id: id.into(), dependency: dep.into() }),
        Some(_) if required && !on.contains(dep) => {
            errors.push(ResolveError::DependencyDisabled { id: id.into(), dependency: dep.into() })
        }
        Some(d) if !req.matches(d.version) => errors.push(ResolveError::DependencyVersion {
            id: id.into(),
            dependency: dep.into(),
            requires: req.to_string(),
            found: d.version,
        }),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGINE: Version = Version::new(0, 1, 0);

    fn m(json: &str) -> Manifest {
        Manifest::parse(json).unwrap()
    }
    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn set() -> Vec<Manifest> {
        vec![
            m(r#"{"id":"base.hd","name":"b","version":"1.2.0"}"#),
            m(r#"{"id":"hd.mickey","name":"m","version":"1.0.0",
                  "dependencies":[{"id":"base.hd","version":"^1.0"}]}"#),
            m(r#"{"id":"palette.fix","name":"p","version":"0.1.0","load_before":["hd.mickey"]}"#),
            m(r#"{"id":"recolour","name":"r","version":"0.1.0","conflicts":["hd.mickey"]}"#),
            m(r#"{"id":"future","name":"f","version":"0.1.0","engine":">=2.0"}"#),
        ]
    }

    #[test]
    fn orders_dependencies_and_constraints() {
        // Profile lists them "wrong"; constraints win, ties follow the profile.
        let order = resolve(&set(), &ids(&["hd.mickey", "palette.fix", "base.hd"]), ENGINE).unwrap();
        assert_eq!(order, ids(&["palette.fix", "base.hd", "hd.mickey"]));
    }

    #[test]
    fn profile_order_breaks_ties() {
        let order = resolve(&set(), &ids(&["palette.fix", "base.hd"]), ENGINE).unwrap();
        assert_eq!(order, ids(&["palette.fix", "base.hd"]));
        let order = resolve(&set(), &ids(&["base.hd", "palette.fix"]), ENGINE).unwrap();
        assert_eq!(order, ids(&["base.hd", "palette.fix"]));
    }

    #[test]
    fn reports_every_problem() {
        let errs = resolve(&set(), &ids(&["hd.mickey", "recolour", "future", "ghost"]), ENGINE)
            .unwrap_err();
        assert!(errs.contains(&ResolveError::DependencyDisabled {
            id: "hd.mickey".into(),
            dependency: "base.hd".into()
        }));
        assert!(errs.contains(&ResolveError::Conflict { a: "hd.mickey".into(), b: "recolour".into() }));
        assert!(errs.iter().any(|e| matches!(e, ResolveError::IncompatibleEngine { .. })));
        assert!(errs.contains(&ResolveError::UnknownMod("ghost".into())));
    }

    #[test]
    fn version_mismatch_and_cycle() {
        let mut s = set();
        s[0].version = Version::new(2, 0, 0);
        let errs = resolve(&s, &ids(&["base.hd", "hd.mickey"]), ENGINE).unwrap_err();
        assert!(matches!(errs[0], ResolveError::DependencyVersion { .. }));

        let cyc = vec![
            m(r#"{"id":"aaa","name":"a","version":"1.0.0","load_after":["bbb"]}"#),
            m(r#"{"id":"bbb","name":"b","version":"1.0.0","load_after":["aaa"]}"#),
        ];
        assert!(matches!(
            resolve(&cyc, &ids(&["aaa", "bbb"]), ENGINE).unwrap_err()[0],
            ResolveError::Cycle(_)
        ));
    }
}
