# Read-only GitHub discovery

The `github-discovery` crate adds `atto-github-discover`, a read-only GitHub REST client. It requires a fine-grained or installation token supplied through `GITHUB_TOKEN` with read access to pull requests, contents, and Actions metadata in each configured repository.

## Run

```sh
GITHUB_TOKEN="$GITHUB_TOKEN" cargo run -p github-discovery -- discovery/config.json discovery/snapshot.json
```

The config lists repositories and the per-repository PR cap. The client captures open PR metadata, full base/head SHAs, changed paths, typed repository-qualified dependencies, latest per-reviewer approval state, and workflow-run summaries including job conclusions and counts of completed successful steps. It follows API pagination for PRs, changed files, and workflow runs.

## Assessment semantics

- `DRAFT`: not a merge candidate.
- `TEXTUAL_CONFLICT`: GitHub reports mergeable=false.
- `MERGEABILITY_UNKNOWN`: GitHub has not resolved mergeability.
- `NOT_EXECUTED`: no workflow run exists at the head.
- `STALE_CHECKS_ONLY`: no run matches the current head SHA.
- `CHECKS_IN_PROGRESS`: at least one current-head workflow is unfinished.
- `CHECKS_FAILED_OR_NEUTRAL`: a current-head run did not conclude success.
- `CHECKS_EXECUTED_GREEN_POLICY_UNVERIFIED`: current-head run summaries and returned jobs/steps executed successfully, but required-check completeness, branch protection, and semantic compatibility are not established.

**There is intentionally no PASS or merge-ready state in this discovery client.** A green workflow summary alone does not prove nonzero jobs or steps, completeness of required checks, negative-control coverage, required reviews, or semantic compatibility. The evidence-ledger gate remains authoritative. The client performs GET requests only and never creates branches, comments, reviews, merges, or ref updates.

Dependencies are extracted only from explicit lines containing phrases such as `Stacked on #N`, `Depends on #N`, `Depends upon #N`, `Requires PR #N`, or `Parent PR #N`. This is advisory metadata; cross-repository dependency identifiers need a later typed manifest.

## Attempt-bound collection

The collector reads the run detail before and after fetching all pages from `/actions/runs/{run_id}/attempts/{attempt}/jobs`. A changed run observation, duplicate identity, missing required array or count, inconsistent count, or exhausted pagination cap aborts collection. Each job must match run ID, attempt and head; steps retain names, numbers, status and conclusion. Discovery snapshot schema remains 1 but the planner now requires attempt fields (older snapshots with workflows must be regenerated). Only successful completed steps are counted. This does not prove that pagination was an atomic provider snapshot or that separate runs could not appear after listing; it is not an authenticated promotion authorization, nor a complete staging-candidate qualification evidence emitter. The qualification schema 3 must be assembled separately from the candidate's own observations, negative controls and policy. No writes to GitHub are performed by the collector.

## Runner and job-head evidence

Discovery retains the provider job head and allocated runner ID. A missing or zero runner ID with no executed steps remains a nonexecution observation; a material execution observation without a positive runner ID is invalid. Staging requires each required job to carry a positive runner ID and the same head as its enclosing run. Regenerate older discovery snapshots. This still does not establish the actual checkout tree or authenticated runner provenance.
