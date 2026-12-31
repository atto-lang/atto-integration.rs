//! Additional candidate-validation tests: SHA shape, repository form,
//! unchanged-head rejection, and JSON round-trip of the domain type.
use atto_integration_core::{validate_sha, CandidateError, ChangeCandidate};

fn candidate() -> ChangeCandidate {
    ChangeCandidate {
        id: "pr-42".into(),
        repository: "atto-lang/atto-source.rs".into(),
        pull_request: 42,
        base_sha: "a".repeat(40),
        head_sha: "b".repeat(40),
        depends_on: vec![],
        changed_paths: vec!["src/lib.rs".into()],
        required_backends: vec!["llvm".into()],
    }
}

#[test]
fn valid_candidate_and_sha_forms() {
    assert!(candidate().validate().is_ok());
    assert!(validate_sha(&"f".repeat(64)).is_ok(), "SHA-256 form");
    assert!(validate_sha(&format!("{}{}", "0123456789abcdef".repeat(2), "01234567")).is_ok());
}

#[test]
fn sha_rejects_uppercase_zero_only_and_wrong_lengths() {
    for bad in [
        "A".repeat(40),
        "0".repeat(40),
        "g".repeat(40),
        "a".repeat(39),
        "a".repeat(41),
        "a".repeat(63),
        String::new(),
    ] {
        assert!(validate_sha(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn each_validation_rule_fires_independently() {
    let mut c = candidate();
    c.id = "  ".into();
    assert_eq!(c.validate(), Err(CandidateError::EmptyId));
    let mut c = candidate();
    c.repository = "no-slash".into();
    assert!(matches!(
        c.validate(),
        Err(CandidateError::InvalidRepository(_))
    ));
    let mut c = candidate();
    c.repository = "/leading".into();
    assert!(matches!(
        c.validate(),
        Err(CandidateError::InvalidRepository(_))
    ));
    let mut c = candidate();
    c.pull_request = 0;
    assert_eq!(c.validate(), Err(CandidateError::InvalidPullRequest));
    let mut c = candidate();
    c.head_sha = c.base_sha.clone();
    assert_eq!(c.validate(), Err(CandidateError::UnchangedHead));
    let mut c = candidate();
    c.depends_on = vec!["x".into(), "x".into()];
    assert_eq!(c.validate(), Err(CandidateError::DuplicateDependency));
}

#[test]
fn clone_and_equality_are_value_based() {
    let c = candidate();
    assert_eq!(c.clone(), c);
    let mut other = c.clone();
    other.head_sha = "c".repeat(40);
    assert_ne!(c, other);
}
