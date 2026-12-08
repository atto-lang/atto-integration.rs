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
    name: String,
    status: String,
    conclusion: Option<String>,
    executed_steps: u32,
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
            client: Client::builder().default_headers(headers).build()?,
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
        for page in 1..=10 {
            let separator = if base.contains('?') { "&" } else { "?" };
            let url = format!("{base}{separator}per_page={PER_PAGE}&page={page}");
            let value: Value = self.get(&url).await?.json().await?;
            let items = match object_key {
                Some(key) => value
                    .get(key)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                None => value
                    .as_array()
                    .cloned()
                    .ok_or("GitHub API response was not an array")?,
            };
            let count = items.len();
            output.extend(items);
            if count < PER_PAGE {
                break;
            }
        }
        Ok(output)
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
        for raw in raw_pulls.into_iter().take(limit) {
            let number = raw["number"].as_u64().ok_or("PR missing number")?;
            let head_sha = raw["head"]["sha"].as_str().unwrap_or_default().to_owned();
            let files_url = format!("{API}/repos/{encoded}/pulls/{number}/files");
            let files = self.array_pages(&files_url, None).await?;
            let changed_paths = files
                .iter()
                .filter_map(|f| f["filename"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            let runs_url = format!(
                "{API}/repos/{encoded}/actions/runs?head_sha={head_sha}&event=pull_request"
            );
            let raw_runs = self.array_pages(&runs_url, Some("workflow_runs")).await?;
            let mut workflow_runs = Vec::new();
            for run in &raw_runs {
                let run_id = run["id"].as_u64().unwrap_or_default();
                let jobs_url = format!("{API}/repos/{encoded}/actions/runs/{run_id}/jobs");
                let raw_jobs = self.array_pages(&jobs_url, Some("jobs")).await?;
                let mut jobs = Vec::new();
                let mut total_executed_steps = 0u32;
                for job in &raw_jobs {
                    let job_id = job["id"].as_u64().unwrap_or_default();
                    let steps = job["steps"].as_array().cloned().unwrap_or_default();
                    let executed_steps = steps
                        .iter()
                        .filter(|step| {
                            step["status"].as_str() == Some("completed")
                                && step["conclusion"].as_str() != Some("skipped")
                        })
                        .count() as u32;
                    total_executed_steps += executed_steps;
                    jobs.push(JobSnapshot {
                        id: job_id,
                        name: job["name"].as_str().unwrap_or_default().to_owned(),
                        status: job["status"].as_str().unwrap_or("unknown").to_owned(),
                        conclusion: job["conclusion"].as_str().map(str::to_owned),
                        executed_steps,
                    });
                }
                workflow_runs.push(WorkflowSnapshot {
                    id: run_id,
                    name: run["name"].as_str().unwrap_or_default().to_owned(),
                    event: run["event"].as_str().unwrap_or_default().to_owned(),
                    status: run["status"].as_str().unwrap_or("unknown").to_owned(),
                    conclusion: run["conclusion"].as_str().map(str::to_owned),
                    head_sha: run["head_sha"].as_str().unwrap_or_default().to_owned(),
                    url: run["html_url"].as_str().unwrap_or_default().to_owned(),
                    created_at: run["created_at"].as_str().unwrap_or_default().to_owned(),
                    jobs,
                    executed_steps: total_executed_steps,
                });
            }
            let reviews_url = format!("{API}/repos/{encoded}/pulls/{number}/reviews");
            let raw_reviews = self.array_pages(&reviews_url, None).await?;
            let mut latest_reviews = std::collections::BTreeMap::<String, String>::new();
            for review in raw_reviews {
                if let (Some(user), Some(state)) =
                    (review["user"]["login"].as_str(), review["state"].as_str())
                {
                    let submitted = review["submitted_at"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let key = format!(
                        "{submitted}:{:020}",
                        review["id"].as_u64().unwrap_or_default()
                    );
                    let previous_key = latest_reviews
                        .get(user)
                        .map(|value| {
                            value
                                .split_once('|')
                                .map(|x| x.0.to_owned())
                                .unwrap_or_default()
                        })
                        .unwrap_or_default();
                    if key >= previous_key {
                        latest_reviews.insert(user.to_owned(), format!("{key}|{state}"));
                    }
                }
            }
            let approved_reviewers = latest_reviews
                .into_iter()
                .filter_map(|(user, value)| {
                    value
                        .split_once('|')
                        .filter(|(_, state)| *state == "APPROVED")
                        .map(|_| user)
                })
                .collect::<Vec<_>>();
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
    if current
        .iter()
        .any(|run| run.conclusion.as_deref() != Some("success"))
    {
        return "CHECKS_FAILED_OR_NEUTRAL".into();
    }
    if current.iter().any(|run| {
        run.jobs.is_empty()
            || run.executed_steps == 0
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
            name: "CI".into(),
            event: "pull_request".into(),
            status: status.into(),
            conclusion: conclusion.map(str::to_owned),
            head_sha: sha.into(),
            url: "".into(),
            created_at: "".into(),
            jobs: vec![JobSnapshot {
                id: 2,
                name: "unit".into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                executed_steps: 2,
            }],
            executed_steps: 2,
        }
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
