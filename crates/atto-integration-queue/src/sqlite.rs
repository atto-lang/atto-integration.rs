//! SQLite-backed append-only evidence store.

use crate::evidence::{CheckReceipt, PromotionGate};
use rusqlite::{params, Connection};
use std::{path::Path, time::Duration};

pub struct SqliteLedger {
    connection: Connection,
}

impl SqliteLedger {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let connection = Connection::open(path).map_err(|e| format!("open SQLite ledger: {e}"))?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|e| format!("configure SQLite busy timeout: {e}"))?;
        connection
            .execute_batch(
                "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS check_receipts (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               repository TEXT NOT NULL,
               candidate_sha TEXT NOT NULL,
               check_name TEXT NOT NULL,
               run_id TEXT NOT NULL,
               outcome TEXT NOT NULL,
               executed_steps INTEGER NOT NULL CHECK(executed_steps >= 0),
               recorded_at TEXT NOT NULL,
               receipt_json TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_receipt_candidate
               ON check_receipts(repository, candidate_sha, check_name);",
            )
            .map_err(|e| format!("initialize SQLite ledger: {e}"))?;
        Ok(Self { connection })
    }

    pub fn append(&mut self, receipt: &CheckReceipt) -> Result<(), String> {
        receipt.validate()?;
        let json = serde_json::to_string(receipt).map_err(|e| e.to_string())?;
        let outcome = serde_json::to_value(receipt.outcome)
            .map_err(|e| e.to_string())?
            .as_str()
            .unwrap_or("UNKNOWN")
            .to_string();
        self.connection.execute(
            "INSERT INTO check_receipts
             (repository,candidate_sha,check_name,run_id,outcome,executed_steps,recorded_at,receipt_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![receipt.repository, receipt.candidate_sha, receipt.check_name, receipt.run_id,
                    outcome, receipt.executed_steps, receipt.recorded_at, json]
        ).map_err(|e| format!("append SQLite evidence: {e}"))?;
        Ok(())
    }

    pub fn append_many(&mut self, receipts: &[CheckReceipt]) -> Result<(), String> {
        let tx = self.connection.transaction().map_err(|e| e.to_string())?;
        for receipt in receipts {
            receipt.validate()?;
            let json = serde_json::to_string(receipt).map_err(|e| e.to_string())?;
            let outcome = serde_json::to_value(receipt.outcome)
                .map_err(|e| e.to_string())?
                .as_str()
                .unwrap_or("UNKNOWN")
                .to_string();
            tx.execute(
                "INSERT INTO check_receipts
                 (repository,candidate_sha,check_name,run_id,outcome,executed_steps,recorded_at,receipt_json)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![receipt.repository, receipt.candidate_sha, receipt.check_name, receipt.run_id,
                        outcome, receipt.executed_steps, receipt.recorded_at, json]
            ).map_err(|e| format!("append SQLite evidence: {e}"))?;
        }
        tx.commit()
            .map_err(|e| format!("commit SQLite evidence: {e}"))?;
        Ok(())
    }

    pub fn receipts_for(
        &self,
        repository: &str,
        candidate_sha: &str,
    ) -> Result<Vec<CheckReceipt>, String> {
        let mut statement = self.connection.prepare(
            "SELECT receipt_json FROM check_receipts WHERE repository=?1 AND candidate_sha=?2 ORDER BY id"
        ).map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(params![repository, candidate_sha], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?;
        let mut receipts = Vec::new();
        for row in rows {
            let raw = row.map_err(|e| e.to_string())?;
            let receipt: CheckReceipt = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            receipt.validate()?;
            receipts.push(receipt);
        }
        Ok(receipts)
    }

    pub fn evaluate_gate(
        &self,
        gate: &PromotionGate,
    ) -> Result<crate::evidence::GateDecision, String> {
        let mut hydrated = gate.clone();
        hydrated.receipts = self.receipts_for(&gate.repository, &gate.candidate_sha)?;
        hydrated.evaluate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::EvidenceOutcome;

    #[test]
    fn append_many_rolls_back_entire_batch_on_invalid_receipt() {
        let mut db = SqliteLedger::open(":memory:").unwrap();
        let sha = "b".repeat(40);
        let valid = CheckReceipt {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha.clone(),
            check_name: "unit".into(),
            run_id: "43".into(),
            outcome: EvidenceOutcome::Pass,
            executed_steps: 1,
            recorded_at: "2026-12-06T00:00:00Z".into(),
            artifact_urls: vec![],
        };
        let mut invalid = valid.clone();
        invalid.run_id = "44".into();
        invalid.executed_steps = 0;
        assert!(db.append_many(&[valid, invalid]).is_err());
        assert!(db
            .receipts_for("atto-lang/atto-source.rs", &sha)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn sqlite_round_trip_and_gate() {
        let mut db = SqliteLedger::open(":memory:").unwrap();
        let sha = "a".repeat(40);
        let receipt = CheckReceipt {
            repository: "atto-lang/atto-source.rs".into(),
            candidate_sha: sha.clone(),
            check_name: "unit".into(),
            run_id: "42".into(),
            outcome: EvidenceOutcome::Pass,
            executed_steps: 2,
            recorded_at: "2026-12-06T00:00:00Z".into(),
            artifact_urls: vec![],
        };
        db.append(&receipt).unwrap();
        let gate = PromotionGate {
            repository: receipt.repository.clone(),
            candidate_sha: sha,
            expected_checks: vec!["unit".into()],
            receipts: vec![],
            allow_waivers: false,
        };
        assert!(db.evaluate_gate(&gate).unwrap().promotable);
    }
}
