//! Exact-candidate qualification gate. Validates evidence; never promotes refs.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs,
    process::ExitCode,
};

#[derive(Debug, Deserialize)]
struct CandidateReceipt {
    schema_version: u32,
    manifest_sha256: String,
    repository: String,
    batch_index: usize,
    base_sha: String,
    candidate_ref: String,
    candidate_commit_sha: String,
    candidate_tree_sha: String,
    source_prs: Vec<SourcePr>,
    local_only: bool,
    pushed: bool,
}
#[derive(Debug, Deserialize)]
struct SourcePr {
    repository: String,
    number: u64,
    head_sha: String,
    merge_commit_sha: String,
}
#[derive(Debug, Deserialize)]
struct QualificationEvidence {
    schema_version: u32,
    candidate_commit_sha: String,
    candidate_tree_sha: String,
    manifest_sha256: String,
    workflow_runs: Vec<WorkflowRun>,
    negative_controls: Vec<NegativeControl>,
    formal_checks: Vec<FormalCheck>,
}
#[derive(Debug, Deserialize)]
struct WorkflowRun {
    id: u64,
    name: String,
    created_at: String,
    url: String,
    head_sha: String,
    status: String,
    conclusion: Option<String>,
    executed_steps: u32,
    jobs: Vec<JobEvidence>,
}
#[derive(Debug, Deserialize)]
struct JobEvidence {
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
    executed_steps: u32,
}
#[derive(Debug, Deserialize)]
struct NegativeControl {
    id: u64,
    name: String,
    created_at: String,
    candidate_commit_sha: String,
    status: String,
    executed_tests: u64,
    assertions: u64,
    evidence_sha: String,
    evidence_url: String,
}
#[derive(Debug, Deserialize)]
struct FormalCheck {
    id: u64,
    name: String,
    created_at: String,
    subject_sha: String,
    status: String,
    tool: String,
    tool_version: String,
    evidence_sha: String,
    evidence_url: String,
}
#[derive(Debug, Deserialize)]
struct Policy {
    required_workflows: BTreeMap<String, Vec<String>>,
    required_negative_controls: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    required_formal_checks: BTreeMap<String, Vec<String>>,
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum QualificationStatus {
    Qualified,
    Blocked,
}
#[derive(Debug, Serialize)]
struct QualificationReport {
    schema_version: u32,
    status: QualificationStatus,
    repository: String,
    batch_index: usize,
    manifest_sha256: String,
    candidate_commit_sha: String,
    candidate_tree_sha: String,
    qualified_workflows: Vec<String>,
    qualified_negative_controls: Vec<String>,
    qualified_formal_checks: Vec<String>,
    reasons: Vec<String>,
    remote_promotion_allowed: bool,
}
fn valid_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_repo(s: &str) -> bool {
    s.split('/').count() == 2
        && s.split('/').all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
}
fn latest_named<'a, T>(
    items: &'a [T],
    expected_name: &str,
    name: impl Fn(&T) -> &str,
    created_at: impl Fn(&T) -> &str,
    id: impl Fn(&T) -> u64,
) -> Option<&'a T> {
    items
        .iter()
        .filter(|item| name(item) == expected_name)
        .max_by(|a, b| created_at(a).cmp(created_at(b)).then(id(a).cmp(&id(b))))
}
fn validate(
    candidate: &CandidateReceipt,
    evidence: &QualificationEvidence,
    policy: &Policy,
) -> QualificationReport {
    let mut reasons = Vec::new();
    let mut qualified_workflows = Vec::new();
    let mut qualified_negative_controls = Vec::new();
    let mut qualified_formal_checks = Vec::new();
    if candidate.schema_version != 1 {
        reasons.push("UNSUPPORTED_CANDIDATE_RECEIPT_SCHEMA".into());
    }
    if candidate.manifest_sha256.len() != 64
        || !candidate
            .manifest_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        reasons.push("INVALID_MANIFEST_SHA256".into());
    }
    if !valid_repo(&candidate.repository) {
        reasons.push("INVALID_REPOSITORY_IDENTITY".into());
    }
    if candidate.candidate_ref
        != format!(
            "refs/atto-integration/candidates/{}/batch-{}",
            candidate.manifest_sha256, candidate.batch_index
        )
    {
        reasons.push("CANDIDATE_REF_DOES_NOT_MATCH_MANIFEST".into());
    }
    if !valid_sha(&candidate.base_sha)
        || !valid_sha(&candidate.candidate_commit_sha)
        || !valid_sha(&candidate.candidate_tree_sha)
    {
        reasons.push("INVALID_CANDIDATE_GIT_OBJECT_ID".into());
    }
    if !candidate.local_only || candidate.pushed {
        reasons.push("CANDIDATE_NOT_LOCAL_ONLY_OR_ALREADY_PUSHED".into());
    }
    if candidate.source_prs.is_empty() {
        reasons.push("SOURCE_PR_PROVENANCE_MISSING".into());
    }
    let mut source_ids = BTreeSet::new();
    for source in &candidate.source_prs {
        if !valid_repo(&source.repository)
            || source.number == 0
            || !valid_sha(&source.head_sha)
            || !valid_sha(&source.merge_commit_sha)
        {
            reasons.push(format!(
                "INVALID_SOURCE_PR_PROVENANCE:{}#{}",
                source.repository, source.number
            ));
        }
        if !source_ids.insert((source.repository.clone(), source.number)) {
            reasons.push(format!(
                "DUPLICATE_SOURCE_PR:{}#{}",
                source.repository, source.number
            ));
        }
    }
    if evidence.schema_version != 1 {
        reasons.push("UNSUPPORTED_QUALIFICATION_EVIDENCE_SCHEMA".into());
    }
    if evidence.candidate_commit_sha != candidate.candidate_commit_sha {
        reasons.push("EVIDENCE_CANDIDATE_COMMIT_MISMATCH".into());
    }
    if evidence.candidate_tree_sha != candidate.candidate_tree_sha {
        reasons.push("EVIDENCE_CANDIDATE_TREE_MISMATCH".into());
    }
    if evidence.manifest_sha256 != candidate.manifest_sha256 {
        reasons.push("EVIDENCE_MANIFEST_MISMATCH".into());
    }

    let required_workflows = policy
        .required_workflows
        .get(&candidate.repository)
        .cloned()
        .unwrap_or_default();
    if required_workflows.is_empty() {
        reasons.push("NO_REQUIRED_WORKFLOW_POLICY".into());
    }
    for name in &required_workflows {
        let latest = latest_named(
            &evidence.workflow_runs,
            name,
            |r| r.name.as_str(),
            |r| r.created_at.as_str(),
            |r| r.id,
        );
        let Some(run) = latest.filter(|r| r.head_sha == candidate.candidate_commit_sha) else {
            reasons.push(format!("REQUIRED_WORKFLOW_MISSING_OR_STALE:{name}"));
            continue;
        };
        let run_ok = run.id > 0
            && !run.url.trim().is_empty()
            && !run.created_at.trim().is_empty()
            && run.status == "completed"
            && run.conclusion.as_deref() == Some("success")
            && run.executed_steps > 0
            && !run.jobs.is_empty()
            && run.jobs.iter().all(|j| {
                j.id > 0
                    && !j.name.trim().is_empty()
                    && j.status == "completed"
                    && j.conclusion.as_deref() == Some("success")
                    && j.executed_steps > 0
            });
        if run_ok {
            qualified_workflows.push(name.clone());
        } else {
            reasons.push(format!("REQUIRED_WORKFLOW_NOT_EXECUTED_AND_GREEN:{name}"));
        }
    }

    let required_controls = policy
        .required_negative_controls
        .get(&candidate.repository)
        .cloned()
        .unwrap_or_default();
    if required_controls.is_empty() {
        reasons.push("NO_REQUIRED_NEGATIVE_CONTROL_POLICY".into());
    }
    for name in &required_controls {
        let latest = latest_named(
            &evidence.negative_controls,
            name,
            |c| c.name.as_str(),
            |c| c.created_at.as_str(),
            |c| c.id,
        );
        let Some(control) =
            latest.filter(|c| c.candidate_commit_sha == candidate.candidate_commit_sha)
        else {
            reasons.push(format!("NEGATIVE_CONTROL_MISSING_OR_STALE:{name}"));
            continue;
        };
        let control_ok = control.id > 0
            && control.status == "PASSED"
            && control.executed_tests > 0
            && control.assertions > 0
            && valid_sha(&control.evidence_sha)
            && !control.evidence_url.trim().is_empty();
        if control_ok {
            qualified_negative_controls.push(name.clone());
        } else {
            reasons.push(format!(
                "NEGATIVE_CONTROL_NOT_PASSED_OR_NOT_EXECUTED:{name}"
            ));
        }
    }

    let required_formal = policy
        .required_formal_checks
        .get(&candidate.repository)
        .cloned()
        .unwrap_or_default();
    for name in &required_formal {
        let latest = latest_named(
            &evidence.formal_checks,
            name,
            |f| f.name.as_str(),
            |f| f.created_at.as_str(),
            |f| f.id,
        );
        let Some(check) = latest.filter(|f| f.subject_sha == candidate.candidate_commit_sha) else {
            reasons.push(format!("FORMAL_CHECK_MISSING_OR_STALE:{name}"));
            continue;
        };
        let formal_ok = check.id > 0
            && check.status == "PROVED"
            && !check.tool.trim().is_empty()
            && !check.tool_version.trim().is_empty()
            && valid_sha(&check.evidence_sha)
            && !check.evidence_url.trim().is_empty();
        if formal_ok {
            qualified_formal_checks.push(name.clone());
        } else {
            reasons.push(format!(
                "FORMAL_CHECK_NOT_PROVED_OR_PROVENANCE_MISSING:{name}"
            ));
        }
    }
    let qualified = reasons.is_empty();
    QualificationReport {
        schema_version: 1,
        status: if qualified {
            QualificationStatus::Qualified
        } else {
            QualificationStatus::Blocked
        },
        repository: candidate.repository.clone(),
        batch_index: candidate.batch_index,
        manifest_sha256: candidate.manifest_sha256.clone(),
        candidate_commit_sha: candidate.candidate_commit_sha.clone(),
        candidate_tree_sha: candidate.candidate_tree_sha.clone(),
        qualified_workflows,
        qualified_negative_controls,
        qualified_formal_checks,
        reasons,
        remote_promotion_allowed: false,
    }
}
fn run() -> Result<bool, Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && args[0] == "--help" {
        println!("usage: atto-staging-qualify <candidate-receipt.json> <evidence.json> <policy.json> <report.json>");
        return Ok(true);
    }
    if args.len() != 4 {
        return Err("usage: atto-staging-qualify <candidate-receipt.json> <evidence.json> <policy.json> <report.json>".into());
    }
    let candidate: CandidateReceipt = serde_json::from_slice(&fs::read(&args[0])?)?;
    let evidence: QualificationEvidence = serde_json::from_slice(&fs::read(&args[1])?)?;
    let policy: Policy = serde_json::from_slice(&fs::read(&args[2])?)?;
    let report = validate(&candidate, &evidence, &policy);
    fs::write(&args[3], serde_json::to_vec_pretty(&report)?)?;
    println!(
        "{}: report written to {}",
        match report.status {
            QualificationStatus::Qualified => "QUALIFIED",
            QualificationStatus::Blocked => "BLOCKED",
        },
        args[3]
    );
    Ok(report.status == QualificationStatus::Qualified)
}
fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(e) => {
            eprintln!("atto-staging-qualify: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate() -> CandidateReceipt {
        CandidateReceipt {
            schema_version: 1,
            manifest_sha256: "a".repeat(64),
            repository: "atto-lang/atto-source.rs".into(),
            batch_index: 0,
            base_sha: "b".repeat(40),
            candidate_ref: format!(
                "refs/atto-integration/candidates/{}/batch-0",
                "a".repeat(64)
            ),
            candidate_commit_sha: "c".repeat(40),
            candidate_tree_sha: "d".repeat(40),
            source_prs: vec![SourcePr {
                repository: "atto-lang/atto-source.rs".into(),
                number: 10,
                head_sha: "e".repeat(40),
                merge_commit_sha: "f".repeat(40),
            }],
            local_only: true,
            pushed: false,
        }
    }
    fn workflow(id: u64, sha: &str, status: &str, conclusion: Option<&str>) -> WorkflowRun {
        WorkflowRun {
            id,
            name: "CI".into(),
            created_at: format!("2026-12-06T00:00:{id:02}Z"),
            url: format!("https://github.com/atto-lang/test/actions/runs/{id}"),
            head_sha: sha.into(),
            status: status.into(),
            conclusion: conclusion.map(str::to_owned),
            executed_steps: 4,
            jobs: vec![JobEvidence {
                id: 9,
                name: "tests".into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                executed_steps: 3,
            }],
        }
    }
    fn control(id: u64, sha: &str, status: &str) -> NegativeControl {
        NegativeControl {
            id,
            name: "negative-ownership".into(),
            created_at: format!("2026-12-06T00:00:{id:02}Z"),
            candidate_commit_sha: sha.into(),
            status: status.into(),
            executed_tests: 12,
            assertions: 12,
            evidence_sha: "8".repeat(40),
            evidence_url: "https://example.test/negative-control".into(),
        }
    }
    fn formal(id: u64, sha: &str, status: &str) -> FormalCheck {
        FormalCheck {
            id,
            name: "ownership-invariant".into(),
            created_at: format!("2026-12-06T00:00:{id:02}Z"),
            subject_sha: sha.into(),
            status: status.into(),
            tool: "z3".into(),
            tool_version: "4.13.0".into(),
            evidence_sha: "9".repeat(40),
            evidence_url: "https://example.test/proof".into(),
        }
    }
    fn evidence() -> QualificationEvidence {
        QualificationEvidence {
            schema_version: 1,
            candidate_commit_sha: "c".repeat(40),
            candidate_tree_sha: "d".repeat(40),
            manifest_sha256: "a".repeat(64),
            workflow_runs: vec![workflow(1, &"c".repeat(40), "completed", Some("success"))],
            negative_controls: vec![control(1, &"c".repeat(40), "PASSED")],
            formal_checks: vec![formal(1, &"c".repeat(40), "PROVED")],
        }
    }
    fn policy() -> Policy {
        Policy {
            required_workflows: BTreeMap::from([(
                "atto-lang/atto-source.rs".into(),
                vec!["CI".into()],
            )]),
            required_negative_controls: BTreeMap::from([(
                "atto-lang/atto-source.rs".into(),
                vec!["negative-ownership".into()],
            )]),
            required_formal_checks: BTreeMap::from([(
                "atto-lang/atto-source.rs".into(),
                vec!["ownership-invariant".into()],
            )]),
        }
    }
    #[test]
    fn exact_candidate_with_all_evidence_qualifies() {
        let report = validate(&candidate(), &evidence(), &policy());
        assert_eq!(report.status, QualificationStatus::Qualified);
        assert!(!report.remote_promotion_allowed);
    }
    #[test]
    fn wrong_evidence_names_do_not_satisfy_required_policy() {
        let mut e = evidence();
        e.workflow_runs[0].name = "not-CI".into();
        e.negative_controls[0].name = "different-control".into();
        e.formal_checks[0].name = "different-proof".into();
        let report = validate(&candidate(), &e, &policy());
        assert!(report
            .reasons
            .iter()
            .any(|r| r.contains("WORKFLOW_MISSING_OR_STALE")));
        assert!(report
            .reasons
            .iter()
            .any(|r| r.contains("NEGATIVE_CONTROL_MISSING_OR_STALE")));
        assert!(report
            .reasons
            .iter()
            .any(|r| r.contains("FORMAL_CHECK_MISSING_OR_STALE")));
    }
    #[test]
    fn later_wrong_name_record_does_not_mask_valid_required_evidence() {
        let mut e = evidence();
        let mut extra = workflow(2, &"0".repeat(40), "completed", Some("failure"));
        extra.name = "other-workflow".into();
        e.workflow_runs.push(extra);
        let report = validate(&candidate(), &e, &policy());
        assert_eq!(report.status, QualificationStatus::Qualified);
    }
    #[test]
    fn candidate_commit_mismatch_blocks() {
        let mut e = evidence();
        e.candidate_commit_sha = "0".repeat(40);
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .contains(&"EVIDENCE_CANDIDATE_COMMIT_MISMATCH".into()));
    }
    #[test]
    fn stale_workflow_head_blocks() {
        let mut e = evidence();
        e.workflow_runs[0].head_sha = "0".repeat(40);
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("WORKFLOW_MISSING_OR_STALE")));
    }
    #[test]
    fn zero_step_job_blocks() {
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].executed_steps = 0;
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("WORKFLOW_NOT_EXECUTED")));
    }
    #[test]
    fn empty_jobs_block() {
        let mut e = evidence();
        e.workflow_runs[0].jobs.clear();
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("WORKFLOW_NOT_EXECUTED")));
    }
    #[test]
    fn newer_failed_run_overrides_old_success() {
        let mut e = evidence();
        e.workflow_runs
            .push(workflow(2, &"c".repeat(40), "completed", Some("failure")));
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("WORKFLOW_NOT_EXECUTED")));
    }
    #[test]
    fn newer_negative_control_failure_overrides_success() {
        let mut e = evidence();
        e.negative_controls
            .push(control(2, &"c".repeat(40), "FAILED"));
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("NEGATIVE_CONTROL_NOT_PASSED")));
    }
    #[test]
    fn negative_control_zero_tests_blocks() {
        let mut e = evidence();
        e.negative_controls[0].executed_tests = 0;
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("NEGATIVE_CONTROL_NOT_PASSED")));
    }
    #[test]
    fn formal_counterexample_blocks() {
        let mut e = evidence();
        e.formal_checks[0].status = "COUNTEREXAMPLE".into();
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("FORMAL_CHECK_NOT_PROVED")));
    }
    #[test]
    fn candidate_cannot_be_marked_remote() {
        let mut c = candidate();
        c.local_only = false;
        assert!(validate(&c, &evidence(), &policy())
            .reasons
            .iter()
            .any(|r| r.contains("CANDIDATE_NOT_LOCAL_ONLY")));
    }
    #[test]
    fn missing_required_checks_block() {
        let mut p = policy();
        p.required_workflows.clear();
        assert!(validate(&candidate(), &evidence(), &p)
            .reasons
            .contains(&"NO_REQUIRED_WORKFLOW_POLICY".into()));
    }
}
