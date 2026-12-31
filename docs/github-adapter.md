# GitHub Adapter and SQLite Evidence

## Configuration

Set `GITHUB_TOKEN` (or `GH_TOKEN`) in the process environment. Use a fine-grained token with read access to pull requests, actions, and contents for discovery and evidence collection. Promotion PR creation needs pull-request write permission. Merge permission should remain separately controlled by branch protection and team policy.

Never pass tokens as CLI arguments, write them to manifests, or include them in logs.

## Commands

```sh
# Discover open PRs from a comma-separated repository list
atto-integration github-discover --repos atto-lang/atto-source.rs,atto-lang/atto-source.java --out queue.json

# Collect Actions job/step evidence for a candidate SHA into SQLite
atto-integration github-evidence --repo atto-lang/atto-source.rs --sha <40-char-sha> --db .atto-integration/evidence.sqlite

# View evidence-gate status
atto-integration gate --repo atto-lang/atto-source.rs --sha <40-char-sha> --checks rust-tests,clippy --db .atto-integration/evidence.sqlite
```

Discovery is read-only. It captures open PR number, base/head branch and SHA, draft state, a best-effort approval signal from reviewer states, and mergeability when GitHub has calculated it. Review state is advisory; repository CODEOWNERS and required-review policies remain authoritative.

Evidence collection reads workflow runs for the exact candidate SHA, then inspects their jobs and step summaries. A workflow job with zero executed steps is recorded as `NOT_EXECUTED`. A run with no jobs is also recorded as `NOT_EXECUTED`. A missing workflow run produces no receipt and therefore leaves required checks missing at the gate.

SQLite uses WAL and FULL synchronous mode. Receipts are append-only; a later retry creates another receipt, preserving prior attempts.

## Promotion safety

The API provides a separate operation for opening a normal promotion PR from a tested candidate ref. It does not merge. A merge operation is exposed separately and refuses if the promotion PR is closed or its current head SHA differs from the expected candidate SHA. Before using it, callers must evaluate the exact-SHA SQLite gate and rely on protected-branch required checks / merge queue. Do not grant the discovery process merge permissions by default.

GitHub does not offer a general multi-repository atomic transaction. Promote each repository under its own branch protection, then publish an ecosystem snapshot of exact resulting commit SHAs.


Direct REST promotion fails closed unless the target branch exposes configured required status checks through GitHub branch protection. If the repository uses a native merge queue or ruleset-only protection, enqueue the candidate through that native mechanism; do not weaken protection or bypass the queue to make the direct merge command work. The direct merge path also requires an open, non-draft PR, the expected target branch, and an unchanged PR head SHA.


## Candidate refs and native merge queues

Build candidates in detached worktrees from frozen commit SHAs. The reference publication script pushes the resulting candidate commit under a new `integration/candidate-*` ref, verifies the published ref points to the exact SHA, and refuses to overwrite a pre-existing ref. The CI integration test exercises first publication, idempotent repeat publication, overwrite rejection, and invalid-ref rejection. It does not update `main` or contributor branches. Local Git credentials are used for the push; the GitHub API token is not written to Git configuration or passed through command-line arguments by the script.

The CLI `enqueue` command first evaluates the SQLite evidence gate, refreshes the PR, verifies it remains open, non-draft, targets the expected base branch, and remains at the exact expected head SHA, then requests GitHub's asynchronous merge API with `merge_action=merge_queue` and `bypass_rules=false`. GitHub documents HTTP 202 for a new background request, HTTP 200 when already merged or already enqueued, and HTTP 409 when another asynchronous request is already pending; the adapter preserves the 409 response UUID. Use `--execute` to submit the request; without it the command is a dry run. A result with status `enqueued` means only that the PR entered the queue. Use `merge-result` to inspect pending/failed outcomes. Confirm eventual merge separately by checking the PR's merged state and merge commit SHA.

The CI workflow includes the `merge_group` event so GitHub merge-queue candidate commits run the same formatting, lint, shell syntax, and test gates. Repositories must configure their merge queue to require this workflow's check.


An async request result of `enqueued` is final for that request and does not later become `merged`. After queue processing, use `atto-integration pr-status --repo OWNER/REPO --pr NUMBER` to inspect the actual pull-request state and merge commit SHA. A merge is only recorded as completed when GitHub reports `merged=true` and provides the merge commit SHA.


The adapter uses GitHub REST API version `2026-03-10`, matching the currently documented asynchronous merge endpoint contract. The merge result endpoint is retained for 24 hours after its most recent update; the PR status command is the durable way to verify eventual merge state.


The evidence collector only relies on fields present in the GitHub REST step response: `status` and `conclusion`. A job is recorded as `PASS` only if the job conclusion is `success` and every returned step is `completed` with `conclusion=success`. Skipped, incomplete, neutral, or missing step data blocks qualification. GitHub's REST step schema does not expose the workflow-expression `outcome` property; the collector does not invent or infer that field.
