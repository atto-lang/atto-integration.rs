# Architecture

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
