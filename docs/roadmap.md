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

## Cross-workstream execution gates (2026-12-08)

Keep all ten priorities active alongside [deploy hot-upgrade contract #38](https://github.com/atto-lang/atto-deploy-stack.rs/pull/38). A draft or host-reference result does not close a production milestone. Mark complete only when its acceptance gate is met.

| Priority | Deliverable | Status / acceptance gate |
|---|---|---|
| P0 | Git-object-bound staging footprint | Materializer compares exact unique-merge-base diff (NUL paths, rename disabled) with manifest and merges pinned commit, rechecks cumulative batch constraints. Rust workspace execution pending. Require trusted local Git object resolution and add adversarial checkout tests. |
| P0 | Delete/modify and rename/rename conflicts | Shared old/new path overlap guards and synthetic real Git controls; add typed operation/rename classification and reviewed resolution receipts. Copy metadata can conservatively fail exact equality. |
| P0 | Semantic resolution adapters | Pending. Preserve ownership, ABI, state/effect semantics; exact resulting tree, explicit resolution evidence and compiler regressions. No automatic ours/theirs fallback. |
| P0 | Combined candidate qualification | Structural commit/tree/manifest binding exists; run actual combined tree, all required material jobs and negative controls before promotion. |
| P0 | Automated executed CI receipts | Discovery binds attempts and runner evidence; integrate trusted required-job policy, material step identity, complete inventory, actual checkout/tree and freshness into qualification. Zero-step/no-runner = NOT_EXECUTED. |
| P1 | Supervisor-controlled outbound effects | [Java #3381](https://github.com/atto-lang/atto-source.java/pull/3381) adds physical-effect accounting/reentry guards; actual dispatch wiring, physical retirement and authenticated destination fencing pending. |
| P1 | Primary/standby failover | [Deploy #34](https://github.com/atto-lang/atto-deploy-stack.rs/pull/34) quorum/membership reference; demonstrate primary death, durable recovery, fenced promotion and deduplication. |
| P1 | Compiler-backend execution parity | Nine atto-source backends; common Atto guest corpus, exact compiler identity, real AOT execution where applicable; host reference is not guest parity. |
| P1 | Compositional promotion proof | Compose dependency order, tree resolution, required exact-candidate evidence, reviewer policy and compare-and-swap; model stale evidence and concurrent base movement. |
| P1 | PR merge campaign | Target 5–10 qualified merges per pass, up to 15 compatible staged candidates where policy allows. Resolve conflicts semantically and preserve independent review gates; no count-based bypass. |

Hot swap, hot upgrade, rolling deployment and forward-only rollback must use the same exact-artifact and durable-fencing discipline. The deployment controller does not acquire guest state or bypass runtime supervisors.

Alternate CI: independently authored source-free probes may establish runner capacity. A private-source mirror needs independently verified source/destination-specific authorization, incident-hold clearance, exact tree custody and cleanup; a passing probe is not full-source qualification.
