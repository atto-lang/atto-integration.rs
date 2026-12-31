//! Additional planner tests: dependency pairs and overlapping paths are
//! never batched together, and confirmed-failure isolation blocks
//! transitive dependents only.
use atto_integration_core::ChangeCandidate;
use stack_planner::{isolate_confirmed_failures, plan_batches};

fn c(id: &str, deps: &[&str], paths: &[&str]) -> ChangeCandidate {
    ChangeCandidate {
        id: id.into(),
        repository: "atto-lang/x".into(),
        pull_request: 1,
        base_sha: "a".repeat(40),
        head_sha: "b".repeat(40),
        depends_on: deps.iter().map(|d| d.to_string()).collect(),
        changed_paths: paths.iter().map(|p| p.to_string()).collect(),
        required_backends: vec![],
    }
}

#[test]
fn independent_disjoint_candidates_share_a_batch() {
    let batches = plan_batches(&[c("a", &[], &["src/a.rs"]), c("b", &[], &["src/b.rs"])]).unwrap();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].candidate_ids, vec!["a", "b"]);
}

#[test]
fn dependency_pairs_and_overlapping_paths_get_separate_batches() {
    let batches = plan_batches(&[
        c("a", &[], &["src/shared.rs"]),
        c("b", &["a"], &["src/b.rs"]),
    ])
    .unwrap();
    assert_eq!(
        batches.len(),
        2,
        "dependent pair must not share a batch: {batches:?}"
    );
    let batches = plan_batches(&[
        c("a", &[], &["src/shared.rs"]),
        c("b", &[], &["src/shared.rs"]),
    ])
    .unwrap();
    assert_eq!(batches.len(), 2, "overlapping paths must not share a batch");
}

#[test]
fn invalid_candidates_and_empty_failure_lists_are_rejected() {
    let mut bad = c("a", &[], &[]);
    bad.head_sha = "short".into();
    assert!(plan_batches(&[bad]).is_err());
    assert!(isolate_confirmed_failures(&[c("a", &[], &[])], &[]).is_err());
    assert!(isolate_confirmed_failures(&[c("a", &[], &[])], &["ghost".into()]).is_err());
}

#[test]
fn confirmed_failure_blocks_transitive_dependents_only() {
    let items = vec![
        c("a", &[], &["a.rs"]),
        c("b", &["a"], &["b.rs"]),
        c("c", &["b"], &["c.rs"]),
        c("d", &[], &["d.rs"]),
    ];
    let plan = isolate_confirmed_failures(&items, &["a".into()]).unwrap();
    assert_eq!(plan.confirmed_failures, ["a".into()].into_iter().collect());
    assert!(plan.dependency_blocked.contains("b"));
    assert!(plan.dependency_blocked.contains("c"));
    assert!(!plan.dependency_blocked.contains("d"));
}
