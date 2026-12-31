# Architecture

## 1. Mission and boundaries

`atto-integration.rs` is the control plane for building reproducible integration candidates across the AttoLang compiler ecosystem. It coordinates independent repositories without pretending that GitHub can atomically merge several repositories in one transaction.

It has five responsibilities:

1. Discover eligible pull requests and capture immutable repository/PR/base/head identities.
2. Order candidates by explicit dependencies and compatibility constraints.
3. Construct disposable integration candidates against the current trunk(s).
4. Collect exact-candidate CI, behavioral, security, and formal-methods evidence.
5. Promote only a fully qualified candidate, then publish the resulting commit identities in an ecosystem release manifest.

It is not a replacement for Git, GitHub branch protection, repository-local CI, compiler test suites, or code review.

## 2. Trunk model

Each source repository has one canonical long-lived development branch, normally `main`. Developers use short-lived branches and small PRs. Integration branches are temporary, named by batch and immutable candidate identity, and deleted after promotion or abandonment.

Do not turn `integration`, `staging`, or a release branch into a second development trunk. A staging ref exists only to validate a combined snapshot.

## 3. Control-plane components

- **Discovery adapter:** reads PR metadata, labels, dependencies, approvals, and branch protection.
- **Manifest builder:** freezes each candidate's repository, PR number, base SHA, and head SHA.
- **Dependency planner:** validates the DAG and produces a deterministic ordering.
- **Candidate builder:** creates an ephemeral branch/worktree or merge-queue candidate from the latest expected trunk.
- **Qualification engine:** executes required checks and records receipts keyed to exact candidate SHAs.
- **Promotion controller:** rechecks heads and trunk baselines, then performs guarded fast-forward/merge-queue promotion.
- **Ledger:** stores immutable manifests, candidate SHAs, check outcomes, artifacts, and promotion receipts.

The first crate release implements manifest validation and deterministic planning. Remote adapters must be added behind narrow interfaces and must not weaken the evidence rules.

## 4. Per-repository and ecosystem candidates

A candidate is a tuple of:
- repository full name;
- pull request number;
- base branch and exact base commit SHA;
- exact PR head commit SHA;
- declared dependencies;
- generated integration candidate commit SHA (once constructed).

A cross-repository batch is a **snapshot vector**: one exact candidate or trunk SHA for every participating repository. The snapshot vector is the unit of ecosystem compatibility testing.

Cross-repository promotion is not atomic. Promote repositories independently using their own protected-trunk policy, then publish a release/integration manifest listing the exact promoted SHAs. If one repository cannot be promoted, do not claim the ecosystem snapshot is fully promoted; either hold dependent promotions or create an explicitly versioned compatibility exception.

## 5. Candidate construction strategies

Preferred order:

1. GitHub native merge queue for PRs targeting a single repository, where available.
2. Ephemeral candidate branches for combined PR testing, built from the latest trunk.
3. Local Git worktrees for deterministic, isolated integration experiments.

Candidates must never mutate contributor branches. Semantic conflict resolution is a code change: resolve it in the relevant PR branch or an explicit integration-fix PR, then rerun qualification. A text-level auto-merge is not proof of semantic correctness.

A staging candidate should be refreshed when its trunk base changes or any included PR head changes. Previous evidence is invalidated for the changed candidate SHA.

## 6. CI and evidence pipeline

The queue distinguishes:
- `PASS`: required job executed and completed successfully for the exact candidate SHA;
- `FAIL`: required job executed and failed;
- `NOT_EXECUTED`: missing workflow, zero steps, no runner, skipped, cancelled, queued indefinitely, unavailable minutes, or no exact-head receipt;
- `STALE`: evidence is tied to a different SHA or superseded base.

Only all-required-`PASS` candidates can be promoted. `NOT_EXECUTED` and `STALE` are not soft passes.

If the source repository cannot be checked out from a separate test organization, mirror the candidate Git tree into a temporary branch inside the test organization and run Actions against that local mirror. Do not give the test organization secrets or cross-organization checkout credentials. Record the source tree SHA and mirror tree SHA and verify they are identical before execution. A mirror run is portable test evidence, but it does not replace required source-repository checks or exact source-head qualification unless the policy explicitly permits that evidence class.

## 7. Failure handling

- **Merge conflict:** create a resolution commit on the PR branch or a dedicated integration-fix PR; retain the original and resolution SHAs in the ledger.
- **Semantic conflict:** require tests describing the intended combined behavior; do not choose one side mechanically.
- **No runner / zero steps / exhausted minutes:** classify as `NOT_EXECUTED`; optionally use the isolated mirror workflow described above.
- **Flaky check:** rerun the failed job, preserve both attempts, and require a clean successful attempt under the repository policy.
- **Candidate head moved:** invalidate candidate qualification and rebuild from the new exact head.
- **Trunk advanced:** rebuild or rebase the candidate onto the new trunk and rerun affected combined checks.
- **Cross-backend mismatch:** block promotion of the affected semantic change until the compatibility matrix is understood and the intended behavior is explicit.

## 8. Safety and auditability

- Never force-push a protected trunk.
- Never promote by branch name alone; compare exact expected SHA before and after mutation.
- Never treat an empty check list as success.
- Never infer a test pass from a workflow's overall green status if required jobs did not execute.
- Do not copy secrets into mirror repositories or artifacts.
- Keep an append-only record of candidate inputs, outputs, evidence, approvals, and promotion results.

## 7. Workspace crates

- **atto-integration-core** — candidate model and SHA validation.
- **dependency-graph** — deterministic topological sort, missing-edge and cycle detection.
- **stack-planner** — conservative batching of path-disjoint candidates.
- **evidence-ledger** — exact-head receipt model and fail-closed validation.
- **integration-engine** — orchestration and promotion gate.
- **atto-integration** — local plan/validation CLI.

GitHub integration is intentionally not wired yet. The safe sequence is read-only discovery, immutable manifests, dry-run plans, isolated staging synthesis, qualification, approval, then guarded ref writes.

## Intended execution

1. Discover PRs across configured compiler repositories.
2. Capture base/head SHAs, changed paths, dependencies, reviews, and checks.
3. Validate graph and build deterministic batches.
4. Build disposable staging refs from explicit manifests.
5. Run backend and cross-backend conformance checks.
6. Verify exact-head receipts, negative tests, and formal results.
7. Promote with a lease on the expected target SHA and preserve rollback data.
