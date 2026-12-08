# AttoLang Integration Train

A Rust-based integration coordinator for collecting, ordering, qualifying, and preparing reproducible staging candidates across the AttoLang compiler ecosystem.

## Current capabilities

- Candidate validation and deterministic dependency ordering.
- Conservative path-overlap batching.
- Exact-head qualification evidence types and fail-closed promotion checks.
- Read-only GitHub PR discovery with changed paths, typed cross-repository stack references, review approvals, workflow runs, jobs, and executed-step counts.
- Dry-run staging manifest synthesis with SHA-256 identity, exact base/head SHAs, required workflow policy, review thresholds, dependency closure, and per-repository batches capped at 15.
- Local Git staging materialization in a disposable worktree, with exact PR-head verification, cumulative backend batches, provenance trailers, conflict aborts, and local-only candidate refs.
- Exact staging-candidate qualification for workflows, negative controls, and optional formal checks, all bound to the materialized commit/tree and source manifest digest.

## Safety boundary

The system can create local candidate refs and merge commits in an isolated worktree. It does **not** push, update remote staging refs, merge PRs on GitHub, or promote main. Materialized candidates remain unqualified until the exact candidate commit passes all configured workflows, negative controls, and formal checks. The qualification report always denies remote promotion.

Required workflow and negative-control policy files intentionally start empty. Configure only verified repository-specific check names; the planner blocks while policy is missing or empty. GitHub discovery performs read-only GET requests.

See [architecture](docs/architecture.md), [merge policy](policies/merge-policy.md), [GitHub discovery](docs/github-discovery.md), [staging synthesis](docs/staging-synthesis.md), [materialization](docs/materialization.md), [staging qualification](docs/staging-qualification.md), and [roadmap](docs/roadmap.md).

## Formal model and evidence ledger

See [promotion model](docs/formal-promotion-and-parity.md), [backend evidence matrix](parity/backend-matrix.json), and [CI Watch evidence](evidence/ci-watch/2026-12-07.md). This combined candidate remains unqualified until its own executed receipts are reviewed; the bounded model is not an implementation proof.

## AI implementation handoff (proposed rollout)

This roadmap is a target, not evidence of implemented features. Before coding, read organization and repository AGENTS.md, inspect the current main tree, open PRs and issues, and reconcile this plan with current normative specifications. Reuse existing implementations rather than duplicating them. Mark each milestone PLANNED, PARTIAL, IMPLEMENTED or VERIFIED with links and exact evidence; initial status is unassessed unless stated above.

### Phase 1

- [ ] Define versioned integration manifests, dependency DAG, immutable source/tree IDs and explicit policy inputs.
- [ ] Add positive, negative and regression fixtures; record reproducible commands and exact-head results before advancing.

### Phase 2

- [ ] Implement read-only GitHub discovery, deterministic topological ordering, cycle rejection and dry-run plans.
- [ ] Add positive, negative and regression fixtures; record reproducible commands and exact-head results before advancing.

### Phase 3

- [ ] Implement isolated candidate branches, semantic conflict resolution workflow, dependency-aware PR stacking and stale-head detection.
- [ ] Add positive, negative and regression fixtures; record reproducible commands and exact-head results before advancing.

### Phase 4

- [ ] Build CI receipt ingestion with exact SHA/tree, completed steps, negative controls and NOT_EXECUTED classification; authorized same-org mirror only, no secret or private-source export without approval.
- [ ] Add positive, negative and regression fixtures; record reproducible commands and exact-head results before advancing.

### Phase 5

- [ ] Implement transactional promotion with compare-and-swap, branch protection, rollback plans and idempotent restart; never bypass required checks.
- [ ] Add positive, negative and regression fixtures; record reproducible commands and exact-head results before advancing.

### Phase 6

- [ ] Add cross-backend parity matrices, formal proof receipt gates, audit logs and CLI integration; test crash recovery, concurrent promotion and malicious receipts.
- [ ] Add positive, negative and regression fixtures; record reproducible commands and exact-head results before advancing.

## Delivery and acceptance gates

- Create a scoped draft PR for each work package with dependencies, changes, tests, evidence and blockers. Resolve conflicts semantically; stack dependent changes in order and requalify changed trees.
- Keep canonical semantics in [atto-spec](https://github.com/atto-lang/atto-spec); coordinate [compiler parity](https://github.com/atto-lang/atto-compilers-parity-testing) and [platform conformance](https://github.com/atto-lang/atto-platform-conformance). Track unsupported features explicitly across Java, Rust, LLVM, Forge, .NET, Cranelift, Wasm, JS and Wasmtime where applicable.
- Record exact source/head/tree SHA, toolchain, commands, executed steps, fixture counts, negative controls, artifact digests and receipt URLs. Zero-step/no-runner CI is NOT_EXECUTED. Never infer success from a green empty job. Use an authorized mirror only under source-export policy, without secrets or cross-org checkout.
- Separate unit tests, guest execution, bounded model checking, solver results and machine-checked proofs. Document assumptions and bounds; UNKNOWN is not PASS.
- Preserve actor isolation, cancellation cleanup, deterministic ownership and strict AOT/zero-GC targets where applicable. Reject unsupported paths rather than silently falling back.
- At handoff, update this roadmap with completed phase, remaining tasks, exact PRs/SHAs, reproducible evidence and the next smallest independently testable task. Do not mark a feature complete merely because a PR exists.
