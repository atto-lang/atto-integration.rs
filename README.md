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
