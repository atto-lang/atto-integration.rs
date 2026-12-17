# Read-only GitHub discovery

The `github-discovery` crate adds `atto-github-discover`, a read-only GitHub REST client. It requires a fine-grained or installation token supplied through `GITHUB_TOKEN` with read access to pull requests, contents, and Actions metadata in each configured repository.

## Run

```sh
GITHUB_TOKEN="$GITHUB_TOKEN" cargo run -p github-discovery -- discovery/config.json discovery/snapshot.json
```

The config lists repositories and the per-repository PR cap. The client captures open PR metadata, full base/head SHAs, changed paths, explicit same-repository dependencies, and workflow-run summaries. It follows API pagination for PRs, changed files, and workflow runs.

## Assessment semantics

- `DRAFT`: not a merge candidate.
- `TEXTUAL_CONFLICT`: GitHub reports mergeable=false.
- `MERGEABILITY_UNKNOWN`: GitHub has not resolved mergeability.
- `NOT_EXECUTED`: no workflow run exists at the head.
- `STALE_CHECKS_ONLY`: no run matches the current head SHA.
- `CHECKS_IN_PROGRESS`: at least one current-head workflow is unfinished.
- `CHECKS_FAILED_OR_NEUTRAL`: a current-head run did not conclude success.
- `CHECK_RUNS_GREEN_STEPS_UNVERIFIED`: all returned current-head run summaries succeeded, but the jobs/steps endpoint has not yet been inspected.

**There is intentionally no PASS or merge-ready state in this discovery client.** A green workflow summary alone does not prove nonzero jobs or steps, completeness of required checks, negative-control coverage, required reviews, or semantic compatibility. The evidence-ledger gate remains authoritative. The client performs GET requests only and never creates branches, comments, reviews, merges, or ref updates.

Dependencies are extracted only from explicit lines containing phrases such as `Stacked on #N`, `Depends on #N`, `Depends upon #N`, `Requires PR #N`, or `Parent PR #N`. This is advisory metadata; cross-repository dependency identifiers need a later typed manifest.
