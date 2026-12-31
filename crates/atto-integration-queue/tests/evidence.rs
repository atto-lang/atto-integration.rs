use atto_integration_queue::{CheckReceipt, EvidenceLedger, EvidenceOutcome};

#[test]
fn ledger_appends_and_reads_receipts() {
    let path = std::env::temp_dir().join(format!("atto-evidence-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let receipt = CheckReceipt {
        repository: "atto-lang/atto-source.rs".into(),
        candidate_sha: "d".repeat(40),
        check_name: "unit-tests".into(),
        run_id: "run-456".into(),
        outcome: EvidenceOutcome::Pass,
        executed_steps: 2,
        recorded_at: "2026-12-06T18:00:00-05:00".into(),
        artifact_urls: vec![],
    };
    EvidenceLedger::append(&path, &receipt).unwrap();
    EvidenceLedger::append(&path, &receipt).unwrap();
    let records = EvidenceLedger::read(&path).unwrap();
    assert_eq!(records, vec![receipt.clone(), receipt]);
    std::fs::remove_file(path).unwrap();
}
