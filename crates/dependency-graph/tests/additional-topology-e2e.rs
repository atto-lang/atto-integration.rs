//! Additional topological-order tests: dependency-before-dependent,
//! determinism under input permutation, and cycle/unknown rejection.
use atto_integration_core::ChangeCandidate;
use dependency_graph::{topological_order, GraphError};

fn c(id: &str, deps: &[&str]) -> ChangeCandidate {
    ChangeCandidate {
        id: id.into(),
        repository: "atto-lang/x".into(),
        pull_request: 1,
        base_sha: "a".repeat(40),
        head_sha: "b".repeat(40),
        depends_on: deps.iter().map(|d| d.to_string()).collect(),
        changed_paths: vec![],
        required_backends: vec![],
    }
}

#[test]
fn dependencies_precede_dependents() {
    let order = topological_order(&[c("c", &["b"]), c("a", &[]), c("b", &["a"])]).unwrap();
    assert_eq!(order, vec!["a", "b", "c"]);
}

#[test]
fn order_is_deterministic_under_input_permutation() {
    let items = vec![c("z", &[]), c("m", &[]), c("a", &[])];
    let forward = topological_order(&items).unwrap();
    let mut reversed = items.clone();
    reversed.reverse();
    assert_eq!(forward, topological_order(&reversed).unwrap());
    assert_eq!(forward, vec!["a", "m", "z"]);
}

#[test]
fn cycles_unknown_and_duplicate_ids_are_rejected() {
    assert!(matches!(
        topological_order(&[c("a", &["b"]), c("b", &["a"])]),
        Err(GraphError::Cycle(_))
    ));
    assert!(matches!(
        topological_order(&[c("a", &["ghost"])]),
        Err(GraphError::UnknownDependency { .. })
    ));
    assert!(matches!(
        topological_order(&[c("a", &[]), c("a", &[])]),
        Err(GraphError::DuplicateId(_))
    ));
    assert!(topological_order(&[]).unwrap().is_empty());
}
