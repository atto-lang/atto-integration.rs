use atto_integration_queue::{github::GitHubClient, plan_batches, sqlite::SqliteLedger, Manifest};
use clap::{Parser, Subcommand};
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Debug, Parser)]
#[command(
    name = "atto-integration",
    version,
    about = "AttoLang trunk-based integration queue coordinator"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate a candidate manifest without changing remote refs.
    Validate { manifest: PathBuf },
    /// Print a deterministic dependency-respecting integration plan.
    Plan {
        manifest: PathBuf,
        #[arg(long, default_value_t = 5)]
        batch_size: usize,
    },
    /// Read open PRs from one or more repositories and write frozen queue metadata.
    GithubDiscover {
        /// Comma-separated owner/repository names.
        #[arg(long)]
        repos: String,
        #[arg(long, default_value = "queue-snapshot.json")]
        out: PathBuf,
    },
    /// Collect actual GitHub Actions job/step evidence for one exact commit SHA.
    GithubEvidence {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        sha: String,
        #[arg(long, default_value = ".atto-integration/evidence.sqlite")]
        db: PathBuf,
    },
    /// Evaluate the local SQLite evidence gate for required check names.
    Gate {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        sha: String,
        /// Comma-separated exact job names, formatted as workflow/job.
        #[arg(long)]
        checks: String,
        #[arg(long, default_value = ".atto-integration/evidence.sqlite")]
        db: PathBuf,
        #[arg(long, default_value_t = false)]
        allow_waivers: bool,
    },
    /// Open a promotion PR from an already-qualified, tested candidate ref.
    OpenPromotion {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        candidate_ref: String,
        #[arg(long)]
        sha: String,
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long)]
        checks: String,
        #[arg(long, default_value = ".atto-integration/evidence.sqlite")]
        db: PathBuf,
        #[arg(long, default_value_t = false)]
        allow_waivers: bool,
        #[arg(long)]
        title: String,
        #[arg(long)]
        body_file: PathBuf,
    },
    /// Enqueue an exact candidate PR head into GitHub's native merge queue after evidence qualification.
    Enqueue {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        pr: u64,
        #[arg(long)]
        sha: String,
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long)]
        checks: String,
        #[arg(long, default_value = ".atto-integration/evidence.sqlite")]
        db: PathBuf,
        #[arg(long, default_value_t = false)]
        allow_waivers: bool,
        #[arg(long, default_value_t = false)]
        execute: bool,
    },
    /// Read the current result of an asynchronous enqueue/merge request.
    MergeResult {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        pr: u64,
        #[arg(long)]
        request_id: String,
    },
    /// Check whether a queued PR has eventually merged and report its merge commit SHA.
    PrStatus {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        pr: u64,
    },
    /// Publish a candidate commit already present in the remote object database to a safe candidate ref.
    PublishCandidate {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        candidate_ref: String,
        #[arg(long)]
        sha: String,
        #[arg(long, default_value_t = false)]
        execute: bool,
    },
    /// Direct REST merge fallback. Prefer enqueue for branches with a merge queue.
    /// Requires exact-SHA evidence and the explicit --execute flag.
    Promote {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        pr: u64,
        #[arg(long)]
        sha: String,
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long)]
        checks: String,
        #[arg(long, default_value = ".atto-integration/evidence.sqlite")]
        db: PathBuf,
        #[arg(long, default_value_t = false)]
        allow_waivers: bool,
        #[arg(long, default_value_t = false)]
        execute: bool,
    },
}

fn read_manifest(path: &Path) -> Result<Manifest, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&contents)
        .map_err(|error| format!("invalid JSON manifest {}: {error}", path.display()))
}

fn make_gate(
    repo: String,
    sha: String,
    checks: String,
    allow_waivers: bool,
) -> Result<atto_integration_queue::PromotionGate, String> {
    if allow_waivers {
        return Err("unsigned waivers are disabled; promotion requires all checks to PASS".into());
    }
    let expected_checks: Vec<String> = checks
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if expected_checks.is_empty() {
        return Err("--checks must name at least one required job".into());
    }
    Ok(atto_integration_queue::PromotionGate {
        repository: repo,
        candidate_sha: sha,
        expected_checks,
        receipts: Vec::new(),
        allow_waivers,
    })
}

fn evaluate_and_print(
    ledger: &SqliteLedger,
    gate: &atto_integration_queue::PromotionGate,
) -> Result<(), String> {
    let decision = ledger.evaluate_gate(gate)?;
    for missing in &decision.missing_checks {
        println!("MISSING: {missing}");
    }
    for rejected in &decision.rejected_checks {
        println!("BLOCKED: {rejected}");
    }
    if decision.promotable {
        println!("QUALIFIED: all requested exact-SHA checks have acceptable receipts.");
        Ok(())
    } else {
        Err(
            "promotion blocked: required evidence is missing, stale, failed, or not executed"
                .into(),
        )
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    match cli.command {
        Command::Validate { manifest } => {
            let manifest = read_manifest(&manifest)?;
            manifest.validate().map_err(|error| error.to_string())?;
            println!(
                "VALID: {} candidate(s) in batch {}",
                manifest.candidates.len(),
                manifest.batch_id
            );
        }
        Command::Plan {
            manifest,
            batch_size,
        } => {
            let manifest = read_manifest(&manifest)?;
            let plan = plan_batches(&manifest, batch_size).map_err(|error| error.to_string())?;
            println!("Integration plan: {}", plan.batch_id);
            for (index, batch) in plan.batches.iter().enumerate() {
                println!("Batch {}:", index + 1);
                for id in batch {
                    println!("  - {id}");
                }
            }
            println!("Note: planning does not qualify or promote a candidate.");
        }
        Command::GithubDiscover { repos, out } => {
            let repositories: Vec<String> = repos
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if repositories.is_empty() {
                return Err("--repos must contain at least one owner/name".into());
            }
            let client = GitHubClient::from_env()?;
            let mut snapshots = Vec::new();
            for repository in &repositories {
                let found = client.list_open_pull_requests(repository)?;
                println!("{repository}: {} open PR(s)", found.len());
                snapshots.extend(found);
            }
            let json = serde_json::to_string_pretty(&snapshots).map_err(|e| e.to_string())?;
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            fs::write(&out, json).map_err(|e| format!("write {}: {e}", out.display()))?;
            println!(
                "Wrote {} frozen PR snapshots to {}",
                snapshots.len(),
                out.display()
            );
        }
        Command::GithubEvidence { repo, sha, db } => {
            let client = GitHubClient::from_env()?;
            let receipts = client.collect_workflow_receipts(&repo, &sha)?;
            let mut ledger = SqliteLedger::open(&db)?;
            ledger.append_many(&receipts)?;
            let pass = receipts
                .iter()
                .filter(|r| r.outcome == atto_integration_queue::EvidenceOutcome::Pass)
                .count();
            let not_executed = receipts
                .iter()
                .filter(|r| r.outcome == atto_integration_queue::EvidenceOutcome::NotExecuted)
                .count();
            let fail = receipts
                .iter()
                .filter(|r| r.outcome == atto_integration_queue::EvidenceOutcome::Fail)
                .count();
            println!("Recorded {} receipt(s) for {repo}@{sha}", receipts.len());
            println!("PASS={pass} FAIL={fail} NOT_EXECUTED={not_executed}");
            if receipts.is_empty() {
                println!("No exact-SHA workflow receipts found; required checks remain missing.");
            }
        }
        Command::Gate {
            repo,
            sha,
            checks,
            db,
            allow_waivers,
        } => {
            let gate = make_gate(repo, sha, checks, allow_waivers)?;
            let ledger = SqliteLedger::open(&db)?;
            evaluate_and_print(&ledger, &gate)?;
        }
        Command::OpenPromotion {
            repo,
            candidate_ref,
            sha,
            base,
            checks,
            db,
            allow_waivers,
            title,
            body_file,
        } => {
            let gate = make_gate(repo.clone(), sha.clone(), checks, allow_waivers)?;
            let ledger = SqliteLedger::open(&db)?;
            evaluate_and_print(&ledger, &gate)?;
            let body = fs::read_to_string(&body_file)
                .map_err(|e| format!("read {}: {e}", body_file.display()))?;
            let client = GitHubClient::from_env()?;
            let created = client.create_promotion_pull_request(
                &repo,
                &candidate_ref,
                &sha,
                &base,
                &title,
                &body,
            )?;
            let number = created
                .get("number")
                .and_then(serde_json::Value::as_u64)
                .ok_or("GitHub response did not contain PR number")?;
            let url = created
                .get("html_url")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            println!("OPENED: {repo} PR #{number} {url}");
        }
        Command::Enqueue {
            repo,
            pr,
            sha,
            base,
            checks,
            db,
            allow_waivers,
            execute,
        } => {
            let gate = make_gate(repo.clone(), sha.clone(), checks, allow_waivers)?;
            let ledger = SqliteLedger::open(&db)?;
            evaluate_and_print(&ledger, &gate)?;
            if !execute {
                println!("DRY RUN: evidence gate passed; re-run with --execute to enqueue this exact PR head.");
                return Ok(());
            }
            let client = GitHubClient::from_env()?;
            let result = client.enqueue_pull_request(&repo, pr, &sha, &base)?;
            let status = result
                .get("status")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown");
            let request_id = result
                .pointer("/details/uuid")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            println!("MERGE_QUEUE: status={status} request_id={request_id}");
            if status == "merged" {
                println!("Already merged; confirm the PR merge SHA independently.");
            } else if status == "enqueued" {
                println!("ENQUEUED: queued for GitHub's merge-group checks; not yet merged.");
            } else if status == "pending" {
                println!("PENDING: query merge-result with the returned request ID.");
            } else if status == "failed" {
                return Err(format!("GitHub merge-queue request failed: {result}"));
            } else if request_id.is_empty() {
                println!("Inspect GitHub response before taking any further action: {result}");
            }
        }
        Command::PrStatus { repo, pr } => {
            let client = GitHubClient::from_env()?;
            let result = client.pull_request_status(&repo, pr)?;
            let state = result
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown");
            let merged = result
                .get("merged")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let head = result
                .pointer("/head/sha")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown");
            let base = result
                .pointer("/base/ref")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown");
            let merge_sha = result
                .get("merge_commit_sha")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if merged && !merge_sha.is_empty() {
                println!("MERGED: {repo} PR #{pr} {head} -> {base}; merge_commit_sha={merge_sha}");
            } else {
                println!("NOT_MERGED: {repo} PR #{pr}; state={state}; head={head}; base={base}");
            }
        }
        Command::MergeResult {
            repo,
            pr,
            request_id,
        } => {
            let client = GitHubClient::from_env()?;
            let result = client.get_async_merge_result(&repo, pr, &request_id)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            let status = result
                .get("status")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if status == "enqueued" {
                println!("The PR is queued; it has not necessarily merged.");
            }
        }
        Command::PublishCandidate {
            repo,
            candidate_ref,
            sha,
            execute,
        } => {
            if !execute {
                println!("DRY RUN: would publish {repo}@{sha} as {candidate_ref}.");
                return Ok(());
            }
            let client = GitHubClient::from_env()?;
            let result = client.publish_candidate_ref(&repo, &candidate_ref, &sha)?;
            println!(
                "CANDIDATE_REF: {}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
        }
        Command::Promote {
            repo,
            pr,
            sha,
            base,
            checks,
            db,
            allow_waivers,
            execute,
        } => {
            let gate = make_gate(repo.clone(), sha.clone(), checks, allow_waivers)?;
            let ledger = SqliteLedger::open(&db)?;
            evaluate_and_print(&ledger, &gate)?;
            if !execute {
                println!(
                    "DRY RUN: evidence gate passed; re-run with --execute to request GitHub merge."
                );
                return Ok(());
            }
            let client = GitHubClient::from_env()?;
            let result = client.merge_promotion_pull_request(&repo, pr, &sha, &base)?;
            if result.get("merged").and_then(serde_json::Value::as_bool) != Some(true) {
                return Err(format!("GitHub did not confirm merge: {}", result));
            }
            let merge_sha = result
                .get("sha")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown");
            println!("PROMOTED: {repo} PR #{pr}; resulting merge SHA {merge_sha}");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
