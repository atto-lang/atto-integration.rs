# Rollout Plan

## Phase 1 — Establish the contract

- Adopt `main` as the only long-lived development trunk in each compiler repository.
- Add contributor guidance for small PRs and short-lived branches.
- Configure required CI, branch protection, CODEOWNERS, and native merge queue where supported.
- Standardize exact-head evidence and the `NOT_EXECUTED` classification.

## Phase 2 — Pilot one backend

- Pilot with one repository (initially `atto-source.rs`) and a small set of independent PRs.
- Capture immutable manifests and build disposable combined candidates.
- Run formatting, lint, unit/integration, negative, and backend-specific tests.
- Compare candidate results with native PR checks and inspect false positives/false negatives.

## Phase 3 — Expand the backend matrix

Extend to `java`, `llvm`, `forge`, `wasm`, `net`, `cranelift`, `js`, and `wasmtime`. Add cross-backend conformance tests and a pinned ecosystem snapshot manifest.

Do not claim parity merely because a backend has been added to configuration. Parity requires the same semantic test corpus and comparable evidence on each backend.

## Phase 4 — Add remote adapters

Implement narrow adapters for:
- PR discovery and metadata capture;
- temporary branch/worktree construction;
- workflow/check collection and step inspection;
- evidence-ledger persistence;
- guarded promotion and cleanup.

Use least-privilege tokens. Never put source-org secrets into a test-org mirror.

## Phase 5 — Measure and improve

Track:
- PR open-to-merge lead time;
- time spent waiting for review and CI;
- candidate rebuild rate;
- merge conflict and semantic conflict rate;
- change failure and revert rate;
- percentage of required checks with exact-head receipts;
- backend conformance coverage;
- stale and `NOT_EXECUTED` evidence counts.

Optimize for safe lead time and confidence, not raw merge count. A batch of 5–15 is a queue-planning target, not a reason to bypass review or evidence.
