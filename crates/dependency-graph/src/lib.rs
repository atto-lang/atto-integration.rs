//! Deterministic dependency ordering and graph validation.
use atto_integration_core::ChangeCandidate;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("duplicate candidate id: {0}")]
    DuplicateId(String),
    #[error("unknown dependency {dependency} referenced by {candidate}")]
    UnknownDependency {
        candidate: String,
        dependency: String,
    },
    #[error("dependency cycle at {0}")]
    Cycle(String),
}
pub fn topological_order(items: &[ChangeCandidate]) -> Result<Vec<String>, GraphError> {
    let mut map = BTreeMap::new();
    for c in items {
        if map.insert(c.id.as_str(), c).is_some() {
            return Err(GraphError::DuplicateId(c.id.clone()));
        }
    }
    for c in items {
        for d in &c.depends_on {
            if !map.contains_key(d.as_str()) {
                return Err(GraphError::UnknownDependency {
                    candidate: c.id.clone(),
                    dependency: d.clone(),
                });
            }
        }
    }
    fn visit(
        id: &str,
        map: &BTreeMap<&str, &ChangeCandidate>,
        temp: &mut BTreeSet<String>,
        done: &mut BTreeSet<String>,
        out: &mut Vec<String>,
    ) -> Result<(), GraphError> {
        if done.contains(id) {
            return Ok(());
        }
        if !temp.insert(id.to_owned()) {
            return Err(GraphError::Cycle(id.to_owned()));
        }
        let mut deps = map[id].depends_on.clone();
        deps.sort();
        for dep in deps {
            visit(&dep, map, temp, done, out)?;
        }
        temp.remove(id);
        done.insert(id.to_owned());
        out.push(id.to_owned());
        Ok(())
    }
    let mut ids: Vec<_> = map.keys().copied().collect();
    ids.sort_unstable();
    let (mut temp, mut done, mut out) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    for id in ids {
        visit(id, &map, &mut temp, &mut done, &mut out)?;
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn c(id: &str, deps: &[&str]) -> ChangeCandidate {
        ChangeCandidate {
            id: id.into(),
            repository: "atto-lang/x".into(),
            pull_request: 1,
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            depends_on: deps.iter().map(|x| x.to_string()).collect(),
            changed_paths: vec![],
            required_backends: vec![],
        }
    }
    #[test]
    fn orders_dependencies() {
        let v = vec![c("c", &["b"]), c("a", &[]), c("b", &["a"])];
        assert_eq!(topological_order(&v).unwrap(), vec!["a", "b", "c"]);
    }
    #[test]
    fn detects_cycles() {
        assert!(matches!(
            topological_order(&[c("a", &["b"]), c("b", &["a"])]),
            Err(GraphError::Cycle(_))
        ));
    }
    #[test]
    fn rejects_missing_dependency() {
        assert!(matches!(
            topological_order(&[c("a", &["z"])]),
            Err(GraphError::UnknownDependency { .. })
        ));
    }
}
