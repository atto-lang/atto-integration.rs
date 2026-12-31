//! Additional fail-closed receipt tests: zero-step runs are never PASS,
//! stale heads and missing provenance are rejected.
use evidence_ledger::{QualificationReceipt, QualificationStatus, ReceiptError};

fn receipt() -> QualificationReceipt {
    QualificationReceipt {
        repository: "atto-lang/x".into(),
        candidate_id: "pr-1".into(),
        expected_head_sha: "a".repeat(40),
        executed_head_sha: Some("a".repeat(40)),
        workflow_run_id: Some(123),
        job_count: 2,
        executed_step_count: 5,
        status: QualificationStatus::Passed,
        negative_tests_passed: true,
        evidence_url: Some("https://example.invalid/run/123".into()),
    }
}

#[test]
fn classify_zero_steps_is_not_executed_never_passed() {
    assert_eq!(
        QualificationReceipt::classify(0, 5, true),
        QualificationStatus::NotExecuted
    );
    assert_eq!(
        QualificationReceipt::classify(2, 0, true),
        QualificationStatus::NotExecuted
    );
    assert_eq!(
        QualificationReceipt::classify(2, 5, true),
        QualificationStatus::Passed
    );
    assert_eq!(
        QualificationReceipt::classify(2, 5, false),
        QualificationStatus::Failed
    );
}

#[test]
fn well_formed_receipt_validates_for_exact_head() {
    assert!(receipt().validate_for(&"a".repeat(40)).is_ok());
}

#[test]
fn stale_missing_and_unproven_receipts_fail_closed() {
    let mut r = receipt();
    r.executed_head_sha = Some("b".repeat(40));
    assert_eq!(
        r.validate_for(&"a".repeat(40)),
        Err(ReceiptError::StaleHead)
    );

    let mut r = receipt();
    r.executed_head_sha = None;
    assert_eq!(
        r.validate_for(&"a".repeat(40)),
        Err(ReceiptError::MissingExecutedSha)
    );

    let mut r = receipt();
    r.executed_step_count = 0;
    assert_eq!(
        r.validate_for(&"a".repeat(40)),
        Err(ReceiptError::NotExecuted)
    );

    let mut r = receipt();
    r.negative_tests_passed = false;
    assert_eq!(
        r.validate_for(&"a".repeat(40)),
        Err(ReceiptError::NegativeTestsMissing)
    );

    let mut r = receipt();
    r.evidence_url = Some("http://insecure.example/run".into());
    assert_eq!(
        r.validate_for(&"a".repeat(40)),
        Err(ReceiptError::MissingProvenance)
    );

    let mut r = receipt();
    r.status = QualificationStatus::Failed;
    assert_eq!(
        r.validate_for(&"a".repeat(40)),
        Err(ReceiptError::NotPassed)
    );
}
