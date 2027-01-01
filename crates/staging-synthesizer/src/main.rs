//! Deterministic, fail-closed staging manifest planner. It never writes Git refs.
use atto_integration_core::{changed_paths_overlap, valid_path_inventory};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs,
    process::ExitCode,
};

#[derive(Debug, Deserialize)]
struct Snapshot {
    schema_version: u32,
    collected_at: String,
    repositories: Vec<RepositorySnapshot>,
}
#[derive(Debug, Deserialize)]
struct RepositorySnapshot {
    repository: String,
    pulls: Vec<PullSnapshot>,
    truncated: bool,
}
#[derive(Debug, Deserialize)]
struct PullSnapshot {
    repository: String,
    number: u64,
    title: String,
    url: String,
    state: String,
    merged: bool,
    draft: bool,
    mergeable: Option<bool>,
    base_ref: String,
    base_sha: String,
    head_ref: String,
    head_sha: String,
    changed_paths: Vec<String>,
    explicit_dependencies: Vec<DependencyIdentity>,
    approved_reviewers: Vec<String>,
    workflow_runs: Vec<WorkflowSnapshot>,
}
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct DependencyIdentity {
    repository: String,
    pull_request: u64,
}
#[derive(Debug, Deserialize)]
struct WorkflowSnapshot {
    id: u64,
    run_attempt: u32,
    latest_observed_attempt: u32,
    name: String,
    status: String,
    conclusion: Option<String>,
    head_sha: String,
    created_at: String,
    jobs: Vec<JobSnapshot>,
    executed_steps: u32,
}
#[derive(Debug, Deserialize)]
struct JobSnapshot {
    run_id: u64,
    run_attempt: u32,
    runner_id: u64,
    head_sha: String,
    status: String,
    conclusion: Option<String>,
    executed_steps: u32,
}
#[derive(Debug, Deserialize)]
struct Policy {
    default_min_approvals: usize,
    max_batch_size: usize,
    required_workflows: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    min_approvals: BTreeMap<String, usize>,
}
#[derive(Debug, Clone, Serialize)]
struct PlannedCandidate {
    repository: String,
    pull_request: u64,
    title: String,
    url: String,
    base_ref: String,
    base_sha: String,
    head_ref: String,
    head_sha: String,
    changed_paths: Vec<String>,
    depends_on: Vec<DependencyIdentity>,
    approved_reviewers: Vec<String>,
    required_workflows: Vec<String>,
}
#[derive(Debug, Serialize)]
struct Batch {
    index: usize,
    repository: String,
    base_sha: String,
    candidates: Vec<PlannedCandidate>,
}
#[derive(Debug, Serialize)]
struct Blocked {
    repository: String,
    pull_request: u64,
    reasons: Vec<String>,
}
#[derive(Debug, Serialize)]
struct ManifestBody {
    schema_version: u32,
    source_snapshot_collected_at: String,
    strategy: String,
    dry_run: bool,
    batches: Vec<Batch>,
    blocked: Vec<Blocked>,
}
#[derive(Debug, Serialize)]
struct Manifest {
    manifest_sha256: String,
    body: ManifestBody,
}

fn sha_valid(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn qualification_reasons(pr: &PullSnapshot, policy: &Policy) -> Vec<String> {
    let mut reasons = Vec::new();
    if pr.state != "open" || pr.merged {
        reasons.push("PR_NOT_OPEN".into());
    }
    if pr.draft {
        reasons.push("DRAFT".into());
    }
    if pr.mergeable != Some(true) {
        reasons.push("MERGEABILITY_NOT_CONFIRMED".into());
    }
    if !sha_valid(&pr.base_sha) {
        reasons.push("INVALID_BASE_SHA".into());
    }
    if !sha_valid(&pr.head_sha) {
        reasons.push("INVALID_HEAD_SHA".into());
    }
    if !valid_path_inventory(&pr.changed_paths) {
        reasons.push("INVALID_OR_EMPTY_PATH_INVENTORY".into());
    }
    let required = policy
        .required_workflows
        .get(&pr.repository)
        .cloned()
        .unwrap_or_default();
    if required.is_empty() {
        reasons.push("NO_REQUIRED_WORKFLOW_POLICY".into());
    }
    let min = policy
        .min_approvals
        .get(&pr.repository)
        .copied()
        .unwrap_or(policy.default_min_approvals);
    if pr.approved_reviewers.len() < min {
        reasons.push(format!(
            "INSUFFICIENT_APPROVALS:{}<{min}",
            pr.approved_reviewers.len()
        ));
    }
    for name in &required {
        let matching = pr
            .workflow_runs
            .iter()
            .filter(|r| r.name == *name && r.head_sha == pr.head_sha)
            .collect::<Vec<_>>();
        if matching.is_empty() {
            reasons.push(format!("REQUIRED_WORKFLOW_MISSING_OR_STALE:{name}"));
            continue;
        }
        let latest = matching
            .into_iter()
            .max_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        let passed = latest
            .map(|r| {
                r.id > 0
                    && r.run_attempt > 0
                    && r.run_attempt == r.latest_observed_attempt
                    && r.status == "completed"
                    && r.conclusion.as_deref() == Some("success")
                    && r.executed_steps > 0
                    && !r.jobs.is_empty()
                    && r.jobs.iter().all(|j| {
                        j.run_id == r.id
                            && j.run_attempt == r.run_attempt
                            && j.runner_id > 0
                            && j.head_sha == r.head_sha
                            && j.status == "completed"
                            && j.conclusion.as_deref() == Some("success")
                            && j.executed_steps > 0
                    })
            })
            .unwrap_or(false);
        if !passed {
            reasons.push(format!("REQUIRED_WORKFLOW_LATEST_RUN_NOT_QUALIFIED:{name}"));
        }
    }
    reasons
}
fn plan(snapshot: Snapshot, policy: Policy) -> Result<Manifest, Box<dyn Error>> {
    if snapshot.schema_version != 1 {
        return Err("unsupported discovery snapshot schema".into());
    }
    if policy.max_batch_size == 0 || policy.max_batch_size > 15 {
        return Err("max_batch_size must be between 1 and 15".into());
    }
    let mut all = BTreeMap::<(String, u64), PullSnapshot>::new();
    for repo in snapshot.repositories {
        if repo.truncated {
            return Err(format!(
                "repository {} snapshot is truncated; refusing incomplete plan",
                repo.repository
            )
            .into());
        }
        for pr in repo.pulls {
            all.insert((pr.repository.clone(), pr.number), pr);
        }
    }
    let mut eligible = BTreeMap::<(String, u64), PlannedCandidate>::new();
    let mut blocked = Vec::new();
    for (key, pr) in &all {
        let reasons = qualification_reasons(pr, &policy);
        if reasons.is_empty() {
            eligible.insert(
                key.clone(),
                PlannedCandidate {
                    repository: pr.repository.clone(),
                    pull_request: pr.number,
                    title: pr.title.clone(),
                    url: pr.url.clone(),
                    base_ref: pr.base_ref.clone(),
                    base_sha: pr.base_sha.clone(),
                    head_ref: pr.head_ref.clone(),
                    head_sha: pr.head_sha.clone(),
                    changed_paths: pr.changed_paths.clone(),
                    depends_on: pr.explicit_dependencies.clone(),
                    approved_reviewers: pr.approved_reviewers.clone(),
                    required_workflows: policy
                        .required_workflows
                        .get(&pr.repository)
                        .cloned()
                        .unwrap_or_default(),
                },
            );
        } else {
            blocked.push(Blocked {
                repository: pr.repository.clone(),
                pull_request: pr.number,
                reasons,
            });
        }
    }
    // Iteratively reject candidates whose declared prerequisites are absent or ineligible.
    loop {
        let keys = eligible.keys().cloned().collect::<Vec<_>>();
        let mut remove = Vec::new();
        for key in keys {
            for dep in &eligible[&key].depends_on {
                let dk = (dep.repository.clone(), dep.pull_request);
                if !all.contains_key(&dk) || !eligible.contains_key(&dk) {
                    remove.push((
                        key.clone(),
                        format!(
                            "DEPENDENCY_NOT_QUALIFIED:{}#{}",
                            dep.repository, dep.pull_request
                        ),
                    ));
                }
            }
        }
        if remove.is_empty() {
            break;
        }
        for (key, reason) in remove {
            if eligible.remove(&key).is_some() {
                blocked.push(Blocked {
                    repository: key.0,
                    pull_request: key.1,
                    reasons: vec![reason],
                });
            }
        }
    }
    let mut order = Vec::new();
    let mut done = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    fn visit(
        key: &(String, u64),
        items: &BTreeMap<(String, u64), PlannedCandidate>,
        done: &mut BTreeSet<(String, u64)>,
        visiting: &mut BTreeSet<(String, u64)>,
        out: &mut Vec<(String, u64)>,
    ) -> Result<(), String> {
        if done.contains(key) {
            return Ok(());
        }
        if !visiting.insert(key.clone()) {
            return Err(format!("dependency cycle at {}#{}", key.0, key.1));
        }
        let c = items
            .get(key)
            .ok_or_else(|| format!("missing candidate {}#{}", key.0, key.1))?;
        for dep in &c.depends_on {
            let dk = (dep.repository.clone(), dep.pull_request);
            if items.contains_key(&dk) {
                visit(&dk, items, done, visiting, out)?;
            }
        }
        visiting.remove(key);
        done.insert(key.clone());
        out.push(key.clone());
        Ok(())
    }
    for key in eligible.keys().cloned().collect::<Vec<_>>() {
        visit(&key, &eligible, &mut done, &mut visiting, &mut order)?;
    }
    let mut batches: Vec<Batch> = Vec::new();
    for key in order {
        let candidate = eligible[&key].clone();
        let paths = candidate
            .changed_paths
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut placed = false;
        if let Some(batch) = batches.last_mut() {
            let same_repo = batch.repository == candidate.repository;
            let same_base = batch.base_sha == candidate.base_sha;
            let overlaps = same_repo
                && batch
                    .candidates
                    .iter()
                    .any(|c| changed_paths_overlap(&paths, &c.changed_paths));
            let dependency_pair = batch.candidates.iter().any(|c| {
                candidate.depends_on.contains(&DependencyIdentity {
                    repository: c.repository.clone(),
                    pull_request: c.pull_request,
                }) || c.depends_on.contains(&DependencyIdentity {
                    repository: candidate.repository.clone(),
                    pull_request: candidate.pull_request,
                })
            });
            if same_repo
                && same_base
                && !overlaps
                && !dependency_pair
                && batch.candidates.len() < policy.max_batch_size
            {
                batch.candidates.push(candidate.clone());
                placed = true;
            }
        }
        if !placed {
            let index = batches.len();
            batches.push(Batch {
                index,
                repository: candidate.repository.clone(),
                base_sha: candidate.base_sha.clone(),
                candidates: vec![candidate],
            });
        }
    }
    blocked.sort_by(|a, b| (&a.repository, a.pull_request).cmp(&(&b.repository, b.pull_request)));
    let body = ManifestBody {
        schema_version: 1,
        source_snapshot_collected_at: snapshot.collected_at,
        strategy: "dry-run-only; no refs, commits, or PRs modified".into(),
        dry_run: true,
        batches,
        blocked,
    };
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&body)?));
    Ok(Manifest {
        manifest_sha256: digest,
        body,
    })
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("atto-staging-plan: {e}");
            ExitCode::FAILURE
        }
    }
}
fn run() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && args[0] == "--help" {
        println!("usage: atto-staging-plan <snapshot.json> <policy.json> <manifest.json>");
        return Ok(());
    }
    if args.len() != 3 {
        return Err(
            "usage: atto-staging-plan <snapshot.json> <policy.json> <manifest.json>".into(),
        );
    }
    let snapshot: Snapshot = serde_json::from_str(&fs::read_to_string(&args[0])?)?;
    let policy: Policy = serde_json::from_str(&fs::read_to_string(&args[1])?)?;
    let manifest = plan(snapshot, policy)?;
    fs::write(&args[2], serde_json::to_vec_pretty(&manifest)?)?;
    println!(
        "manifest {} written; dry-run only",
        manifest.manifest_sha256
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn workflow(sha: &str) -> WorkflowSnapshot {
        WorkflowSnapshot {
            id: 1,
            run_attempt: 1,
            latest_observed_attempt: 1,
            name: "ci".into(),
            status: "completed".into(),
            conclusion: Some("success".into()),
            head_sha: sha.into(),
            created_at: "2026-12-06T00:00:00Z".into(),
            jobs: vec![JobSnapshot {
                run_id: 1,
                run_attempt: 1,
                runner_id: 42,
                head_sha: sha.into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                executed_steps: 3,
            }],
            executed_steps: 3,
        }
    }
    fn candidate(n: u64, sha: &str, paths: Vec<&str>) -> PullSnapshot {
        PullSnapshot {
            repository: "atto-lang/atto-source.rs".into(),
            number: n,
            title: format!("PR {n}"),
            url: "https://example.test/pr".into(),
            state: "open".into(),
            merged: false,
            draft: false,
            mergeable: Some(true),
            base_ref: "main".into(),
            base_sha: "a".repeat(40),
            head_ref: format!("branch-{n}"),
            head_sha: sha.into(),
            changed_paths: paths.into_iter().map(str::to_owned).collect(),
            explicit_dependencies: vec![],
            approved_reviewers: vec!["reviewer".into()],
            workflow_runs: vec![workflow(sha)],
        }
    }
    fn snapshot(pulls: Vec<PullSnapshot>) -> Snapshot {
        Snapshot {
            schema_version: 1,
            collected_at: "test".into(),
            repositories: vec![RepositorySnapshot {
                repository: "atto-lang/atto-source.rs".into(),
                pulls,
                truncated: false,
            }],
        }
    }
    fn policy() -> Policy {
        Policy {
            default_min_approvals: 1,
            max_batch_size: 15,
            required_workflows: BTreeMap::from([(
                "atto-lang/atto-source.rs".into(),
                vec!["ci".into()],
            )]),
            min_approvals: BTreeMap::new(),
        }
    }
    #[test]
    fn deterministic_dry_run_batches_independent_changes() {
        let m = plan(
            snapshot(vec![
                candidate(1, &"b".repeat(40), vec!["src/a.rs"]),
                candidate(2, &"c".repeat(40), vec!["src/b.rs"]),
            ]),
            policy(),
        )
        .unwrap();
        assert!(m.body.dry_run);
        assert_eq!(m.body.batches.len(), 1);
        assert_eq!(m.body.batches[0].candidates.len(), 2);
        assert_eq!(m.manifest_sha256.len(), 64);
    }
    #[test]
    fn stale_attempt_and_foreign_jobs_block_planning() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        p.workflow_runs[0].latest_observed_attempt = 2;
        assert!(!qualification_reasons(&p, &policy()).is_empty());
        p.workflow_runs[0].run_attempt = 2;
        assert!(!qualification_reasons(&p, &policy()).is_empty());
        p.workflow_runs[0].jobs[0].run_attempt = 2;
        assert!(qualification_reasons(&p, &policy()).is_empty());
        p.workflow_runs[0].jobs[0].run_id = 99;
        assert!(!qualification_reasons(&p, &policy()).is_empty());
    }
    #[test]
    fn newer_failed_run_overrides_older_success() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        let mut newer = workflow(&"b".repeat(40));
        newer.id = 2;
        newer.jobs[0].run_id = 2;
        newer.created_at = "2026-12-07T00:00:00Z".into();
        newer.conclusion = Some("failure".into());
        p.workflow_runs.push(newer);
        assert!(qualification_reasons(&p, &policy())
            .iter()
            .any(|r| r.contains("LATEST_RUN_NOT_QUALIFIED")));
    }
    #[test]
    fn typed_dependencies_survive_manifest_serialization_and_ordering() {
        let parent = candidate(1, &"b".repeat(40), vec!["src/parent.rs"]);
        let mut child = candidate(2, &"c".repeat(40), vec!["src/child.rs"]);
        child.explicit_dependencies.push(DependencyIdentity {
            repository: "atto-lang/atto-source.rs".into(),
            pull_request: 1,
        });
        let manifest = plan(snapshot(vec![child, parent]), policy()).unwrap();
        let ordered = manifest
            .body
            .batches
            .iter()
            .flat_map(|b| b.candidates.iter())
            .map(|c| c.pull_request)
            .collect::<Vec<_>>();
        assert_eq!(ordered, vec![1, 2]);
        let json = serde_json::to_value(&manifest).unwrap();
        assert_eq!(
            json["body"]["batches"][1]["candidates"][0]["depends_on"][0]["repository"],
            "atto-lang/atto-source.rs"
        );
        assert_eq!(
            json["body"]["batches"][1]["candidates"][0]["depends_on"][0]["pull_request"],
            1
        );
    }
    #[test]
    fn zero_step_run_fails() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        p.workflow_runs[0].executed_steps = 0;
        assert!(qualification_reasons(&p, &policy())
            .iter()
            .any(|r| r.contains("LATEST_RUN_NOT_QUALIFIED")));
    }
    #[test]
    fn draft_fails() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        p.draft = true;
        assert!(qualification_reasons(&p, &policy()).contains(&"DRAFT".into()));
    }
    #[test]
    fn stale_run_fails() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        p.workflow_runs[0].head_sha = "c".repeat(40);
        assert!(qualification_reasons(&p, &policy())
            .iter()
            .any(|r| r.contains("MISSING_OR_STALE")));
    }
    #[test]
    fn missing_approval_fails() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        p.approved_reviewers.clear();
        assert!(qualification_reasons(&p, &policy())
            .iter()
            .any(|r| r.contains("INSUFFICIENT_APPROVALS")));
    }
    #[test]
    fn job_runner_and_head_required_for_staging() {
        for wrong_head in [false, true] {
            let mut c = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
            if wrong_head {
                c.workflow_runs[0].jobs[0].head_sha = "c".repeat(40);
            } else {
                c.workflow_runs[0].jobs[0].runner_id = 0;
            }
            let m = plan(snapshot(vec![c]), policy()).unwrap();
            assert!(m.body.batches.is_empty());
            assert_eq!(m.body.blocked.len(), 1);
        }
    }
    #[test]
    fn overlapping_paths_split() {
        let m = plan(
            snapshot(vec![
                candidate(1, &"b".repeat(40), vec!["src/lib.rs"]),
                candidate(2, &"c".repeat(40), vec!["src/lib.rs"]),
            ]),
            policy(),
        )
        .unwrap();
        assert_eq!(m.body.batches.len(), 2);
    }
    #[test]
    fn directory_file_overlap_splits_manifest_batches() {
        for (a, b) in [("src", "src/lib.rs"), ("src/lib.rs", "src")] {
            let m = plan(
                snapshot(vec![
                    candidate(1, &"b".repeat(40), vec![a]),
                    candidate(2, &"c".repeat(40), vec![b]),
                ]),
                policy(),
            )
            .unwrap();
            assert_eq!(m.body.batches.len(), 2);
        }
        let m = plan(
            snapshot(vec![candidate(1, &"b".repeat(40), vec!["a/../b"])]),
            policy(),
        )
        .unwrap();
        assert!(m.body.batches.is_empty());
        assert_eq!(m.body.blocked.len(), 1);
    }
    #[test]
    fn differing_bases_split() {
        let mut p = candidate(2, &"c".repeat(40), vec!["src/b.rs"]);
        p.base_sha = "d".repeat(40);
        let m = plan(
            snapshot(vec![candidate(1, &"b".repeat(40), vec!["src/a.rs"]), p]),
            policy(),
        )
        .unwrap();
        assert_eq!(m.body.batches.len(), 2);
    }
    #[test]
    fn incomplete_snapshot_rejected() {
        let mut s = snapshot(vec![candidate(1, &"b".repeat(40), vec!["src/a.rs"])]);
        s.repositories[0].truncated = true;
        assert!(plan(s, policy()).is_err());
    }
    #[test]
    fn missing_dependency_blocks() {
        let mut p = candidate(1, &"b".repeat(40), vec!["src/a.rs"]);
        p.explicit_dependencies.push(DependencyIdentity {
            repository: "atto-lang/atto-source.rs".into(),
            pull_request: 99,
        });
        let m = plan(snapshot(vec![p]), policy()).unwrap();
        assert!(m.body.batches.is_empty());
    }
}
