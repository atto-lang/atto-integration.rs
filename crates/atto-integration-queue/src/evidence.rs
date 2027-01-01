use chrono::DateTime;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::Path,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceOutcome {
    Pass,
    Fail,
    NotExecuted,
    Stale,
    Waived,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckReceipt {
    pub repository: String,
    pub candidate_sha: String,
    pub check_name: String,
    pub run_id: String,
    pub outcome: EvidenceOutcome,
    pub executed_steps: u32,
    pub recorded_at: String,
    #[serde(default)]
    pub artifact_urls: Vec<String>,
}

impl CheckReceipt {
    pub fn validate(&self) -> Result<(), String> {
        let repo_parts: Vec<_> = self.repository.split('/').collect();
        let safe_repo_part = |part: &str| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        };
        if repo_parts.len() != 2 || !safe_repo_part(repo_parts[0]) || !safe_repo_part(repo_parts[1])
        {
            return Err("repository must be a safe owner/name identifier".into());
        }
        if self.check_name.trim().is_empty()
            || self.run_id.trim().is_empty()
            || self.run_id.chars().any(char::is_whitespace)
        {
            return Err(
                "check_name and run_id must be non-empty; run_id cannot contain whitespace".into(),
            );
        }
        if !is_sha(&self.candidate_sha) {
            return Err("candidate_sha must be a 40-character hexadecimal SHA".into());
        }
        if DateTime::parse_from_rfc3339(&self.recorded_at).is_err() {
            return Err("recorded_at must be a valid RFC3339 timestamp".into());
        }
        if self.executed_steps == 0 && self.outcome == EvidenceOutcome::Pass {
            return Err("zero executed steps cannot be recorded as PASS".into());
        }
        if self.outcome == EvidenceOutcome::NotExecuted && self.executed_steps != 0 {
            return Err("NOT_EXECUTED must have zero executed steps".into());
        }
        Ok(())
    }
}

fn is_sha(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PromotionGate {
    pub repository: String,
    pub candidate_sha: String,
    pub expected_checks: Vec<String>,
    pub receipts: Vec<CheckReceipt>,
    pub allow_waivers: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateDecision {
    pub promotable: bool,
    pub missing_checks: Vec<String>,
    pub rejected_checks: Vec<String>,
}

impl PromotionGate {
    /// Evaluate only receipts for this exact candidate SHA. Missing, stale,
    /// failed, not-executed, or unauthorized-waiver checks block promotion.
    pub fn evaluate(&self) -> Result<GateDecision, String> {
        if self.repository.trim().is_empty() || !is_sha(&self.candidate_sha) {
            return Err("gate requires repository and a valid candidate SHA".into());
        }

        if self.expected_checks.is_empty() {
            return Err("promotion gate requires at least one expected check".into());
        }
        let mut missing = Vec::new();
        let mut rejected = Vec::new();
        let mut seen = HashSet::new();

        for expected in &self.expected_checks {
            if !seen.insert(expected) {
                return Err(format!("duplicate expected check: {expected}"));
            }
            let matching: Vec<&CheckReceipt> = self
                .receipts
                .iter()
                .filter(|receipt| {
                    receipt.repository == self.repository && receipt.check_name == *expected
                })
                .collect();

            let exact = matching
                .iter()
                .rev()
                .find(|r| r.candidate_sha == self.candidate_sha);
            match exact {
                None => {
                    if matching.is_empty() {
                        missing.push(expected.clone());
                    } else {
                        rejected.push(format!("{expected}: evidence is stale for another SHA"));
                    }
                }
                Some(receipt) => {
                    receipt.validate()?;
                    match receipt.outcome {
                        EvidenceOutcome::Pass => {}
                        // A boolean opt-in is not an auditable waiver. Until
                        // signed owner/scope/expiry/compensating-control metadata
                        // is modeled, WAIVED must never open a promotion gate.
                        EvidenceOutcome::Waived => rejected.push(format!("{expected}: WAIVED requires a separately recorded, authorized waiver; boolean opt-in is insufficient")),
                        outcome => rejected.push(format!("{expected}: {outcome:?}")),
                    }
                }
            }
        }

        Ok(GateDecision {
            promotable: missing.is_empty() && rejected.is_empty(),
            missing_checks: missing,
            rejected_checks: rejected,
        })
    }
}

#[derive(Debug, Default)]
pub struct EvidenceLedger;

impl EvidenceLedger {
    /// Append one JSONL receipt. Existing records are never rewritten.
    /// Create the parent directory if needed; each line is flushed before return.
    pub fn append(path: impl AsRef<Path>, receipt: &CheckReceipt) -> Result<(), String> {
        receipt.validate()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create ledger directory: {e}"))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("open evidence ledger: {e}"))?;
        let line = serde_json::to_string(receipt).map_err(|e| format!("serialize receipt: {e}"))?;
        writeln!(file, "{line}").map_err(|e| format!("append receipt: {e}"))?;
        file.flush().map_err(|e| format!("flush receipt: {e}"))
    }

    pub fn read(path: impl AsRef<Path>) -> Result<Vec<CheckReceipt>, String> {
        let file = fs::File::open(path).map_err(|e| format!("open evidence ledger: {e}"))?;
        let mut receipts = Vec::new();
        for (index, line) in BufReader::new(file).lines().enumerate() {
            let line = line.map_err(|e| format!("read ledger line {}: {e}", index + 1))?;
            if line.trim().is_empty() {
                continue;
            }
            let receipt: CheckReceipt = serde_json::from_str(&line)
                .map_err(|e| format!("parse ledger line {}: {e}", index + 1))?;
            receipt
                .validate()
                .map_err(|e| format!("invalid ledger line {}: {e}", index + 1))?;
            receipts.push(receipt);
        }
        Ok(receipts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(outcome: EvidenceOutcome, sha: &str, steps: u32) -> CheckReceipt {
        CheckReceipt {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha.into(),
            check_name: "rust-tests".into(),
            run_id: "run-123".into(),
            outcome,
            executed_steps: steps,
            recorded_at: "2026-12-06T18:00:00-05:00".into(),
            artifact_urls: vec![],
        }
    }

    #[test]
    fn empty_required_check_set_is_rejected() {
        let gate = PromotionGate {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: "a".repeat(40),
            expected_checks: vec![],
            receipts: vec![],
            allow_waivers: false,
        };
        assert!(gate.evaluate().is_err());
    }

    #[test]
    fn rejects_invalid_repository_and_timestamp() {
        let mut invalid_repo = receipt(EvidenceOutcome::Pass, &"a".repeat(40), 1);
        invalid_repo.repository = "owner/../repo".into();
        assert!(invalid_repo.validate().is_err());

        let mut invalid_time = receipt(EvidenceOutcome::Pass, &"a".repeat(40), 1);
        invalid_time.recorded_at = "yesterday".into();
        assert!(invalid_time.validate().is_err());
    }

    #[test]
    fn zero_step_pass_is_rejected() {
        assert!(receipt(EvidenceOutcome::Pass, &"a".repeat(40), 0)
            .validate()
            .is_err());
    }

    #[test]
    fn zero_step_not_executed_is_valid() {
        assert!(receipt(EvidenceOutcome::NotExecuted, &"a".repeat(40), 0)
            .validate()
            .is_ok());
    }

    #[test]
    fn exact_sha_pass_opens_gate() {
        let sha = "a".repeat(40);
        let gate = PromotionGate {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha.clone(),
            expected_checks: vec!["rust-tests".into()],
            receipts: vec![receipt(EvidenceOutcome::Pass, &sha, 3)],
            allow_waivers: false,
        };
        assert!(gate.evaluate().unwrap().promotable);
    }

    #[test]
    fn stale_or_not_executed_receipt_blocks_gate() {
        let current = "b".repeat(40);
        let stale = "a".repeat(40);
        let gate = PromotionGate {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: current,
            expected_checks: vec!["rust-tests".into()],
            receipts: vec![receipt(EvidenceOutcome::Pass, &stale, 3)],
            allow_waivers: false,
        };
        let decision = gate.evaluate().unwrap();
        assert!(!decision.promotable);
        assert_eq!(decision.rejected_checks.len(), 1);
    }

    #[test]
    fn not_executed_blocks_gate() {
        let sha = "c".repeat(40);
        let gate = PromotionGate {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha.clone(),
            expected_checks: vec!["rust-tests".into()],
            receipts: vec![receipt(EvidenceOutcome::NotExecuted, &sha, 0)],
            allow_waivers: false,
        };
        assert!(!gate.evaluate().unwrap().promotable);
    }

    #[test]
    fn waiver_is_rejected_even_when_legacy_boolean_is_enabled() {
        let sha = "e".repeat(40);
        let gate = PromotionGate {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha.clone(),
            expected_checks: vec!["rust-tests".into()],
            receipts: vec![receipt(EvidenceOutcome::Waived, &sha, 2)],
            allow_waivers: true,
        };
        let decision = gate.evaluate().unwrap();
        assert!(!decision.promotable);
        assert!(decision.rejected_checks[0].contains("authorized waiver"));
    }

    #[test]
    fn latest_receipt_for_same_sha_supersedes_earlier_attempt() {
        let sha = "d".repeat(40);
        let mut failed = receipt(EvidenceOutcome::Fail, &sha, 2);
        failed.run_id = "first-attempt".into();
        let mut passed = receipt(EvidenceOutcome::Pass, &sha, 3);
        passed.run_id = "second-attempt".into();
        let gate = PromotionGate {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha,
            expected_checks: vec!["rust-tests".into()],
            receipts: vec![failed, passed],
            allow_waivers: false,
        };
        assert!(gate.evaluate().unwrap().promotable);
    }
}
