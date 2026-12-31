//! Fail-closed qualification evidence. Zero-step CI is NOT_EXECUTED, never PASS.
use atto_integration_core::validate_sha;
use serde::{Deserialize, Serialize};
use thiserror::Error;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QualificationStatus {
    Passed,
    Failed,
    NotExecuted,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualificationReceipt {
    pub repository: String,
    pub candidate_id: String,
    pub expected_head_sha: String,
    pub executed_head_sha: Option<String>,
    pub workflow_run_id: Option<u64>,
    pub job_count: u32,
    pub executed_step_count: u32,
    pub status: QualificationStatus,
    #[serde(default)]
    pub negative_tests_passed: bool,
    pub evidence_url: Option<String>,
}
impl QualificationReceipt {
    pub fn classify(jobs: u32, steps: u32, success: bool) -> QualificationStatus {
        if jobs == 0 || steps == 0 {
            QualificationStatus::NotExecuted
        } else if success {
            QualificationStatus::Passed
        } else {
            QualificationStatus::Failed
        }
    }
    pub fn validate_for(&self, expected: &str) -> Result<(), ReceiptError> {
        validate_sha(expected).map_err(|_| ReceiptError::InvalidExpectedSha)?;
        validate_sha(&self.expected_head_sha).map_err(|_| ReceiptError::InvalidReceiptSha)?;
        let executed = self
            .executed_head_sha
            .as_deref()
            .ok_or(ReceiptError::MissingExecutedSha)?;
        validate_sha(executed).map_err(|_| ReceiptError::InvalidExecutedSha)?;
        if self.expected_head_sha != expected || executed != expected {
            return Err(ReceiptError::StaleHead);
        }
        if self.job_count == 0 || self.executed_step_count == 0 {
            return Err(ReceiptError::NotExecuted);
        }
        if self.status != QualificationStatus::Passed {
            return Err(ReceiptError::NotPassed);
        }
        if !self.negative_tests_passed {
            return Err(ReceiptError::NegativeTestsMissing);
        }
        if !matches!(self.workflow_run_id, Some(id) if id > 0)
            || !self.evidence_url.as_deref().is_some_and(|url| {
                url.starts_with("https://")
                    && url.len() > 8
                    && !url.chars().any(char::is_whitespace)
            })
        {
            return Err(ReceiptError::MissingProvenance);
        }
        Ok(())
    }
}
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ReceiptError {
    #[error("invalid expected SHA")]
    InvalidExpectedSha,
    #[error("invalid receipt SHA")]
    InvalidReceiptSha,
    #[error("missing executed SHA")]
    MissingExecutedSha,
    #[error("invalid executed SHA")]
    InvalidExecutedSha,
    #[error("receipt SHA does not match exact candidate head")]
    StaleHead,
    #[error("CI did not execute: zero jobs or steps")]
    NotExecuted,
    #[error("qualification did not pass")]
    NotPassed,
    #[error("negative-control tests are not recorded as passing")]
    NegativeTestsMissing,
    #[error("workflow run id and evidence URL are required")]
    MissingProvenance,
}
#[cfg(test)]
mod tests {
    use super::*;
    fn r() -> QualificationReceipt {
        let s = "a".repeat(40);
        QualificationReceipt {
            repository: "atto-lang/x".into(),
            candidate_id: "pr-1".into(),
            expected_head_sha: s.clone(),
            executed_head_sha: Some(s),
            workflow_run_id: Some(2),
            job_count: 1,
            executed_step_count: 2,
            status: QualificationStatus::Passed,
            negative_tests_passed: true,
            evidence_url: Some("https://example.test/run/2".into()),
        }
    }
    #[test]
    fn zero_steps_not_executed() {
        assert_eq!(
            QualificationReceipt::classify(1, 0, true),
            QualificationStatus::NotExecuted
        );
    }
    #[test]
    fn exact_head_validates() {
        let x = r();
        assert!(x.validate_for(&x.expected_head_sha).is_ok());
    }
    #[test]
    fn stale_head_fails() {
        assert_eq!(
            r().validate_for(&"b".repeat(40)),
            Err(ReceiptError::StaleHead)
        );
    }
    #[test]
    fn negative_control_required() {
        let mut x = r();
        x.negative_tests_passed = false;
        assert_eq!(
            x.validate_for(&x.expected_head_sha),
            Err(ReceiptError::NegativeTestsMissing)
        );
    }
    #[test]
    fn empty_provenance_blocks() {
        let mut x = r();
        x.workflow_run_id = Some(0);
        assert_eq!(
            x.validate_for(&x.expected_head_sha),
            Err(ReceiptError::MissingProvenance)
        );
        x.workflow_run_id = Some(2);
        x.evidence_url = Some(" ".into());
        assert_eq!(
            x.validate_for(&x.expected_head_sha),
            Err(ReceiptError::MissingProvenance)
        );
    }
    #[test]
    fn executed_sha_required() {
        let mut x = r();
        x.executed_head_sha = None;
        assert_eq!(
            x.validate_for(&x.expected_head_sha),
            Err(ReceiptError::MissingExecutedSha)
        );
    }
}
