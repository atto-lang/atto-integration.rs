//! Narrow ports for remote orchestration. Implementations are responsible for
//! authentication, pagination, rate limits, and GitHub API error handling.

use crate::{
    evidence::{CheckReceipt, PromotionGate},
    manifest::Candidate,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestSnapshot {
    pub repository: String,
    pub number: u64,
    pub base_branch: String,
    pub base_sha: String,
    pub head_sha: String,
    pub is_draft: bool,
    pub approved: bool,
    pub mergeable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateSnapshot {
    pub repository: String,
    pub candidate_ref: String,
    pub candidate_sha: String,
    pub source_heads: Vec<(String, u64, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromotionReceipt {
    pub repository: String,
    pub target_branch: String,
    pub previous_sha: String,
    pub promoted_sha: String,
    pub operation_id: String,
}

pub trait PullRequestSource {
    type Error: std::fmt::Display;
    fn eligible_pull_requests(
        &self,
        repositories: &[String],
    ) -> Result<Vec<PullRequestSnapshot>, Self::Error>;
    fn refresh_pull_request(
        &self,
        repository: &str,
        number: u64,
    ) -> Result<PullRequestSnapshot, Self::Error>;
}

pub trait CandidateBuilder {
    type Error: std::fmt::Display;
    fn build(
        &self,
        repository: &str,
        base_sha: &str,
        candidates: &[Candidate],
    ) -> Result<CandidateSnapshot, Self::Error>;
    fn discard(&self, candidate: &CandidateSnapshot) -> Result<(), Self::Error>;
}

pub trait CheckCollector {
    type Error: std::fmt::Display;
    fn collect(&self, candidate: &CandidateSnapshot) -> Result<Vec<CheckReceipt>, Self::Error>;
}

pub trait EvidenceStore {
    type Error: std::fmt::Display;
    fn append_receipts(&self, receipts: &[CheckReceipt]) -> Result<(), Self::Error>;
    fn promotion_allowed(&self, gate: &PromotionGate) -> Result<bool, Self::Error>;
}

pub trait TrunkPromoter {
    type Error: std::fmt::Display;
    /// Must implement compare-and-swap semantics against expected_previous_sha.
    fn promote(
        &self,
        candidate: &CandidateSnapshot,
        expected_previous_sha: &str,
    ) -> Result<PromotionReceipt, Self::Error>;
}

/// Prevent accidental adapter calls with mismatched repository/head identities.
pub fn validate_snapshot(snapshot: &CandidateSnapshot) -> Result<(), String> {
    if snapshot.repository.trim().is_empty() || snapshot.candidate_ref.trim().is_empty() {
        return Err("candidate repository and ref must be non-empty".into());
    }
    if !valid_sha(&snapshot.candidate_sha) {
        return Err("candidate_sha must be a 40-character hexadecimal SHA".into());
    }
    for (repository, number, sha) in &snapshot.source_heads {
        if repository.trim().is_empty() || *number == 0 || !valid_sha(sha) {
            return Err("source head identity is incomplete or invalid".into());
        }
    }
    Ok(())
}

fn valid_sha(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_candidate_sha() {
        let snapshot = CandidateSnapshot {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_ref: "integration/test".into(),
            candidate_sha: "HEAD".into(),
            source_heads: vec![],
        };
        assert!(validate_snapshot(&snapshot).is_err());
    }
}
