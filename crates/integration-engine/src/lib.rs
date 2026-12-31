//! Planning orchestration and exact-evidence promotion gate.
pub mod local_admission;
use atto_integration_core::ChangeCandidate;
use evidence_ledger::{QualificationReceipt, ReceiptError};
use stack_planner::{plan_batches, IntegrationBatch, PlannerError};
use std::collections::BTreeSet;
use thiserror::Error;
#[derive(Debug, Error)]
pub enum IntegrationError {
    #[error(transparent)]
    Planning(#[from] PlannerError),
    #[error("no candidates supplied")]
    EmptyCandidateSet,
    #[error("invalid or duplicate candidate identity: {0}")]
    InvalidCandidate(String),
    #[error("ambiguous qualification receipts for {0}")]
    AmbiguousReceipt(String),
    #[error("reused workflow run identity: {0}")]
    ReusedRun(u64),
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
/// Legacy structural preflight only; never grants remote promotion authority.
/// This schema has no trusted ordering, so ambiguous receipts fail closed.
pub fn validate_promotion(
    items: &[ChangeCandidate],
    receipts: &[QualificationReceipt],
) -> Result<(), IntegrationError> {
    if items.is_empty() {
        return Err(IntegrationError::EmptyCandidateSet);
    }
    let mut candidates = BTreeSet::new();
    let mut prs = BTreeSet::new();
    let mut runs = BTreeSet::new();
    for c in items {
        if c.validate().is_err()
            || !candidates.insert((&c.repository, &c.id))
            || !prs.insert((&c.repository, c.pull_request))
        {
            return Err(IntegrationError::InvalidCandidate(c.id.clone()));
        }
        let mut matching = receipts
            .iter()
            .filter(|r| r.candidate_id == c.id && r.repository == c.repository);
        let r = matching
            .next()
            .ok_or_else(|| IntegrationError::MissingReceipt(c.id.clone()))?;
        if matching.next().is_some() {
            return Err(IntegrationError::AmbiguousReceipt(c.id.clone()));
        }
        if let Some(run) = r.workflow_run_id {
            if !runs.insert(run) {
                return Err(IntegrationError::ReusedRun(run));
            }
        }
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
    fn contradictory_receipts_block_in_both_orders() {
        let pass = r();
        let mut fail = r();
        fail.status = QualificationStatus::Failed;
        fail.workflow_run_id = Some(10);
        for receipts in [[pass.clone(), fail.clone()], [fail, pass]] {
            assert!(matches!(
                validate_promotion(&[c()], &receipts),
                Err(IntegrationError::AmbiguousReceipt(_))
            ));
        }
    }
    #[test]
    fn duplicate_receipts_and_candidates_block() {
        assert!(validate_promotion(&[c()], &[r(), r()]).is_err());
        assert!(validate_promotion(&[c(), c()], &[r()]).is_err());
    }
    #[test]
    fn run_replay_across_candidates_blocks() {
        let mut second = c();
        second.id = "pr-8".into();
        second.pull_request = 8;
        let mut receipt = r();
        receipt.candidate_id = second.id.clone();
        assert!(matches!(
            validate_promotion(&[c(), second], &[r(), receipt]),
            Err(IntegrationError::ReusedRun(9))
        ));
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
