//! Planning orchestration and exact-evidence promotion gate.
pub mod local_admission;
use atto_integration_core::ChangeCandidate;
use evidence_ledger::{QualificationReceipt, ReceiptError};
use stack_planner::{plan_batches, IntegrationBatch, PlannerError};
use thiserror::Error;
#[derive(Debug, Error)]
pub enum IntegrationError {
    #[error(transparent)]
    Planning(#[from] PlannerError),
    #[error("no candidates supplied")]
    EmptyCandidateSet,
    #[error("missing qualification receipt for {0}")]
    MissingReceipt(String),
    #[error("candidate {candidate} evidence rejected: {source}")]
    InvalidEvidence {
        candidate: String,
        #[source]
        source: ReceiptError,
    },
}
pub fn plan(items: &[ChangeCandidate]) -> Result<Vec<IntegrationBatch>, IntegrationError> {
    if items.is_empty() {
        return Err(IntegrationError::EmptyCandidateSet);
    }
    Ok(plan_batches(items)?)
}
/// Every candidate needs an executed, passing receipt for its exact full head SHA.
pub fn validate_promotion(
    items: &[ChangeCandidate],
    receipts: &[QualificationReceipt],
) -> Result<(), IntegrationError> {
    if items.is_empty() {
        return Err(IntegrationError::EmptyCandidateSet);
    }
    for c in items {
        let r = receipts
            .iter()
            .find(|r| r.candidate_id == c.id && r.repository == c.repository)
            .ok_or_else(|| IntegrationError::MissingReceipt(c.id.clone()))?;
        r.validate_for(&c.head_sha)
            .map_err(|source| IntegrationError::InvalidEvidence {
                candidate: c.id.clone(),
                source,
            })?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use evidence_ledger::QualificationStatus;
    fn c() -> ChangeCandidate {
        ChangeCandidate {
            id: "pr-7".into(),
            repository: "atto-lang/atto-source.rs".into(),
            pull_request: 7,
            base_sha: "a".repeat(40),
            head_sha: "b".repeat(40),
            depends_on: vec![],
            changed_paths: vec!["src/lib.rs".into()],
            required_backends: vec!["rs".into()],
        }
    }
    fn r() -> QualificationReceipt {
        QualificationReceipt {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_id: "pr-7".into(),
            expected_head_sha: "b".repeat(40),
            executed_head_sha: Some("b".repeat(40)),
            workflow_run_id: Some(9),
            job_count: 1,
            executed_step_count: 4,
            status: QualificationStatus::Passed,
            negative_tests_passed: true,
            evidence_url: Some("https://example.test/run/9".into()),
        }
    }
    #[test]
    fn missing_receipt_blocks() {
        assert!(matches!(
            validate_promotion(&[c()], &[]),
            Err(IntegrationError::MissingReceipt(_))
        ));
    }
    #[test]
    fn exact_passing_receipt_allows_gate() {
        assert!(validate_promotion(&[c()], &[r()]).is_ok());
    }
    #[test]
    fn failed_receipt_blocks() {
        let mut x = r();
        x.status = QualificationStatus::Failed;
        assert!(matches!(
            validate_promotion(&[c()], &[x]),
            Err(IntegrationError::InvalidEvidence { .. })
        ));
    }
}
