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
    run_attempt: u32,
    latest_observed_attempt: u32,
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
    run_id: u64,
    run_attempt: u32,
    runner_id: u64,
    head_sha: String,
    name: String,
    status: String,
    conclusion: Option<String>,
    executed_steps: u32,
    #[serde(default)]
    steps: Vec<StepEvidence>,
}
#[derive(Debug, Deserialize)]
struct StepEvidence {
    number: u32,
    name: String,
    status: String,
    conclusion: Option<String>,
    #[serde(default)]
    checkout: Option<CheckoutEvidence>,
}
// A trusted collector must verify the actual observation against the provider's
// attempt/job logs and the reviewed material-step wrapper. These fields alone
// are not attestation authentication or proof of isolation during execution.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckoutEvidence {
    run_id: u64,
    run_attempt: u32,
    job_id: u64,
    runner_id: u64,
    step_number: u32,
    before_commit: String,
    before_tree: String,
    after_commit: String,
    after_tree: String,
    before_clean: bool,
    after_clean: bool,
    manifest_sha256: String,
    evidence_sha256: String,
}
fn checkout_ok(step: &StepEvidence, job: &JobEvidence, candidate: &CandidateReceipt) -> bool {
    step.checkout.as_ref().is_some_and(|w| {
        w.run_id == job.run_id
            && w.run_attempt == job.run_attempt
            && w.job_id == job.id
            && w.runner_id == job.runner_id
            && w.step_number == step.number
            && w.before_commit == candidate.candidate_commit_sha
            && w.after_commit == candidate.candidate_commit_sha
            && w.before_tree == candidate.candidate_tree_sha
            && w.after_tree == candidate.candidate_tree_sha
            && w.before_clean
            && w.after_clean
            && w.manifest_sha256 == candidate.manifest_sha256
            && w.evidence_sha256.len() == 64
            && valid_sha(&w.evidence_sha256)
    })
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
    #[serde(default)]
    required_jobs: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    #[serde(default)]
    required_material_steps: BTreeMap<String, BTreeMap<String, BTreeMap<String, Vec<String>>>>,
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
// This is structural evidence only; the caller must authenticate the workflow and policy.
fn material_steps_ok(job: &JobEvidence, required: &[String], candidate: &CandidateReceipt) -> bool {
    if required.is_empty() || !unique_nonempty_names(required) || job.steps.is_empty() {
        return false;
    }
    let mut numbers = BTreeSet::new();
    if !job.steps.iter().all(|s| {
        s.number > 0
            && numbers.insert(s.number)
            && !s.name.trim().is_empty()
            && s.status == "completed"
            && matches!(s.conclusion.as_deref(), Some("success" | "skipped"))
    }) {
        return false;
    }
    let executed = job
        .steps
        .iter()
        .filter(|s| s.conclusion.as_deref() == Some("success"))
        .count();
    if executed != job.executed_steps as usize {
        return false;
    }
    required.iter().all(|name| {
        let mut matches = job.steps.iter().filter(|s| &s.name == name);
        matches.next().is_some_and(|s| {
            s.conclusion.as_deref() == Some("success") && checkout_ok(s, job, candidate)
        }) && matches.next().is_none()
    })
}

fn valid_sha(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}
// Only canonical UTC whole-second timestamps are admitted. Their lexical order is chronological.
fn canonical_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return false;
    }
    let parse = |i: usize, j: usize| -> Option<u32> {
        let part = &b[i..j];
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(part.iter().fold(0, |n, &v| n * 10 + u32::from(v - b'0')))
    };
    let (Some(y), Some(m), Some(d), Some(h), Some(min), Some(sec)) = (
        parse(0, 4),
        parse(5, 7),
        parse(8, 10),
        parse(11, 13),
        parse(14, 16),
        parse(17, 19),
    ) else {
        return false;
    };
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    y > 0 && d >= 1 && d <= max && h < 24 && min < 60 && sec < 60
}
fn unique_nonempty_names(names: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    names
        .iter()
        .all(|n| !n.is_empty() && n.trim() == n && seen.insert(n))
}
fn unique_receipts<T>(items: &[T], id: impl Fn(&T) -> u64, time: impl Fn(&T) -> &str) -> bool {
    let mut seen = BTreeSet::new();
    items
        .iter()
        .all(|x| id(x) > 0 && seen.insert(id(x)) && canonical_timestamp(time(x)))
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
    if candidate.manifest_sha256.len() != 64 || !valid_sha(&candidate.manifest_sha256) {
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
    if let Some(last) = candidate.source_prs.last() {
        if last.merge_commit_sha != candidate.candidate_commit_sha {
            reasons.push("SOURCE_PR_TAIL_COMMIT_MISMATCH".into());
        }
    }
    let oid_width = candidate.candidate_commit_sha.len();
    if candidate.base_sha.len() != oid_width || candidate.candidate_tree_sha.len() != oid_width {
        reasons.push("MIXED_CANDIDATE_GIT_OBJECT_FORMAT".into());
    }
    let mut source_ids = BTreeSet::new();
    for source in &candidate.source_prs {
        if source.repository != candidate.repository
            || !valid_repo(&source.repository)
            || source.number == 0
            || !valid_sha(&source.head_sha)
            || !valid_sha(&source.merge_commit_sha)
            || source.head_sha.len() != oid_width
            || source.merge_commit_sha.len() != oid_width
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
    if evidence.schema_version != 4 {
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

    if !unique_receipts(&evidence.workflow_runs, |x| x.id, |x| x.created_at.as_str()) {
        reasons.push("INVALID_OR_DUPLICATE_WORKFLOW_ID_OR_TIMESTAMP".into());
    }
    // A trusted collector must supply the current provider attempt and its jobs.
    // These structural checks do not authenticate the collector or prove freshness.
    for run in &evidence.workflow_runs {
        if run.run_attempt == 0 || run.run_attempt != run.latest_observed_attempt {
            reasons.push(format!("WORKFLOW_ATTEMPT_NOT_CURRENT:{}", run.id));
        }
        if !run.jobs.iter().all(|job| {
            job.run_id == run.id
                && job.run_attempt == run.run_attempt
                && job.head_sha == run.head_sha
        }) {
            reasons.push(format!("JOB_WORKFLOW_ATTEMPT_MISMATCH:{}", run.id));
        }
    }
    let mut all_job_ids = BTreeSet::new();
    if !evidence
        .workflow_runs
        .iter()
        .flat_map(|r| r.jobs.iter())
        .all(|j| j.id > 0 && all_job_ids.insert(j.id))
    {
        reasons.push("INVALID_OR_REUSED_GLOBAL_JOB_ID".into());
    }
    if !unique_receipts(
        &evidence.negative_controls,
        |x| x.id,
        |x| x.created_at.as_str(),
    ) {
        reasons.push("INVALID_OR_DUPLICATE_CONTROL_ID_OR_TIMESTAMP".into());
    }
    if !unique_receipts(&evidence.formal_checks, |x| x.id, |x| x.created_at.as_str()) {
        reasons.push("INVALID_OR_DUPLICATE_FORMAL_ID_OR_TIMESTAMP".into());
    }
    let required_workflows = policy
        .required_workflows
        .get(&candidate.repository)
        .cloned()
        .unwrap_or_default();
    if required_workflows.is_empty() {
        reasons.push("NO_REQUIRED_WORKFLOW_POLICY".into());
    }
    if !unique_nonempty_names(&required_workflows) {
        reasons.push("INVALID_OR_DUPLICATE_WORKFLOW_POLICY_NAME".into());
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
        let Some(expected_jobs) = policy
            .required_jobs
            .get(&candidate.repository)
            .and_then(|m| m.get(name))
        else {
            reasons.push(format!("NO_REQUIRED_JOB_ROSTER:{name}"));
            continue;
        };
        if expected_jobs.is_empty() || !unique_nonempty_names(expected_jobs) {
            reasons.push(format!("INVALID_REQUIRED_JOB_ROSTER:{name}"));
            continue;
        }
        let actual_jobs = run
            .jobs
            .iter()
            .map(|j| j.name.as_str())
            .collect::<BTreeSet<_>>();
        let expected_names = expected_jobs
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        if actual_jobs != expected_names || run.jobs.len() != expected_jobs.len() {
            reasons.push(format!("REQUIRED_JOB_ROSTER_MISMATCH:{name}"));
            continue;
        }
        let Some(material_policy) = policy
            .required_material_steps
            .get(&candidate.repository)
            .and_then(|m| m.get(name))
        else {
            reasons.push(format!("NO_REQUIRED_MATERIAL_STEP_POLICY:{name}"));
            continue;
        };
        if material_policy.len() != expected_jobs.len()
            || !run.jobs.iter().all(|job| {
                material_policy
                    .get(&job.name)
                    .is_some_and(|required| material_steps_ok(job, required, candidate))
            })
        {
            reasons.push(format!("REQUIRED_MATERIAL_STEPS_NOT_VERIFIED:{name}"));
            continue;
        }
        let step_sum = run
            .jobs
            .iter()
            .map(|j| u64::from(j.executed_steps))
            .sum::<u64>();
        let run_ok = step_sum == u64::from(run.executed_steps)
            && run.id > 0
            && !run.url.trim().is_empty()
            && !run.created_at.trim().is_empty()
            && run.status == "completed"
            && run.conclusion.as_deref() == Some("success")
            && run.executed_steps > 0
            && !run.jobs.is_empty()
            && {
                let mut job_ids = BTreeSet::new();
                run.jobs.iter().all(|j| job_ids.insert(j.id))
            }
            && run.jobs.iter().all(|j| {
                j.id > 0
                    && j.runner_id > 0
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
    if !unique_nonempty_names(&required_controls) {
        reasons.push("INVALID_OR_DUPLICATE_NEGATIVE_CONTROL_POLICY_NAME".into());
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
    if !unique_nonempty_names(&required_formal) {
        reasons.push("INVALID_OR_DUPLICATE_FORMAL_POLICY_NAME".into());
    }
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
                merge_commit_sha: "c".repeat(40),
            }],
            local_only: true,
            pushed: false,
        }
    }
    fn test_steps(count: u32, run_id: u64, job_id: u64, sha: &str) -> Vec<StepEvidence> {
        (1..=count)
            .map(|number| StepEvidence {
                number,
                name: if number == 1 {
                    "Execute tests".into()
                } else {
                    format!("Other {number}")
                },
                status: "completed".into(),
                conclusion: Some("success".into()),
                checkout: Some(CheckoutEvidence {
                    run_id,
                    run_attempt: 1,
                    job_id,
                    runner_id: 42,
                    step_number: number,
                    before_commit: sha.into(),
                    after_commit: sha.into(),
                    before_tree: "d".repeat(40),
                    after_tree: "d".repeat(40),
                    before_clean: true,
                    after_clean: true,
                    manifest_sha256: "a".repeat(64),
                    evidence_sha256: "8".repeat(64),
                }),
            })
            .collect()
    }
    fn workflow(id: u64, sha: &str, status: &str, conclusion: Option<&str>) -> WorkflowRun {
        WorkflowRun {
            id,
            run_attempt: 1,
            latest_observed_attempt: 1,
            name: "CI".into(),
            created_at: format!("2026-12-06T00:00:{id:02}Z"),
            url: format!("https://github.com/atto-lang/test/actions/runs/{id}"),
            head_sha: sha.into(),
            status: status.into(),
            conclusion: conclusion.map(str::to_owned),
            executed_steps: 3,
            jobs: vec![JobEvidence {
                id: id * 10 + 9,
                run_id: id,
                run_attempt: 1,
                runner_id: 42,
                head_sha: sha.into(),
                name: "tests".into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                executed_steps: 3,
                steps: test_steps(3, id, id * 10 + 9, sha),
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
            schema_version: 4,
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
            required_jobs: BTreeMap::from([(
                "atto-lang/atto-source.rs".into(),
                BTreeMap::from([("CI".into(), vec!["tests".into()])]),
            )]),
            required_material_steps: BTreeMap::from([(
                "atto-lang/atto-source.rs".into(),
                BTreeMap::from([(
                    "CI".into(),
                    BTreeMap::from([("tests".into(), vec!["Execute tests".into()])]),
                )]),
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
        let report = validate(&candidate(), &e, &policy());
        assert_eq!(report.status, QualificationStatus::Blocked);
        assert!(report
            .reasons
            .iter()
            .any(|r| r.contains("REQUIRED_MATERIAL_STEPS_NOT_VERIFIED")));
    }
    #[test]
    fn empty_jobs_block() {
        let mut e = evidence();
        e.workflow_runs[0].jobs.clear();
        assert!(validate(&candidate(), &e, &policy())
            .reasons
            .iter()
            .any(|r| r.contains("REQUIRED_JOB_ROSTER_MISMATCH")));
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
    fn malformed_timestamp_and_duplicate_ids_block() {
        let mut e = evidence();
        e.workflow_runs
            .push(workflow(1, &"c".repeat(40), "completed", Some("success")));
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.negative_controls[0].created_at = "2026-02-30T00:00:00Z".into();
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.formal_checks[0].created_at = "2026-12-06T00:00:01+00:00".into();
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
    }
    #[test]
    fn duplicate_jobs_and_policy_block() {
        let mut e = evidence();
        e.workflow_runs[0].jobs.push(JobEvidence {
            id: 19,
            run_id: 1,
            run_attempt: 1,
            runner_id: 42,
            head_sha: "c".repeat(40),
            name: "other".into(),
            status: "completed".into(),
            conclusion: Some("success".into()),
            executed_steps: 1,
            steps: test_steps(1, 1, 19, &"c".repeat(40)),
        });
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut p = policy();
        p.required_workflows
            .values_mut()
            .next()
            .unwrap()
            .push("CI".into());
        assert_eq!(
            validate(&candidate(), &evidence(), &p).status,
            QualificationStatus::Blocked
        );
    }
    #[test]
    fn zero_oid_and_cross_repository_source_block() {
        let mut c = candidate();
        c.base_sha = "0".repeat(40);
        assert_eq!(
            validate(&c, &evidence(), &policy()).status,
            QualificationStatus::Blocked
        );
        let mut c = candidate();
        c.source_prs[0].repository = "atto-lang/atto-source.java".into();
        assert_eq!(
            validate(&c, &evidence(), &policy()).status,
            QualificationStatus::Blocked
        );
    }
    #[test]
    fn source_tail_and_object_format_are_bound() {
        let mut c = candidate();
        c.source_prs[0].merge_commit_sha = "f".repeat(40);
        let report = validate(&c, &evidence(), &policy());
        assert_eq!(report.status, QualificationStatus::Blocked);
        assert!(report
            .reasons
            .contains(&"SOURCE_PR_TAIL_COMMIT_MISMATCH".into()));
        let mut c = candidate();
        c.candidate_tree_sha = "d".repeat(64);
        let mut e = evidence();
        e.candidate_tree_sha = c.candidate_tree_sha.clone();
        let report = validate(&c, &e, &policy());
        assert_eq!(report.status, QualificationStatus::Blocked);
        assert!(report
            .reasons
            .contains(&"MIXED_CANDIDATE_GIT_OBJECT_FORMAT".into()));
        let mut c = candidate();
        c.source_prs[0].head_sha = "e".repeat(64);
        assert_eq!(
            validate(&c, &evidence(), &policy()).status,
            QualificationStatus::Blocked
        );
    }
    #[test]
    fn timestamp_calendar_controls() {
        for t in ["2000-02-29T23:59:59Z", "2026-12-07T00:00:00Z"] {
            assert!(canonical_timestamp(t));
        }
        for t in [
            "1900-02-29T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-12-07T24:00:00Z",
            "2026-12-07T00:00:60Z",
            "2026-00-07T00:00:00Z",
            "0000-01-01T00:00:00Z",
        ] {
            assert!(!canonical_timestamp(t));
        }
    }
    #[test]
    fn global_job_replay_blocks_even_in_unrelated_workflow() {
        let mut e = evidence();
        let mut extra = workflow(2, &"c".repeat(40), "completed", Some("success"));
        extra.name = "other-workflow".into();
        extra.jobs[0].id = e.workflow_runs[0].jobs[0].id;
        e.workflow_runs.push(extra);
        let report = validate(&candidate(), &e, &policy());
        assert!(report
            .reasons
            .iter()
            .any(|r| r == "INVALID_OR_REUSED_GLOBAL_JOB_ID"));
        e.workflow_runs[1].jobs[0].id = 29;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Qualified
        );
    }
    #[test]
    fn replayed_job_across_two_required_workflows_blocks() {
        let mut e = evidence();
        let mut second = workflow(2, &"c".repeat(40), "completed", Some("success"));
        second.name = "second-CI".into();
        second.jobs[0].id = e.workflow_runs[0].jobs[0].id;
        e.workflow_runs.push(second);
        let mut p = policy();
        p.required_workflows
            .get_mut("atto-lang/atto-source.rs")
            .unwrap()
            .push("second-CI".into());
        p.required_jobs
            .get_mut("atto-lang/atto-source.rs")
            .unwrap()
            .insert("second-CI".into(), vec!["tests".into()]);
        p.required_material_steps
            .get_mut("atto-lang/atto-source.rs")
            .unwrap()
            .insert(
                "second-CI".into(),
                BTreeMap::from([("tests".into(), vec!["Execute tests".into()])]),
            );
        let report = validate(&candidate(), &e, &p);
        assert!(report
            .reasons
            .contains(&"INVALID_OR_REUSED_GLOBAL_JOB_ID".into()));
        assert_eq!(report.status, QualificationStatus::Blocked);
        e.workflow_runs[1].jobs[0].id = 29;
        assert_eq!(
            validate(&candidate(), &e, &p).status,
            QualificationStatus::Qualified
        );
    }

    #[test]
    fn job_roster_and_step_total_are_mandatory() {
        let mut p = policy();
        p.required_jobs.clear();
        assert_eq!(
            validate(&candidate(), &evidence(), &p).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].executed_steps = 4;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        e.workflow_runs[0].executed_steps = 3;
        e.workflow_runs[0].jobs[0].name = "wrong-name".into();
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
    }
    #[test]
    fn bounded_roster_replay_and_step_consistency() {
        let mut p = policy();
        p.required_jobs
            .get_mut("atto-lang/atto-source.rs")
            .unwrap()
            .get_mut("CI")
            .unwrap()
            .push("native-aot".into());
        p.required_material_steps
            .get_mut("atto-lang/atto-source.rs")
            .unwrap()
            .get_mut("CI")
            .unwrap()
            .insert("native-aot".into(), vec!["Execute tests".into()]);
        for first in 0..3 {
            for second in 0..3 {
                for first_steps in 0..3 {
                    for second_steps in 0..3 {
                        for total in 0..5 {
                            for replay in [false, true] {
                                let mut e = evidence();
                                let names = ["tests", "native-aot", "unexpected"];
                                let run = &mut e.workflow_runs[0];
                                run.jobs[0].name = names[first].into();
                                run.jobs[0].executed_steps = first_steps;
                                run.jobs[0].steps = test_steps(first_steps, 1, 19, &"c".repeat(40));
                                run.jobs.push(JobEvidence {
                                    id: if replay { 19 } else { 20 },
                                    run_id: 1,
                                    run_attempt: 1,
                                    runner_id: 42,
                                    head_sha: "c".repeat(40),
                                    name: names[second].into(),
                                    status: "completed".into(),
                                    conclusion: Some("success".into()),
                                    executed_steps: second_steps,
                                    steps: test_steps(
                                        second_steps,
                                        1,
                                        if replay { 19 } else { 20 },
                                        &"c".repeat(40),
                                    ),
                                });
                                run.executed_steps = total;
                                let expected = ((first == 0 && second == 1)
                                    || (first == 1 && second == 0))
                                    && first_steps > 0
                                    && second_steps > 0
                                    && total == first_steps + second_steps
                                    && !replay;
                                assert_eq!(
                                    validate(&candidate(), &e, &p).status
                                        == QualificationStatus::Qualified,
                                    expected
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn material_step_receipts_fail_closed() {
        let mut e = evidence();
        let mut p = policy();
        p.required_material_steps.clear();
        assert_eq!(
            validate(&candidate(), &e, &p).status,
            QualificationStatus::Blocked
        );
        e.workflow_runs[0].jobs[0].steps.clear();
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[0].name = "Set up job".into();
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[0].conclusion = Some("skipped".into());
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[1].name = "Execute tests".into();
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[1].number = 1;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[1].conclusion = Some("failure".into());
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[1].conclusion = Some("skipped".into());
        e.workflow_runs[0].jobs[0].executed_steps = 2;
        e.workflow_runs[0].executed_steps = 2;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Qualified
        );
    }

    #[test]
    fn workflow_attempt_and_job_identity_are_bound() {
        let mut e = evidence();
        e.workflow_runs[0].latest_observed_attempt = 2;
        let report = validate(&candidate(), &e, &policy());
        assert_eq!(report.status, QualificationStatus::Blocked);
        assert!(report
            .reasons
            .iter()
            .any(|r| r == "WORKFLOW_ATTEMPT_NOT_CURRENT:1"));
        e.workflow_runs[0].run_attempt = 2;
        let report = validate(&candidate(), &e, &policy());
        assert_eq!(report.status, QualificationStatus::Blocked);
        assert!(report
            .reasons
            .iter()
            .any(|r| r == "JOB_WORKFLOW_ATTEMPT_MISMATCH:1"));
        e.workflow_runs[0].jobs[0].run_attempt = 2;
        for step in &mut e.workflow_runs[0].jobs[0].steps {
            step.checkout.as_mut().unwrap().run_attempt = 2;
        }
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Qualified
        );
        e.workflow_runs[0].jobs[0].run_id = 2;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.workflow_runs[0].run_attempt = 0;
        e.workflow_runs[0].latest_observed_attempt = 0;
        e.workflow_runs[0].jobs[0].run_attempt = 0;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        let mut e = evidence();
        e.schema_version = 1;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
    }

    #[test]
    fn runner_and_job_head_must_be_bound() {
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].runner_id = 0;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        e.workflow_runs[0].jobs[0].runner_id = 42;
        e.workflow_runs[0].jobs[0].head_sha = "b".repeat(40);
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
        e.workflow_runs[0].jobs[0].head_sha = "c".repeat(40);
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Qualified
        );
        e.schema_version = 2;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
    }
    #[test]
    fn checkout_observations_are_bound_to_material_step_and_tree() {
        for variant in 0..15 {
            let mut e = evidence();
            let step = &mut e.workflow_runs[0].jobs[0].steps[0];
            if variant == 0 {
                step.checkout = None;
            } else {
                let w = step.checkout.as_mut().unwrap();
                match variant {
                    1 => w.run_id = 2,
                    2 => w.run_attempt = 2,
                    3 => w.job_id = 20,
                    4 => w.runner_id = 43,
                    5 => w.step_number = 2,
                    6 => w.before_commit = "b".repeat(40),
                    7 => w.after_commit = "b".repeat(40),
                    8 => w.before_tree = "e".repeat(40),
                    9 => w.after_tree = "e".repeat(40),
                    10 => w.before_clean = false,
                    11 => w.after_clean = false,
                    12 => w.manifest_sha256 = "f".repeat(64),
                    13 => w.evidence_sha256 = "8".repeat(40),
                    14 => w.evidence_sha256 = "0".repeat(64),
                    _ => unreachable!(),
                }
            }
            assert_eq!(
                validate(&candidate(), &e, &policy()).status,
                QualificationStatus::Blocked
            );
        }
        let mut e = evidence();
        e.workflow_runs[0].jobs[0].steps[1].checkout = None;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Qualified
        );
        e.schema_version = 3;
        assert_eq!(
            validate(&candidate(), &e, &policy()).status,
            QualificationStatus::Blocked
        );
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
