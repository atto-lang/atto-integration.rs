//! Read-only GitHub PR discovery. Requires GITHUB_TOKEN and never writes Git refs.
use reqwest::{header, Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{env, error::Error, fs, process::ExitCode};

const API: &str = "https://api.github.com";
const PER_PAGE: usize = 100;

#[derive(Debug, Deserialize)]
struct Config {
    repositories: Vec<String>,
    #[serde(default = "default_limit")]
    max_pull_requests_per_repository: usize,
}
fn default_limit() -> usize {
    25
}

#[derive(Debug, Serialize)]
struct Snapshot {
    schema_version: u32,
    collected_at: String,
    repositories: Vec<RepositorySnapshot>,
}
#[derive(Debug, Serialize)]
struct RepositorySnapshot {
    repository: String,
    pulls: Vec<PullSnapshot>,
    truncated: bool,
}
#[derive(Debug, Serialize)]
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
    updated_at: String,
    body: String,
    labels: Vec<String>,
    changed_paths: Vec<String>,
    explicit_dependencies: Vec<DependencyIdentity>,
    approved_reviewers: Vec<String>,
    workflow_runs: Vec<WorkflowSnapshot>,
    assessment: String,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct DependencyIdentity {
    repository: String,
    pull_request: u64,
}
#[derive(Debug, Serialize)]
struct WorkflowSnapshot {
    id: u64,
    run_attempt: u32,
    latest_observed_attempt: u32,
    name: String,
    event: String,
    status: String,
    conclusion: Option<String>,
    head_sha: String,
    url: String,
    created_at: String,
    jobs: Vec<JobSnapshot>,
    executed_steps: u32,
}
#[derive(Debug, Serialize)]
struct JobSnapshot {
    id: u64,
    run_id: u64,
    run_attempt: u32,
    runner_id: u64,
    head_sha: String,
    name: String,
    status: String,
    conclusion: Option<String>,
    executed_steps: u32,
    steps: Vec<StepSnapshot>,
}
#[derive(Debug, Serialize)]
struct StepSnapshot {
    number: u32,
    name: String,
    status: String,
    conclusion: Option<String>,
}

#[derive(Clone)]
struct Github {
    client: Client,
}
impl Github {
    fn new(token: &str) -> Result<Self, Box<dyn Error>> {
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::ACCEPT,
            header::HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(
            "X-GitHub-Api-Version",
            header::HeaderValue::from_static("2022-11-28"),
        );
        headers.insert(
            header::USER_AGENT,
            header::HeaderValue::from_static("atto-integration-train"),
        );
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse::<header::HeaderValue>()?,
        );
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(30))
                .default_headers(headers)
                .build()?,
        })
    }

    async fn get(&self, url: &str) -> Result<Response, Box<dyn Error>> {
        let response = self.client.get(url).send().await?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(format!("GitHub API {status} for {url}: {body}").into());
        }
        Ok(response)
    }

    async fn array_pages(
        &self,
        base: &str,
        object_key: Option<&str>,
    ) -> Result<Vec<Value>, Box<dyn Error>> {
        let mut output = Vec::new();
        let mut expected_total = None;
        for page in 1..=10 {
            let separator = if base.contains('?') { "&" } else { "?" };
            let url = format!("{base}{separator}per_page={PER_PAGE}&page={page}");
            let value: Value = self.get(&url).await?.json().await?;
            let items = match object_key {
                Some(key) => value
                    .get(key)
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or("GitHub API response missing required array")?,
                None => value
                    .as_array()
                    .cloned()
                    .ok_or("GitHub API response was not an array")?,
            };
            if object_key.is_some() {
                let total = value["total_count"].as_u64().ok_or("missing total_count")?;
                if total >= (PER_PAGE * 10) as u64 {
                    return Err("Actions inventory reaches provider pagination bound".into());
                }
                if expected_total
                    .replace(total)
                    .is_some_and(|prior| prior != total)
                {
                    return Err("Actions inventory changed during pagination".into());
                }
            }
            let count = items.len();
            if count > PER_PAGE {
                return Err("oversized API page".into());
            }
            output.extend(items);
            if count < PER_PAGE {
                if expected_total.is_some_and(|total| total != output.len() as u64) {
                    return Err("incomplete Actions inventory".into());
                }
                return Ok(output);
            }
        }
        Err("GitHub pagination cap reached; refusing partial inventory".into())
    }

    async fn discover_repo(
        &self,
        repository: &str,
        limit: usize,
    ) -> Result<RepositorySnapshot, Box<dyn Error>> {
        let encoded = repository.trim();
        if encoded.split('/').count() != 2 {
            return Err(format!("invalid repository: {repository}").into());
        }
        let pulls_url =
            format!("{API}/repos/{encoded}/pulls?state=open&sort=updated&direction=desc");
        let raw_pulls = self.array_pages(&pulls_url, None).await?;
        let truncated = raw_pulls.len() > limit || raw_pulls.len() == PER_PAGE * 10;
        let mut pulls = Vec::new();
        for listed in raw_pulls.into_iter().take(limit) {
            let number = positive_id(&listed, "number")?;
            let pull_url = format!("{API}/repos/{encoded}/pulls/{number}");
            let raw: Value = self.get(&pull_url).await?.json().await?;
            if !same_pull_observation(&listed, &raw) {
                return Err("PR changed since listing".into());
            }
            let head_sha = raw["head"]["sha"]
                .as_str()
                .filter(|s| valid_oid(s))
                .ok_or("invalid PR head")?
                .to_owned();
            let files_url = format!("{API}/repos/{encoded}/pulls/{number}/files");
            let files = self.array_pages(&files_url, None).await?;
            let changed_count = raw["changed_files"]
                .as_u64()
                .ok_or("missing changed-file count")?;
            let changed_paths = complete_changed_paths(&files, changed_count)?;
            let runs_url = format!(
                "{API}/repos/{encoded}/actions/runs?head_sha={head_sha}&event=pull_request"
            );
            let raw_runs = self.array_pages(&runs_url, Some("workflow_runs")).await?;
            let mut workflow_runs = Vec::new();
            let mut seen_runs = std::collections::BTreeSet::new();
            for listed in &raw_runs {
                let run_id = positive_id(listed, "id")?;
                if !seen_runs.insert(run_id) {
                    return Err("duplicate workflow run during pagination".into());
                }
                let run_url = format!("{API}/repos/{encoded}/actions/runs/{run_id}");
                let run: Value = self.get(&run_url).await?.json().await?;
                let attempt = positive_attempt(&run)?;
                if !same_run_observation(listed, &run)
                    || run["head_sha"].as_str() != Some(head_sha.as_str())
                {
                    return Err("workflow changed since listing or wrong head".into());
                }
                let jobs_url = format!("{run_url}/attempts/{attempt}/jobs");
                let raw_jobs = self.array_pages(&jobs_url, Some("jobs")).await?;
                let mut jobs = Vec::new();
                let mut seen_jobs = std::collections::BTreeSet::new();
                let mut total_executed_steps = 0u32;
                for job in &raw_jobs {
                    let parsed = parse_job(job, run_id, attempt, &head_sha)?;
                    if !seen_jobs.insert(parsed.id) {
                        return Err("duplicate job during pagination".into());
                    }
                    total_executed_steps = total_executed_steps
                        .checked_add(parsed.executed_steps)
                        .ok_or("step count overflow")?;
                    jobs.push(parsed);
                }
                let refreshed: Value = self.get(&run_url).await?.json().await?;
                if !same_run_observation(&run, &refreshed) {
                    return Err("workflow changed during job collection".into());
                }
                workflow_runs.push(WorkflowSnapshot {
                    id: run_id,
                    run_attempt: attempt,
                    latest_observed_attempt: positive_attempt(&refreshed)?,
                    name: run["name"].as_str().unwrap_or_default().to_owned(),
                    event: run["event"].as_str().unwrap_or_default().to_owned(),
                    status: run["status"].as_str().unwrap_or("unknown").to_owned(),
                    conclusion: run["conclusion"].as_str().map(str::to_owned),
                    head_sha: head_sha.clone(),
                    url: run["html_url"].as_str().unwrap_or_default().to_owned(),
                    created_at: run["created_at"].as_str().unwrap_or_default().to_owned(),
                    jobs,
                    executed_steps: total_executed_steps,
                });
            }
            let reviews_url = format!("{API}/repos/{encoded}/pulls/{number}/reviews");
            let raw_reviews = self.array_pages(&reviews_url, None).await?;
            let author = raw["user"]["login"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("PR missing author")?;
            let author_id = positive_id(&raw["user"], "id")?;
            let approved_reviewers =
                exact_head_approvals(&raw_reviews, author, author_id, &head_sha)?;
            // A review can change without the PR head moving. Re-read the complete inventory.
            if raw_reviews != self.array_pages(&reviews_url, None).await? {
                return Err("reviews changed during evidence collection".into());
            }
            // A stable PR head alone is not proof of a stable paginated file list.
            let again = self.array_pages(&files_url, None).await?;
            if files != again {
                return Err("changed-file inventory changed during collection".into());
            }
            let refreshed: Value = self.get(&pull_url).await?.json().await?;
            if !same_pull_observation(&raw, &refreshed)
                || refreshed["changed_files"].as_u64() != Some(changed_count)
                || raw.get("mergeable") != refreshed.get("mergeable")
                || raw.get("merged") != refreshed.get("merged")
            {
                return Err("PR changed during evidence collection".into());
            }
            let body = raw["body"].as_str().unwrap_or_default().to_owned();
            let explicit_dependencies = parse_explicit_dependencies(&body, encoded);
            let draft = raw["draft"].as_bool().unwrap_or(true);
            let state = raw["state"].as_str().unwrap_or("unknown").to_owned();
            let merged = raw["merged"].as_bool().unwrap_or(false);
            let mergeable = raw["mergeable"].as_bool();
            let assessment = assess(&state, merged, draft, &head_sha, mergeable, &workflow_runs);
            pulls.push(PullSnapshot {
                repository: encoded.to_owned(),
                number,
                title: raw["title"].as_str().unwrap_or_default().to_owned(),
                url: raw["html_url"].as_str().unwrap_or_default().to_owned(),
                state,
                merged,
                draft,
                mergeable,
                base_ref: raw["base"]["ref"].as_str().unwrap_or_default().to_owned(),
                base_sha: raw["base"]["sha"].as_str().unwrap_or_default().to_owned(),
                head_ref: raw["head"]["ref"].as_str().unwrap_or_default().to_owned(),
                head_sha,
                updated_at: raw["updated_at"].as_str().unwrap_or_default().to_owned(),
                body,
                labels: raw["labels"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|l| l["name"].as_str().map(str::to_owned))
                    .collect(),
                changed_paths,
                explicit_dependencies,
                approved_reviewers,
                workflow_runs,
                assessment,
            });
        }
        Ok(RepositorySnapshot {
            repository: encoded.to_owned(),
            pulls,
            truncated,
        })
    }
}

// Git paths are exact UTF-8 strings here, not normalized OS paths.
// Reject an ambiguous inventory rather than quietly dropping an entry.
fn valid_changed_path(path: &str) -> bool {
    !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn complete_changed_paths(
    files: &[Value],
    expected_count: u64,
) -> Result<Vec<String>, Box<dyn Error>> {
    if u64::try_from(files.len())? != expected_count {
        return Err("incomplete changed-file inventory".into());
    }
    let mut destinations = std::collections::BTreeSet::new();
    let mut touched = std::collections::BTreeSet::new();
    for file in files {
        let path = file["filename"]
            .as_str()
            .filter(|s| valid_changed_path(s))
            .ok_or("invalid changed filename")?;
        if !destinations.insert(path) {
            return Err("duplicate changed filename".into());
        }
        touched.insert(path.to_owned());
        match file["status"].as_str() {
            Some("renamed" | "copied") => {
                let previous = file["previous_filename"]
                    .as_str()
                    .filter(|s| valid_changed_path(s) && *s != path)
                    .ok_or("invalid previous filename")?;
                touched.insert(previous.to_owned());
            }
            Some("added" | "removed" | "modified" | "changed" | "unchanged") => {
                if file.get("previous_filename").is_some_and(|v| !v.is_null()) {
                    return Err("unexpected previous filename".into());
                }
            }
            _ => return Err("unknown changed-file status".into()),
        }
    }
    Ok(touched.into_iter().collect())
}

fn valid_oid(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && s.bytes().any(|b| b != b'0')
}
fn same_pull_observation(a: &Value, b: &Value) -> bool {
    ["number", "state", "draft", "updated_at", "body", "labels"]
        .iter()
        .all(|key| a.get(*key).is_some() && a.get(*key) == b.get(*key))
        && [
            "/head/sha",
            "/head/ref",
            "/head/repo/id",
            "/base/sha",
            "/base/ref",
            "/base/repo/id",
            "/user/login",
            "/user/id",
        ]
        .iter()
        .all(|key| a.pointer(key).is_some() && a.pointer(key) == b.pointer(key))
}
// GitHub review submission timestamps use canonical UTC seconds. Reject malformed
// values rather than allowing arbitrary strings to determine review precedence.
fn canonical_review_time(s: &str) -> bool {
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
    let number = |a: usize, z: usize| -> Option<u32> {
        b[a..z].iter().try_fold(0u32, |v, c| {
            c.is_ascii_digit().then(|| v * 10 + u32::from(*c - b'0'))
        })
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        number(0, 4),
        number(5, 7),
        number(8, 10),
        number(11, 13),
        number(14, 16),
        number(17, 19),
    ) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => return false,
    };
    year > 0 && day >= 1 && day <= days && hour < 24 && minute < 60 && second < 60
}

// Observations only: neither the current-head list nor a GitHub login proves
// trusted reviewer role, a persistent eligible human approval, or merge authority.
fn exact_head_approvals(
    reviews: &[Value],
    author: &str,
    author_id: u64,
    head: &str,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut ids = std::collections::BTreeSet::new();
    let mut logins = std::collections::BTreeMap::<String, u64>::new();
    let mut accounts = std::collections::BTreeMap::<u64, String>::new();
    let mut latest = std::collections::BTreeMap::<u64, (&str, bool, String)>::new();
    logins.insert(author.to_ascii_lowercase(), author_id);
    accounts.insert(author_id, author.to_ascii_lowercase());
    for review in reviews {
        let id = positive_id(review, "id")?;
        if !ids.insert(id) {
            return Err("duplicate review identity".into());
        }
        let state = review["state"].as_str().ok_or("missing review state")?;
        if matches!(state, "COMMENTED" | "PENDING") {
            continue;
        }
        if !matches!(state, "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED") {
            return Err("unknown review state".into());
        }
        let user = review["user"]["login"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.trim() == *s)
            .ok_or("missing reviewer")?;
        let user_id = positive_id(&review["user"], "id")?;
        let key = user.to_ascii_lowercase();
        if logins
            .insert(key.clone(), user_id)
            .is_some_and(|prior| prior != user_id)
            || accounts
                .insert(user_id, key.clone())
                .is_some_and(|prior| prior != key)
        {
            return Err("inconsistent reviewer account identity".into());
        }
        if user_id == author_id {
            continue;
        }
        let time = review["submitted_at"]
            .as_str()
            .filter(|s| canonical_review_time(s))
            .ok_or("invalid review timestamp")?;
        let commit = review["commit_id"]
            .as_str()
            .filter(|s| valid_oid(s))
            .ok_or("invalid reviewed commit")?;
        let approves_head = state == "APPROVED" && commit == head;
        // Review IDs establish identity, not independently authenticated chronology.
        // All decisive reviews at the latest UTC second must approve this head.
        match latest.entry(user_id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((time, approves_head, key));
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let prior = entry.get_mut();
                if time > prior.0 {
                    *prior = (time, approves_head, key);
                } else if time == prior.0 {
                    prior.1 &= approves_head;
                }
            }
        }
    }
    let mut approved: Vec<_> = latest
        .into_values()
        .filter_map(|(_, approves_head, user)| approves_head.then_some(user))
        .collect();
    approved.sort();
    Ok(approved)
}
fn positive_id(value: &Value, field: &str) -> Result<u64, Box<dyn Error>> {
    Ok(value[field]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("missing or invalid provider ID")?)
}
fn positive_attempt(value: &Value) -> Result<u32, Box<dyn Error>> {
    let attempt = u32::try_from(positive_id(value, "run_attempt")?)?;
    Ok(attempt)
}
fn same_run_observation(a: &Value, b: &Value) -> bool {
    [
        "id",
        "run_attempt",
        "head_sha",
        "status",
        "conclusion",
        "updated_at",
        "name",
        "event",
        "created_at",
    ]
    .iter()
    .all(|key| a.get(*key).is_some() && a.get(*key) == b.get(*key))
}
fn parse_job(
    job: &Value,
    run_id: u64,
    attempt: u32,
    head: &str,
) -> Result<JobSnapshot, Box<dyn Error>> {
    if positive_id(job, "run_id")? != run_id
        || positive_attempt(job)? != attempt
        || job["head_sha"].as_str() != Some(head)
    {
        return Err("job belongs to another run, attempt or head".into());
    }
    let raw = match job.get("steps") {
        Some(Value::Array(items)) => items.as_slice(),
        // Missing/null inventories are not execution evidence, even when the
        // provider reports a completed failure or success.
        None | Some(Value::Null) => &[],
        _ => return Err("invalid job step inventory".into()),
    };
    let mut steps = Vec::new();
    let mut numbers = std::collections::BTreeSet::new();
    let mut executed_steps = 0u32;
    for step in raw {
        let number = u32::try_from(positive_id(step, "number")?)?;
        if !numbers.insert(number) {
            return Err("duplicate step number".into());
        }
        let name = step["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("step missing name")?;
        let status = step["status"].as_str().ok_or("step missing status")?;
        let conclusion = step["conclusion"].as_str();
        if status == "completed" && conclusion == Some("success") {
            executed_steps = executed_steps.checked_add(1).ok_or("step count overflow")?;
        }
        steps.push(StepSnapshot {
            number,
            name: name.to_owned(),
            status: status.to_owned(),
            conclusion: conclusion.map(str::to_owned),
        });
    }
    // A provider-successful job cannot contain a failed, unfinished or unknown step.
    // Setup-only success is still not material qualification; that is a separate gate.
    let has_execution = steps.iter().any(|step| {
        step.status == "completed"
            && matches!(
                step.conclusion.as_deref(),
                Some("success" | "failure" | "timed_out")
            )
    });
    if has_execution && job["runner_id"].as_u64().filter(|id| *id > 0).is_none() {
        return Err("executed step inventory missing allocated runner".into());
    }
    if job["status"].as_str() == Some("completed")
        && job["conclusion"].as_str() == Some("success")
        && !steps.is_empty()
        && steps.iter().any(|step| {
            step.status != "completed"
                || !matches!(step.conclusion.as_deref(), Some("success" | "skipped"))
        })
    {
        return Err("successful job has inconsistent step conclusions".into());
    }
    Ok(JobSnapshot {
        id: positive_id(job, "id")?,
        run_id,
        run_attempt: attempt,
        runner_id: job["runner_id"].as_u64().unwrap_or(0),
        head_sha: head.to_owned(),
        name: job["name"].as_str().ok_or("job missing name")?.to_owned(),
        status: job["status"]
            .as_str()
            .ok_or("job missing status")?
            .to_owned(),
        conclusion: job["conclusion"].as_str().map(str::to_owned),
        executed_steps,
        steps,
    })
}

fn parse_explicit_dependencies(body: &str, current_repository: &str) -> Vec<DependencyIdentity> {
    let mut found = std::collections::BTreeSet::new();
    const PHRASES: [&str; 5] = [
        "stacked on ",
        "depends on ",
        "depends upon ",
        "requires pr ",
        "parent pr ",
    ];
    for line in body.lines() {
        let lower = line
            .trim()
            .trim_start_matches(['*', '#', '>', ' '])
            .to_ascii_lowercase();
        for phrase in PHRASES {
            if let Some(mut tail) = lower.strip_prefix(phrase) {
                tail = tail.trim_start();
                if let Some(rest) = tail.strip_prefix("pr ") {
                    tail = rest.trim_start();
                }
                let token = tail
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches('[')
                    .trim_start_matches('(');
                let (repository, number_text) = if let Some(number) = token.strip_prefix('#') {
                    (current_repository.to_owned(), number)
                } else if let Some((repo, number)) = token.rsplit_once('#') {
                    (repo.to_owned(), number)
                } else {
                    break;
                };
                if repository.split('/').count() == 2
                    && repository
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '/'))
                {
                    let digits: String = number_text
                        .chars()
                        .take_while(|ch| ch.is_ascii_digit())
                        .collect();
                    if let Ok(pull_request) = digits.parse::<u64>() {
                        found.insert(DependencyIdentity {
                            repository,
                            pull_request,
                        });
                    }
                }
                break;
            }
        }
    }
    found.into_iter().collect()
}

fn assess(
    state: &str,
    merged: bool,
    draft: bool,
    head_sha: &str,
    mergeable: Option<bool>,
    runs: &[WorkflowSnapshot],
) -> String {
    if state != "open" || merged {
        return "CLOSED_OR_MERGED".into();
    }
    if draft {
        return "DRAFT".into();
    }
    if head_sha.len() != 40 && head_sha.len() != 64 {
        return "MISSING_OR_INVALID_HEAD_SHA".into();
    }
    match mergeable {
        None => return "MERGEABILITY_UNKNOWN".into(),
        Some(false) => return "TEXTUAL_CONFLICT".into(),
        Some(true) => {}
    }
    if runs.is_empty() {
        return "NOT_EXECUTED".into();
    }
    let current = runs
        .iter()
        .filter(|run| run.head_sha == head_sha)
        .collect::<Vec<_>>();
    if current.is_empty() {
        return "STALE_CHECKS_ONLY".into();
    }
    if current.iter().any(|run| run.status != "completed") {
        return "CHECKS_IN_PROGRESS".into();
    }
    // Distinguish an empty execution inventory from a real failed test.
    // Failed steps are evidence of execution even when no step succeeded.
    let no_steps = current.iter().any(|run| {
        run.jobs.is_empty()
            || run
                .jobs
                .iter()
                .any(|job| job.status == "completed" && job.steps.is_empty())
    });
    let step_failed = current.iter().any(|run| {
        run.jobs.iter().any(|job| {
            job.steps.iter().any(|step| {
                step.status == "completed"
                    && matches!(step.conclusion.as_deref(), Some("failure" | "timed_out"))
            })
        })
    });
    if no_steps {
        return if step_failed {
            "MIXED_ADMISSION_AND_TEST_FAILURE"
        } else {
            "NOT_EXECUTED"
        }
        .into();
    }
    if current
        .iter()
        .any(|run| run.conclusion.as_deref() != Some("success"))
    {
        return "CHECKS_FAILED_OR_NEUTRAL".into();
    }
    if current.iter().any(|run| {
        run.executed_steps == 0
            || run
                .jobs
                .iter()
                .any(|job| job.executed_steps == 0 && job.status == "completed")
    }) {
        return "NOT_EXECUTED".into();
    }
    if current
        .iter()
        .any(|run| run.jobs.iter().any(|job| job.status != "completed"))
    {
        return "CHECKS_IN_PROGRESS".into();
    }
    if current.iter().any(|run| {
        run.jobs
            .iter()
            .any(|job| job.conclusion.as_deref() != Some("success"))
    }) {
        return "CHECKS_FAILED_OR_NEUTRAL".into();
    }
    // Execution is established, but required-check policy and semantic gates are separate.
    "CHECKS_EXECUTED_GREEN_POLICY_UNVERIFIED".into()
}

fn now_utc() -> String {
    // Collection timestamp is generated by the runner's system clock.
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("atto-github-discover: {error}");
            ExitCode::FAILURE
        }
    }
}
async fn run() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() < 2 {
        return Err("usage: atto-github-discover <config.json> <output.json>".into());
    }
    let config: Config = serde_json::from_str(&fs::read_to_string(&args[0])?)?;
    if config.repositories.is_empty() {
        return Err("config.repositories must not be empty".into());
    }
    if config.max_pull_requests_per_repository == 0
        || config.max_pull_requests_per_repository > PER_PAGE * 10
    {
        return Err("max_pull_requests_per_repository must be between 1 and 1000".into());
    }
    let token =
        env::var("GITHUB_TOKEN").map_err(|_| "GITHUB_TOKEN environment variable is required")?;
    let github = Github::new(&token)?;
    let mut repositories = Vec::new();
    for repository in &config.repositories {
        eprintln!("discovering {repository}");
        repositories.push(
            github
                .discover_repo(repository, config.max_pull_requests_per_repository)
                .await?,
        );
    }
    let snapshot = Snapshot {
        schema_version: 1,
        collected_at: now_utc(),
        repositories,
    };
    fs::write(&args[1], serde_json::to_vec_pretty(&snapshot)?)?;
    println!("wrote read-only discovery snapshot to {}", args[1]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(sha: &str, status: &str, conclusion: Option<&str>) -> WorkflowSnapshot {
        WorkflowSnapshot {
            id: 1,
            run_attempt: 1,
            latest_observed_attempt: 1,
            name: "CI".into(),
            event: "pull_request".into(),
            status: status.into(),
            conclusion: conclusion.map(str::to_owned),
            head_sha: sha.into(),
            url: "".into(),
            created_at: "".into(),
            jobs: vec![JobSnapshot {
                id: 2,
                run_id: 1,
                run_attempt: 1,
                runner_id: 42,
                head_sha: sha.into(),
                name: "unit".into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                executed_steps: 2,
                steps: vec![
                    StepSnapshot {
                        number: 1,
                        name: "build".into(),
                        status: "completed".into(),
                        conclusion: Some("success".into()),
                    },
                    StepSnapshot {
                        number: 2,
                        name: "test".into(),
                        status: "completed".into(),
                        conclusion: Some("success".into()),
                    },
                ],
            }],
            executed_steps: 2,
        }
    }
    #[test]
    fn job_parser_binds_attempt_and_counts_success_only() {
        let mut job = serde_json::json!({
            "id": 9, "run_id": 4, "run_attempt": 2, "head_sha": "abc",
            "name": "unit", "runner_id": 42, "status": "completed", "conclusion": "success",
            "steps": [
                {"number":1,"name":"test","status":"completed","conclusion":"success"},
                {"number":2,"name":"optional","status":"completed","conclusion":"skipped"},
                {"number":3,"name":"optional2","status":"completed","conclusion":"skipped"}
            ]
        });
        let parsed = parse_job(&job, 4, 2, "abc").unwrap();
        assert_eq!(parsed.executed_steps, 1);
        assert_eq!(parsed.runner_id, 42);
        assert_eq!(parsed.head_sha, "abc");
        let mut contradictory = job.clone();
        contradictory["steps"][2]["conclusion"] = serde_json::json!("failure");
        assert!(parse_job(&contradictory, 4, 2, "abc").is_err());
        contradictory["conclusion"] = serde_json::json!("failure");
        assert_eq!(
            parse_job(&contradictory, 4, 2, "abc")
                .unwrap()
                .executed_steps,
            1
        );
        let mut absent_runner = job.clone();
        absent_runner["runner_id"] = serde_json::json!(0);
        assert!(parse_job(&absent_runner, 4, 2, "abc").is_err());
        absent_runner["runner_id"] = Value::Null;
        assert!(parse_job(&absent_runner, 4, 2, "abc").is_err());
        assert!(parse_job(&job, 4, 1, "abc").is_err());
        assert!(parse_job(&job, 5, 2, "abc").is_err());
        assert!(parse_job(&job, 4, 2, "other").is_err());
        job["steps"][1]["number"] = serde_json::json!(1);
        assert!(parse_job(&job, 4, 2, "abc").is_err());
        job["steps"] = Value::Null;
        let empty = parse_job(&job, 4, 2, "abc").unwrap();
        assert!(empty.steps.is_empty());
        assert_eq!(empty.executed_steps, 0);
        job["conclusion"] = serde_json::json!("failure");
        assert_eq!(parse_job(&job, 4, 2, "abc").unwrap().executed_steps, 0);
        contradictory["runner_id"] = serde_json::json!(0);
        assert!(parse_job(&contradictory, 4, 2, "abc").is_err());
        job["steps"] = serde_json::json!("not an inventory");
        assert!(parse_job(&job, 4, 2, "abc").is_err());
    }
    #[test]
    fn exact_head_review_controls() {
        let head = "a".repeat(40);
        let old = "b".repeat(40);
        let review = |id: u64, user: &str, state: &str, sha: &str| {
            serde_json::json!({
                "id": id, "user": {"login": user, "id": match user.to_ascii_lowercase().as_str() {"author" => 1, "reviewer" => 2, _ => 3}}, "state": state, "commit_id": sha,
                "submitted_at": format!("2026-12-07T00:00:{id:02}Z")
            })
        };
        let good = review(1, "Reviewer", "APPROVED", &head);
        let stale = review(2, "Other", "APPROVED", &old);
        let own = review(3, "AUTHOR", "APPROVED", &head);
        let comment = review(4, "reviewer", "COMMENTED", &head);
        assert_eq!(
            exact_head_approvals(&[good.clone(), stale, own, comment], "author", 1, &head).unwrap(),
            vec!["reviewer".to_owned()]
        );
        for state in ["CHANGES_REQUESTED", "DISMISSED"] {
            let revoke = review(5, "reviewer", state, &head);
            assert!(
                exact_head_approvals(&[revoke, good.clone()], "author", 1, &head)
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(exact_head_approvals(&[good.clone(), good.clone()], "author", 1, &head).is_err());
        let mut alias = review(6, "Reviewer", "APPROVED", &head);
        alias["user"]["id"] = serde_json::json!(99);
        assert!(exact_head_approvals(&[good.clone(), alias], "author", 1, &head).is_err());
        let mut malformed = review(7, "Reviewer", "DISMISSED", &head);
        malformed["submitted_at"] = serde_json::json!("9999-garbage");
        assert!(exact_head_approvals(&[good, malformed], "author", 1, &head).is_err());
        for t in ["2024-02-29T23:59:59Z", "2000-02-29T00:00:00Z"] {
            assert!(canonical_review_time(t));
        }
        for t in [
            "1900-02-29T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:60Z",
            "2026-01-01T00:00:00+00:00",
        ] {
            assert!(!canonical_review_time(t));
        }
    }
    #[test]
    fn same_second_decisive_reviews_fail_closed_in_both_orders() {
        let head = "a".repeat(40);
        let old = "b".repeat(40);
        let review = |id: u64, state: &str, sha: &str, time: &str| {
            serde_json::json!({
                "id": id, "user": {"login": "reviewer", "id": 2},
                "state": state, "commit_id": sha, "submitted_at": time
            })
        };
        let time = "2026-12-08T00:00:01Z";
        for (state, sha) in [
            ("CHANGES_REQUESTED", head.as_str()),
            ("DISMISSED", head.as_str()),
            ("APPROVED", old.as_str()),
        ] {
            for (a, b) in [(1, 2), (2, 1)] {
                let good = review(a, "APPROVED", &head, time);
                let bad = review(b, state, sha, time);
                for order in [[good.clone(), bad.clone()], [bad.clone(), good.clone()]] {
                    assert!(exact_head_approvals(&order, "author", 1, &head)
                        .unwrap()
                        .is_empty());
                }
                let later = review(3, "APPROVED", &head, "2026-12-08T00:00:02Z");
                assert_eq!(
                    exact_head_approvals(&[good, bad, later], "author", 1, &head).unwrap(),
                    vec!["reviewer".to_owned()]
                );
            }
        }
        let a = review(1, "APPROVED", &head, time);
        let b = review(2, "APPROVED", &head, time);
        assert_eq!(
            exact_head_approvals(&[a, b], "author", 1, &head).unwrap(),
            vec!["reviewer".to_owned()]
        );
    }
    #[test]
    fn changed_path_inventory_requires_complete_rename_footprint() {
        let renamed = serde_json::json!({"filename":"new/file.rs","status":"renamed","previous_filename":"old/file.rs"});
        let copied = serde_json::json!({"filename":"copy.rs","status":"copied","previous_filename":"old/file.rs"});
        let modified = serde_json::json!({"filename":"é.rs","status":"modified"});
        assert_eq!(
            complete_changed_paths(&[renamed.clone(), copied.clone(), modified.clone()], 3)
                .unwrap(),
            vec!["copy.rs", "new/file.rs", "old/file.rs", "é.rs"]
        );
        assert!(complete_changed_paths(std::slice::from_ref(&renamed), 2).is_err());
        assert!(complete_changed_paths(&[renamed.clone(), renamed.clone()], 2).is_err());
        for invalid in [
            serde_json::json!({"status":"added"}),
            serde_json::json!({"filename":"a//b","status":"modified"}),
            serde_json::json!({"filename":"a/../b","status":"modified"}),
            serde_json::json!({"filename":"a","status":"future"}),
            serde_json::json!({"filename":"a","status":"renamed"}),
            serde_json::json!({"filename":"a","status":"copied","previous_filename":"a"}),
            serde_json::json!({"filename":"a","status":"modified","previous_filename":"b"}),
        ] {
            assert!(complete_changed_paths(&[invalid], 1).is_err());
        }
        assert_eq!(
            complete_changed_paths(&[], 0).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            complete_changed_paths(
                &[
                    modified,
                    serde_json::json!({"filename":"e\u{301}.rs","status":"added"})
                ],
                2
            )
            .unwrap()
            .len(),
            2
        );
    }

    #[test]
    fn draft_never_becomes_eligible() {
        assert_eq!(
            assess(
                "open",
                false,
                true,
                &"a".repeat(40),
                Some(true),
                &[run(&"a".repeat(40), "completed", Some("success"))]
            ),
            "DRAFT"
        );
    }
    #[test]
    fn mergeable_is_not_enough() {
        assert_eq!(
            assess(
                "open",
                false,
                false,
                &"a".repeat(40),
                Some(true),
                &[run(&"a".repeat(40), "completed", Some("success"))]
            ),
            "CHECKS_EXECUTED_GREEN_POLICY_UNVERIFIED"
        );
    }
    #[test]
    fn zero_runs_are_not_executed() {
        assert_eq!(
            assess("open", false, false, &"a".repeat(40), Some(true), &[]),
            "NOT_EXECUTED"
        );
    }
    #[test]
    fn stale_runs_are_not_accepted() {
        assert_eq!(
            assess(
                "open",
                false,
                false,
                &"b".repeat(40),
                Some(true),
                &[run(&"a".repeat(40), "completed", Some("success"))]
            ),
            "STALE_CHECKS_ONLY"
        );
    }
    #[test]
    fn failed_run_blocks() {
        assert_eq!(
            assess(
                "open",
                false,
                false,
                &"a".repeat(40),
                Some(true),
                &[run(&"a".repeat(40), "completed", Some("failure"))]
            ),
            "CHECKS_FAILED_OR_NEUTRAL"
        );
    }
    #[test]
    fn distinguishes_empty_failure_from_executed_failure() {
        let sha = "a".repeat(40);
        let mut empty = run(&sha, "completed", Some("failure"));
        empty.jobs[0].steps.clear();
        empty.jobs[0].executed_steps = 0;
        empty.jobs[0].conclusion = Some("failure".into());
        empty.executed_steps = 0;
        assert_eq!(
            assess("open", false, false, &sha, Some(true), &[empty]),
            "NOT_EXECUTED"
        );
        let mut empty = run(&sha, "completed", Some("failure"));
        empty.jobs[0].steps.clear();
        empty.jobs[0].executed_steps = 0;
        empty.executed_steps = 0;
        let mut failed = run(&sha, "completed", Some("failure"));
        failed.jobs[0].steps[0].conclusion = Some("failure".into());
        failed.jobs[0].conclusion = Some("failure".into());
        failed.jobs[0].executed_steps = 1;
        failed.executed_steps = 1;
        assert_eq!(
            assess("open", false, false, &sha, Some(true), &[empty, failed]),
            "MIXED_ADMISSION_AND_TEST_FAILURE"
        );
    }
    #[test]
    fn dependency_extraction_requires_explicit_language() {
        assert_eq!(
            parse_explicit_dependencies(
                "Stacked on #12\nSee issue #99\nDepends on #14\nParent PR #21",
                "atto-lang/atto-source.rs"
            ),
            vec![
                DependencyIdentity {
                    repository: "atto-lang/atto-source.rs".into(),
                    pull_request: 12
                },
                DependencyIdentity {
                    repository: "atto-lang/atto-source.rs".into(),
                    pull_request: 14
                },
                DependencyIdentity {
                    repository: "atto-lang/atto-source.rs".into(),
                    pull_request: 21
                }
            ]
        );
    }
    #[test]
    fn parses_markdown_stacked_reference() {
        assert_eq!(parse_explicit_dependencies("**Stacked on [atto-lang/atto-source.llvm#1875](https://github.com/atto-lang/atto-source.llvm/pull/1875)**","atto-lang/atto-source.rs"),vec![DependencyIdentity{repository:"atto-lang/atto-source.llvm".into(),pull_request:1875}]);
    }
    #[test]
    fn ignores_cross_repository_dependency_urls() {
        assert!(parse_explicit_dependencies(
            "Stacked on https://github.com/atto-lang/other/pull/90",
            "atto-lang/atto-source.rs"
        )
        .is_empty());
    }
}
