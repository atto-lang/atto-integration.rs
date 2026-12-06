# Roadmap

## Phase 0 — Local safety scaffold
- [x] Candidate schema and full-SHA validation
- [x] Dependency ordering and cycle detection
- [x] Conservative path-overlap batching
- [x] Exact-head receipts and fail-closed promotion gate
- [x] Local CLI

## Phase 1 — GitHub read-only
- [x] Discover PRs and checks in configured repositories
- [x] Record reviews, changed paths, draft state, and declared dependencies
- [x] Immutable candidate snapshots and stale-head assessment
- [ ] Validate discovered required-check names against repository rulesets

## Phase 2 — Staging synthesis
- [x] Deterministic dry-run integration manifests
- [x] Repository-qualified dependency graph
- [x] Conservative per-repository batches capped at 15
- [x] Exact base/head SHA and manifest digest
- [ ] Semantic conflict analysis beyond changed-path overlap

## Phase 3 — Local materialization
- [x] Verify manifest digest, repository/base/head identities, batch constraints, and dependency order
- [x] Fetch exact PR heads into local-only refs and verify full SHAs/common merge bases
- [x] Merge candidates cumulatively in a disposable worktree using Git's merge engine
- [x] Preserve source PR/head/manifest provenance in merge commit trailers
- [x] Create expected-absent local candidate refs; never push from the materializer
- [x] Audit Git hooks, merge drivers, filters, credential helpers, fsmonitor and checkout root
- [ ] Complete exact-head Rust CI and integration tests

## Phase 4 — Candidate qualification
- [x] Bind qualification to exact candidate commit/tree and manifest digest
- [x] Require completed successful workflow jobs and nonzero executed steps
- [x] Require latest negative-control evidence and provenance
- [x] Support optional exact-candidate formal-check receipts
- [x] Fail closed on missing policy/evidence
- [ ] Collect qualification evidence directly from GitHub Actions and formal artifacts

## Phase 5 — Remote promotion
- [ ] Verify repository rulesets/branch protection and required reviewers
- [ ] Require explicit operator approval
- [ ] Re-fetch candidate and target refs and verify expected SHAs
- [ ] Use compare-and-swap staging updates
- [ ] Requalify the exact remote staging SHA
- [ ] Rollback and audit recovery

## Phase 6 — VCS research
- [ ] Jujutsu stacked-change developer workflow
- [ ] Pijul patch-composition experiment
- [ ] Semantic conflict detection for AST, type system, ownership, ABI, and runtime contracts
