use atto_integration_queue::{plan_batches, Manifest, ManifestError};

fn candidate(id: &str, pr: u64, depends_on: Vec<&str>) -> atto_integration_queue::Candidate {
    atto_integration_queue::Candidate {
        id: id.into(),
        repository: "atto-lang/atto-source.rs".into(),
        pull_request: pr,
        base_branch: "main".into(),
        base_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        head_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
        depends_on: depends_on.into_iter().map(str::to_string).collect(),
        labels: vec![],
    }
}

fn manifest(candidates: Vec<atto_integration_queue::Candidate>) -> Manifest {
    Manifest {
        schema_version: 1,
        batch_id: "test-batch".into(),
        candidates,
    }
}

#[test]
fn plans_dependencies_before_dependents() {
    let input = manifest(vec![
        candidate("c", 3, vec!["a"]),
        candidate("b", 2, vec![]),
        candidate("a", 1, vec![]),
    ]);
    let plan = plan_batches(&input, 2).expect("valid plan");
    assert_eq!(plan.ordered_candidate_ids, vec!["a", "b", "c"]);
    assert_eq!(plan.batches, vec![vec!["a", "b"], vec!["c"]]);
}

#[test]
fn rejects_dependency_cycle() {
    let input = manifest(vec![
        candidate("a", 1, vec!["b"]),
        candidate("b", 2, vec!["a"]),
    ]);
    assert_eq!(input.validate(), Err(ManifestError::DependencyCycle));
}

#[test]
fn rejects_non_sha_head() {
    let mut input = manifest(vec![candidate("a", 1, vec![])]);
    input.candidates[0].head_sha = "latest".into();
    assert!(matches!(
        input.validate(),
        Err(ManifestError::InvalidSha {
            field: "head_sha",
            ..
        })
    ));
}

#[test]
fn rejects_unknown_dependency() {
    let input = manifest(vec![candidate("a", 1, vec!["missing"])]);
    assert!(matches!(
        input.validate(),
        Err(ManifestError::UnknownDependency { .. })
    ));
}

#[test]
fn rejects_duplicate_pr_identity() {
    let input = manifest(vec![candidate("a", 7, vec![]), candidate("b", 7, vec![])]);
    assert!(matches!(
        input.validate(),
        Err(ManifestError::DuplicateRepositoryPr(_))
    ));
}

#[test]
fn rejects_zero_batch_size() {
    let input = manifest(vec![candidate("a", 1, vec![])]);
    assert!(plan_batches(&input, 0).is_err());
}

#[test]
fn empty_manifest_is_valid_and_plans_empty() {
    let input = manifest(vec![]);
    let plan = plan_batches(&input, 5).expect("empty batch is valid");
    assert!(plan.batches.is_empty());
}

#[test]
fn rejects_unsafe_repository_and_branch_names() {
    let mut input = manifest(vec![candidate("ok", 1, vec![])]);
    input.candidates[0].repository = "atto-lang/../private".into();
    assert!(matches!(
        input.validate(),
        Err(ManifestError::InvalidRepository(_))
    ));

    let mut input = manifest(vec![candidate("ok", 1, vec![])]);
    input.candidates[0].base_branch = "main?ref=evil".into();
    assert!(matches!(
        input.validate(),
        Err(ManifestError::InvalidBranch(_))
    ));
}

#[test]
fn rejects_duplicate_dependency_edges() {
    let input = manifest(vec![
        candidate("a", 1, vec![]),
        candidate("b", 2, vec!["a", "a"]),
    ]);
    assert!(matches!(
        input.validate(),
        Err(ManifestError::DuplicateDependency { .. })
    ));
}

#[test]
fn rejects_batches_larger_than_policy_limit() {
    let input = manifest(
        (0..16)
            .map(|i| candidate(&format!("c{i}"), i + 1, vec![]))
            .collect(),
    );
    assert!(matches!(
        plan_batches(&input, 16),
        Err(atto_integration_queue::PlanError::BatchSizeTooLarge(16))
    ));
}
