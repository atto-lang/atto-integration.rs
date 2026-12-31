//! GitHub REST read adapter. Mutating operations are explicit methods and
//! require a caller-supplied exact SHA; this module never reads credentials
//! from files or logs authorization headers.

use crate::{
    adapters::PullRequestSnapshot,
    evidence::{CheckReceipt, EvidenceOutcome},
};
use reqwest::blocking::Client;
use reqwest::{Method, StatusCode};
use serde_json::Value;
use std::{collections::HashMap, env, thread, time::Duration};

const API: &str = "https://api.github.com";

#[derive(Clone)]
pub struct GitHubClient {
    client: Client,
    token: String,
}

impl std::fmt::Debug for GitHubClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubClient")
            .field("token", &"[REDACTED]")
            .finish()
    }
}

impl GitHubClient {
    pub fn from_env() -> Result<Self, String> {
        let token = env::var("GITHUB_TOKEN")
            .or_else(|_| env::var("GH_TOKEN"))
            .map_err(|_| {
                "set GITHUB_TOKEN or GH_TOKEN with least-privilege repository access".to_string()
            })?;
        Self::new(token)
    }

    pub fn new(token: String) -> Result<Self, String> {
        if token.trim().is_empty() {
            return Err("GitHub token must not be empty".into());
        }
        let client = Client::builder()
            .user_agent("atto-integration/0.1")
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("build GitHub HTTP client: {e}"))?;
        Ok(Self { client, token })
    }

    fn request_json(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let url = if path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{API}{path}")
        };
        let mut attempts = 0;
        loop {
            let mut request = self
                .client
                .request(method.clone(), &url)
                .bearer_auth(&self.token)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2026-03-10");
            if let Some(ref value) = body {
                request = request.json(value);
            }
            let response = request
                .send()
                .map_err(|e| format!("GitHub request failed: {e}"))?;
            let status = response.status();
            if (status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::FORBIDDEN)
                && attempts < 2
            {
                let retry_after = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(2)
                    .min(30);
                let remaining = response
                    .headers()
                    .get("x-ratelimit-remaining")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if status == StatusCode::TOO_MANY_REQUESTS || remaining == "0" {
                    attempts += 1;
                    thread::sleep(Duration::from_secs(retry_after));
                    continue;
                }
            }
            let text = response
                .text()
                .map_err(|e| format!("read GitHub response: {e}"))?;
            let value: Value = serde_json::from_str(&text).map_err(|e| {
                format!(
                    "GitHub returned non-JSON response ({status}): {e}; body: {}",
                    text.chars().take(400).collect::<String>()
                )
            })?;
            // GitHub returns 409 plus the existing request UUID when the same
            // async merge operation is already pending. Preserve that payload.
            let existing_async_merge = status == StatusCode::CONFLICT
                && method == Method::PUT
                && url.contains("/merge-async");
            if !status.is_success() && !existing_async_merge {
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown API error");
                return Err(format!("GitHub API {status}: {message}"));
            }
            return Ok(value);
        }
    }

    fn paged_get(&self, path: &str) -> Result<Vec<Value>, String> {
        let mut page = 1;
        let mut all = Vec::new();
        loop {
            let separator = if path.contains('?') { '&' } else { '?' };
            let url = format!("{path}{separator}per_page=100&page={page}");
            let value = self.request_json(Method::GET, &url, None)?;
            let items = extract_collection(&value).ok_or_else(|| {
                format!("expected a recognized collection array in GitHub response from {url}")
            })?;
            let count = items.len();
            all.extend(items.iter().cloned());
            if count < 100 {
                break;
            }
            page += 1;
            if page > 100 {
                return Err("pagination safety limit exceeded".into());
            }
        }
        Ok(all)
    }

    pub fn list_open_pull_requests(
        &self,
        repository: &str,
    ) -> Result<Vec<PullRequestSnapshot>, String> {
        validate_repository(repository)?;
        let prs = self.paged_get(&format!("/repos/{repository}/pulls?state=open"))?;
        let mut snapshots = Vec::new();
        for pr in prs {
            let number = pr
                .get("number")
                .and_then(Value::as_u64)
                .ok_or("PR missing number")?;
            let base = pr.get("base").ok_or("PR missing base")?;
            let head = pr.get("head").ok_or("PR missing head")?;
            let mut reviews =
                self.paged_get(&format!("/repos/{repository}/pulls/{number}/reviews"))?;
            // Do not rely on API response ordering when reducing each reviewer's
            // latest state. Dismissals and superseding reviews must be handled.
            reviews.sort_by(|a, b| {
                a.get("submitted_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(b.get("submitted_at").and_then(Value::as_str).unwrap_or(""))
            });
            let mut latest_by_reviewer: HashMap<String, String> = HashMap::new();
            for review in reviews {
                let reviewer = review
                    .pointer("/user/login")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let state = review
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_uppercase();
                if !reviewer.is_empty()
                    && matches!(
                        state.as_str(),
                        "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
                    )
                {
                    latest_by_reviewer.insert(reviewer, state);
                }
            }
            let approved = latest_by_reviewer.values().any(|state| state == "APPROVED")
                && !latest_by_reviewer
                    .values()
                    .any(|state| state == "CHANGES_REQUESTED");
            snapshots.push(PullRequestSnapshot {
                repository: repository.to_string(),
                number,
                base_branch: base
                    .get("ref")
                    .and_then(Value::as_str)
                    .unwrap_or("main")
                    .to_string(),
                base_sha: base
                    .get("sha")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                head_sha: head
                    .get("sha")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                is_draft: pr.get("draft").and_then(Value::as_bool).unwrap_or(false),
                approved,
                mergeable: pr.get("mergeable").and_then(Value::as_bool),
            });
        }
        snapshots.sort_by_key(|pr| pr.number);
        Ok(snapshots)
    }

    pub fn collect_workflow_receipts(
        &self,
        repository: &str,
        candidate_sha: &str,
    ) -> Result<Vec<CheckReceipt>, String> {
        validate_repository(repository)?;
        validate_sha(candidate_sha)?;
        let mut runs = Vec::new();
        for event in ["pull_request", "merge_group", "push"] {
            runs.extend(self.paged_get(&format!(
                "/repos/{repository}/actions/runs?head_sha={candidate_sha}&event={event}"
            ))?);
        }
        let mut seen_runs = std::collections::HashSet::new();
        // Append old attempts before newer attempts so SQLite's latest-receipt
        // policy cannot let an older failure overwrite newer successful evidence.
        runs.sort_by(|a, b| {
            a.get("created_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .cmp(b.get("created_at").and_then(Value::as_str).unwrap_or(""))
        });
        let mut receipts = Vec::new();
        for run in runs {
            let run_sha = run.get("head_sha").and_then(Value::as_str).unwrap_or("");
            if run_sha != candidate_sha {
                continue;
            }
            let run_id = run
                .get("id")
                .and_then(Value::as_u64)
                .ok_or("workflow run missing id")?
                .to_string();
            if !seen_runs.insert(run_id.clone()) {
                continue;
            }
            let workflow = run
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("workflow")
                .to_string();
            let jobs =
                self.paged_get(&format!("/repos/{repository}/actions/runs/{run_id}/jobs"))?;
            if jobs.is_empty() {
                receipts.push(receipt(
                    repository,
                    candidate_sha,
                    &format!("{workflow}:no-jobs"),
                    &run_id,
                    EvidenceOutcome::NotExecuted,
                    0,
                ));
                continue;
            }
            for job in jobs {
                let job_name = job
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("unnamed-job");
                let check_name = format!("{workflow}/{job_name}");
                let steps = job
                    .get("steps")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let conclusion = job.get("conclusion").and_then(Value::as_str);
                let total_steps = steps.len() as u32;
                let executed = steps
                    .iter()
                    .filter(|step| {
                        step.get("status").and_then(Value::as_str) == Some("completed")
                            && step.get("conclusion").and_then(Value::as_str) != Some("skipped")
                    })
                    .count() as u32;
                // GitHub's REST step schema exposes status/conclusion, not
                // the workflow-expression-only "outcome" field.
                let all_steps_success = !steps.is_empty()
                    && steps.iter().all(|step| {
                        step.get("status").and_then(Value::as_str) == Some("completed")
                            && step.get("conclusion").and_then(Value::as_str) == Some("success")
                    });
                let has_failed_step = steps
                    .iter()
                    .any(|step| step.get("conclusion").and_then(Value::as_str) == Some("failure"));
                // A running job is omitted; skipped, missing, neutral, or
                // continue-on-error steps cannot be promoted as successful.
                let Some(outcome) = classify_job_evidence(
                    conclusion,
                    executed,
                    total_steps,
                    all_steps_success,
                    has_failed_step,
                ) else {
                    continue;
                };
                receipts.push(receipt(
                    repository,
                    candidate_sha,
                    &check_name,
                    &run_id,
                    outcome,
                    executed,
                ));
            }
        }
        Ok(receipts)
    }

    /// Open a promotion PR from an already-qualified candidate ref. This does
    /// not merge it; branch protection and merge queue remain authoritative.
    pub fn create_promotion_pull_request(
        &self,
        repository: &str,
        candidate_ref: &str,
        expected_sha: &str,
        base: &str,
        title: &str,
        body: &str,
    ) -> Result<Value, String> {
        validate_repository(repository)?;
        if !valid_candidate_ref(candidate_ref) {
            return Err("candidate ref must match integration/candidate-NAME".into());
        }
        validate_sha(expected_sha)?;
        validate_branch_name(base)?;
        let encoded_ref = candidate_ref
            .split('/')
            .map(|s| urlencoding::encode(s).to_string())
            .collect::<Vec<_>>()
            .join("/");
        let ref_value = self.request_json(
            Method::GET,
            &format!("/repos/{repository}/git/ref/heads/{encoded_ref}"),
            None,
        )?;
        let actual_sha = ref_value
            .pointer("/object/sha")
            .and_then(Value::as_str)
            .unwrap_or("");
        if actual_sha != expected_sha {
            return Err(format!(
                "candidate ref moved: expected {expected_sha}, found {actual_sha}"
            ));
        }
        let created = self.request_json(
            Method::POST,
            &format!("/repos/{repository}/pulls"),
            Some(serde_json::json!({
                "head": candidate_ref, "base": base, "title": title, "body": body, "draft": false
            })),
        )?;
        let pr_head = created
            .pointer("/head/sha")
            .and_then(Value::as_str)
            .unwrap_or("");
        if pr_head != expected_sha {
            return Err(format!("promotion PR head differs from qualified candidate: expected {expected_sha}, found {pr_head}"));
        }
        Ok(created)
    }

    /// Enqueue an exact PR head for GitHub's native merge queue. This is an
    /// asynchronous request: an "enqueued" response is not a merged result.
    pub fn enqueue_pull_request(
        &self,
        repository: &str,
        pr_number: u64,
        expected_head_sha: &str,
        expected_base: &str,
    ) -> Result<Value, String> {
        validate_repository(repository)?;
        validate_branch_name(expected_base)?;
        validate_sha(expected_head_sha)?;
        let pr = self.request_json(
            Method::GET,
            &format!("/repos/{repository}/pulls/{pr_number}"),
            None,
        )?;
        let actual_head = pr
            .pointer("/head/sha")
            .and_then(Value::as_str)
            .unwrap_or("");
        let state = pr.get("state").and_then(Value::as_str).unwrap_or("");
        let draft = pr.get("draft").and_then(Value::as_bool).unwrap_or(true);
        if state != "open" {
            return Err(format!("PR is not open (state={state})"));
        }
        if draft {
            return Err("draft PRs cannot be enqueued".into());
        }
        if actual_head != expected_head_sha {
            return Err(format!(
                "PR head moved: expected {expected_head_sha}, found {actual_head}"
            ));
        }
        validate_branch_name(expected_base)?;
        let base = pr
            .pointer("/base/ref")
            .and_then(Value::as_str)
            .unwrap_or("");
        if base != expected_base {
            return Err(format!("PR targets {base}, expected {expected_base}"));
        }
        if pr.get("mergeable").and_then(Value::as_bool) == Some(false) {
            return Err("GitHub reports the PR is not mergeable".into());
        }
        self.request_json(
            Method::PUT,
            &format!("/repos/{repository}/pulls/{pr_number}/merge-async"),
            Some(serde_json::json!({
                "sha": expected_head_sha,
                "merge_action": "merge_queue",
                "bypass_rules": false
            })),
        )
    }

    /// Query the current PR state after an async merge-queue request.
    /// Unlike the async request UUID, this reflects the eventual merged state.
    pub fn pull_request_status(&self, repository: &str, pr_number: u64) -> Result<Value, String> {
        validate_repository(repository)?;
        self.request_json(
            Method::GET,
            &format!("/repos/{repository}/pulls/{pr_number}"),
            None,
        )
    }

    /// Read the result of an asynchronous merge/queue request by its UUID.
    pub fn get_async_merge_result(
        &self,
        repository: &str,
        pr_number: u64,
        request_id: &str,
    ) -> Result<Value, String> {
        validate_repository(repository)?;
        validate_request_id(request_id)?;
        self.request_json(
            Method::GET,
            &format!("/repos/{repository}/pulls/{pr_number}/merge-async/{request_id}"),
            None,
        )
    }

    /// Publish a candidate commit that has already been pushed to this remote
    /// object database. Only refs/heads/integration/candidate-* are permitted.
    /// Existing refs are idempotent only when they already point at the same SHA.
    pub fn publish_candidate_ref(
        &self,
        repository: &str,
        candidate_ref: &str,
        candidate_sha: &str,
    ) -> Result<Value, String> {
        validate_repository(repository)?;
        validate_sha(candidate_sha)?;
        if !valid_candidate_ref(candidate_ref) {
            return Err("candidate ref must match integration/candidate-NAME using only letters, digits, dot, underscore, and hyphen".into());
        }
        let commit = self.request_json(
            Method::GET,
            &format!("/repos/{repository}/commits/{candidate_sha}"),
            None,
        )?;
        let confirmed = commit.get("sha").and_then(Value::as_str).unwrap_or("");
        if confirmed != candidate_sha {
            return Err("remote commit SHA did not match candidate SHA".into());
        }
        let full_ref = format!("refs/heads/{candidate_ref}");
        let encoded_ref = candidate_ref
            .split('/')
            .map(|s| urlencoding::encode(s).to_string())
            .collect::<Vec<_>>()
            .join("/");
        let existing = self.request_json(
            Method::GET,
            &format!("/repos/{repository}/git/ref/heads/{encoded_ref}"),
            None,
        );
        match existing {
            Ok(value) => {
                let existing_sha = value
                    .pointer("/object/sha")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if existing_sha == candidate_sha {
                    return Ok(
                        serde_json::json!({"ref":full_ref,"object":{"sha":candidate_sha},"created":false,"idempotent":true}),
                    );
                }
                return Err(format!(
                    "candidate ref already exists at {existing_sha}; refusing to move it"
                ));
            }
            Err(error) if error.contains("404") || error.contains("Not Found") => {}
            Err(error) => return Err(format!("inspect existing candidate ref: {error}")),
        }
        let created = self.request_json(
            Method::POST,
            &format!("/repos/{repository}/git/refs"),
            Some(serde_json::json!({
                "ref": full_ref, "sha": candidate_sha
            })),
        )?;
        Ok(created)
    }

    /// Merge only the exact candidate PR head SHA supplied by the caller.
    /// The caller must have independently evaluated the evidence gate first.
    pub fn merge_promotion_pull_request(
        &self,
        repository: &str,
        pr_number: u64,
        expected_head_sha: &str,
        expected_base: &str,
    ) -> Result<Value, String> {
        validate_repository(repository)?;
        validate_sha(expected_head_sha)?;
        validate_branch_name(expected_base)?;
        let pr = self.request_json(
            Method::GET,
            &format!("/repos/{repository}/pulls/{pr_number}"),
            None,
        )?;
        let actual_head = pr
            .pointer("/head/sha")
            .and_then(Value::as_str)
            .unwrap_or("");
        let state = pr.get("state").and_then(Value::as_str).unwrap_or("");
        let actual_base = pr
            .pointer("/base/ref")
            .and_then(Value::as_str)
            .unwrap_or("");
        let draft = pr.get("draft").and_then(Value::as_bool).unwrap_or(true);
        if state != "open" {
            return Err(format!("promotion PR is not open (state={state})"));
        }
        if draft {
            return Err("promotion PR is still a draft".into());
        }
        if actual_base != expected_base {
            return Err(format!(
                "promotion PR targets {actual_base}, expected {expected_base}"
            ));
        }
        if actual_head != expected_head_sha {
            return Err(format!(
                "candidate head moved: expected {expected_head_sha}, found {actual_head}"
            ));
        }
        // Fail closed unless classic branch protection exposes required status
        // checks. Repositories using a native merge queue should enqueue through
        // that queue instead of calling the direct merge endpoint.
        let encoded_base = expected_base
            .split('/')
            .map(|s| urlencoding::encode(s).to_string())
            .collect::<Vec<_>>()
            .join("%2F");
        let protection = self
            .request_json(
                Method::GET,
                &format!("/repos/{repository}/branches/{encoded_base}/protection"),
                None,
            )
            .map_err(|e| format!("cannot verify branch protection; refusing promotion: {e}"))?;
        let contexts = protection
            .pointer("/required_status_checks/contexts")
            .and_then(Value::as_array)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let named_checks = protection
            .pointer("/required_status_checks/checks")
            .and_then(Value::as_array)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if !contexts && !named_checks {
            return Err(
                "branch protection has no required status checks; refusing direct promotion".into(),
            );
        }
        self.request_json(
            Method::PUT,
            &format!("/repos/{repository}/pulls/{pr_number}/merge"),
            Some(serde_json::json!({
                "sha": expected_head_sha, "merge_method": "squash"
            })),
        )
    }
}

fn receipt(
    repository: &str,
    sha: &str,
    check: &str,
    run_id: &str,
    outcome: EvidenceOutcome,
    steps: u32,
) -> CheckReceipt {
    CheckReceipt {
        repository: repository.to_string(),
        candidate_sha: sha.to_string(),
        check_name: check.to_string(),
        run_id: run_id.to_string(),
        outcome,
        executed_steps: steps,
        recorded_at: chrono::Utc::now().to_rfc3339(),
        artifact_urls: Vec::new(),
    }
}

fn classify_job_evidence(
    conclusion: Option<&str>,
    executed_steps: u32,
    total_steps: u32,
    all_steps_success: bool,
    has_failed_step: bool,
) -> Option<EvidenceOutcome> {
    let conclusion = conclusion?;
    if has_failed_step || conclusion != "success" {
        Some(EvidenceOutcome::Fail)
    } else if executed_steps == 0 || executed_steps != total_steps || !all_steps_success {
        Some(EvidenceOutcome::NotExecuted)
    } else {
        Some(EvidenceOutcome::Pass)
    }
}

fn valid_candidate_ref(candidate_ref: &str) -> bool {
    candidate_ref.starts_with("integration/candidate-")
        && !candidate_ref["integration/candidate-".len()..].is_empty()
        && candidate_ref
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'/' || b == b'.' || b == b'_' || b == b'-')
        && !candidate_ref.contains("..")
        && !candidate_ref.ends_with('/')
        && !candidate_ref.ends_with('.')
        && !candidate_ref.ends_with(".lock")
        && !candidate_ref.split('/').any(|part| {
            part.is_empty()
                || part.starts_with('.')
                || part.ends_with('.')
                || part.ends_with(".lock")
        })
        && candidate_ref.matches('/').count() == 1
}

fn extract_collection(value: &Value) -> Option<&[Value]> {
    if let Some(items) = value.as_array() {
        // A bare array is used by pull-request reviews and pull-request lists.
        return Some(items.as_slice());
    }
    ["workflow_runs", "jobs", "reviews", "artifacts", "items"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_array).map(Vec::as_slice))
}
fn validate_repository(repository: &str) -> Result<(), String> {
    let parts: Vec<_> = repository.split('/').collect();
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    };
    if parts.len() != 2 || !safe(parts[0]) || !safe(parts[1]) {
        return Err("repository must be a safe owner/name identifier".into());
    }
    Ok(())
}

fn validate_branch_name(branch: &str) -> Result<(), String> {
    if branch.is_empty()
        || branch.len() > 255
        || branch.starts_with('/')
        || branch.ends_with('/')
        || branch.contains("..")
        || branch.contains("//")
        || branch.ends_with('.')
        || branch.contains("@{")
        || branch.bytes().any(|b| {
            b.is_ascii_control()
                || b == b' '
                || b == b'~'
                || b == b'^'
                || b == b':'
                || b == b'?'
                || b == b'*'
                || b == b'['
                || b == b'\\'
        })
    {
        return Err("invalid Git branch name".into());
    }
    Ok(())
}

fn validate_request_id(request_id: &str) -> Result<(), String> {
    let valid = request_id.len() == 36
        && request_id.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        });
    if valid {
        Ok(())
    } else {
        Err("request_id must be a UUID".into())
    }
}
fn validate_sha(sha: &str) -> Result<(), String> {
    if sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err("SHA must be 40 hexadecimal characters".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_github_collection_response_shapes() {
        let runs: Value = serde_json::json!({"total_count":1,"workflow_runs":[{"id":7}]});
        let jobs: Value = serde_json::json!({"total_count":1,"jobs":[{"id":9}]});
        let reviews: Value = serde_json::json!([{"id":11}]);
        assert_eq!(extract_collection(&runs).unwrap()[0]["id"], 7);
        assert_eq!(extract_collection(&jobs).unwrap()[0]["id"], 9);
        assert_eq!(extract_collection(&reviews).unwrap()[0]["id"], 11);
        assert!(extract_collection(&serde_json::json!({"total_count":0})).is_none());
    }
    #[test]
    fn rejects_malformed_repo_and_sha() {
        assert!(validate_repository("atto-lang").is_err());
        assert!(validate_sha("HEAD").is_err());
    }
    #[test]
    fn parses_owner_repo() {
        assert!(validate_repository("atto-lang/atto-source.rs").is_ok());
        assert!(validate_repository("owner/../repo").is_err());
        assert!(validate_repository("owner/repo?state=all").is_err());
    }
    #[test]
    fn validates_branches_and_request_ids() {
        assert!(validate_branch_name("release/2026.12").is_ok());
        assert!(validate_branch_name("main?format=raw").is_err());
        assert!(validate_branch_name("topic\\unsafe").is_err());
        assert!(validate_request_id("630b9d5e-3f2a-4f7e-8b0c-2d5f9a8c1e42").is_ok());
        assert!(validate_request_id("../../pulls").is_err());
    }
    #[test]
    fn accepts_only_safe_candidate_refs() {
        assert!(valid_candidate_ref("integration/candidate-pr123-a1b2c3d4"));
        assert!(!valid_candidate_ref("integration/candidate-../main"));
        assert!(!valid_candidate_ref("refs/heads/main"));
        assert!(!valid_candidate_ref("integration/candidate-name/extra"));
        assert!(!valid_candidate_ref("integration/candidate-name."));
        assert!(!valid_candidate_ref("integration/candidate-name.lock"));
        assert!(!valid_candidate_ref("integration/candidate-./nested"));
    }
    #[test]
    fn in_progress_jobs_are_not_receipts() {
        assert_eq!(classify_job_evidence(None, 0, 0, false, false), None);
        assert_eq!(
            classify_job_evidence(Some("success"), 0, 0, false, false),
            Some(EvidenceOutcome::NotExecuted)
        );
        assert_eq!(
            classify_job_evidence(Some("success"), 1, 2, false, false),
            Some(EvidenceOutcome::NotExecuted)
        );
        assert_eq!(
            classify_job_evidence(Some("success"), 2, 2, true, false),
            Some(EvidenceOutcome::Pass)
        );
        assert_eq!(
            classify_job_evidence(Some("success"), 2, 2, false, true),
            Some(EvidenceOutcome::Fail)
        );

        // REST step payloads have status and conclusion; they do not include
        // the expression-context "outcome" property.
        let rest_steps = serde_json::json!([
            {"status":"completed","conclusion":"success"},
            {"status":"completed","conclusion":"success"}
        ]);
        let all_success = rest_steps.as_array().unwrap().iter().all(|step| {
            step.get("status").and_then(Value::as_str) == Some("completed")
                && step.get("conclusion").and_then(Value::as_str) == Some("success")
        });
        assert!(all_success);
        assert_eq!(
            classify_job_evidence(Some("cancelled"), 1, 1, false, false),
            Some(EvidenceOutcome::Fail)
        );
    }
}
