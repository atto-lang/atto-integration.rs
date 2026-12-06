# AttoLang Integration Train

A Rust-based integration coordinator for collecting, ordering, qualifying, and preparing reproducible staging candidates across the AttoLang compiler ecosystem.

## Current capabilities

- Candidate validation and deterministic dependency ordering.
- Conservative path-overlap batching.
- Exact-head qualification evidence types and fail-closed promotion checks.
- Read-only GitHub PR discovery with changed paths, typed cross-repository stack references, review approvals, workflow runs, jobs, and executed-step counts.
- Dry-run staging manifest synthesis with SHA-256 identity, exact base/head SHAs, required workflow policy, review thresholds, dependency closure, and per-repository batches capped at 15.

## Safety boundary

The current system does **not** create staging refs, synthesize merge commits, merge pull requests, or promote `main`. The staging planner emits an immutable recipe only. GitHub discovery performs read-only GET requests.

See [architecture](docs/architecture.md), [merge policy](policies/merge-policy.md), [GitHub discovery](docs/github-discovery.md), [staging synthesis](docs/staging-synthesis.md), and [roadmap](docs/roadmap.md).
