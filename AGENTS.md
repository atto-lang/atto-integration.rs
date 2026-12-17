# AttoLang integration agent instructions

This repository coordinates the compiler ecosystem. These instructions supplement, never override, the organization-wide [AGENTS.md](https://github.com/atto-lang/.github/blob/main/AGENTS.md), its private-CI incident hold, branch protections, CODEOWNERS, review clocks and required checks.

## Execution batch
- Resume the conversation's concrete implementation priorities. Inspect active draft and ready PRs, exact heads and overlapping paths/contracts before writing new code.
- Aim for 5–10 qualified merges, up to 15 where compatible. Count only successful merge responses from this batch; never treat historical merges as new work.
- Resolve conflicts semantically against the actual latest base; preserve unique changes and tests. Stack newer compatible work on older work; qualify the combined candidate. Use expected-SHA leases and stop on unexpected ref movement.
- Keep unfinished implementation on a draft PR with scope, dependencies, executed evidence and blockers. Reconcile existing integration PRs before introducing another validator.
- No quota overrides independent review, authenticated attestations, required checks or source security.

## CI receipt and recovery
For every candidate record repository, PRs, source/base commit and tree IDs, candidate commit/tree, carrier identity (if any), run ID/attempt, job IDs, completed material build/test step IDs and conclusions, artifact digest, scope and negative controls. Distinguish NOT_EXECUTED, EXECUTED_FAIL, EXECUTED_PASS, PENDING, and UNKNOWN. A green setup-only or skipped test is not material execution. Missing or truncated job inventories fail closed.

For no runner/zero steps or unavailable CI budget, follow the canonical organization recovery runbook. Verify destination-specific source-sharing authorization, repository visibility, access, incident-hold clearance and carrier capacity before any transfer. Do not export private source based on repository access or an available minutes budget alone. No copied tokens, secrets, cross-org source checkout or unapproved carrier. If approved, copy the exact authorized tree into a temporary local carrier branch, verify paths, modes and blob IDs before build and run only the carrier's local checkout. Record carrier SHA/tree and any workflow-only overlay separately. Do not normalize or modify source in the carrier and call it exact source. A repaired or rebased candidate requires fresh qualification. Never use a mirror to override an actual executed test failure.

## Parity and formal verification
Track Java, Rust, LLVM, .NET, Cranelift, Wasm, JS, Forge, and Wasmtime independently for full AOT, zero-GC-capable profiles, ownership/borrowing, actor isolation, suspension, flattened storage and deterministic cleanup. Use a shared versioned guest corpus with positive and rejection cases; do not infer a pass from another backend, source presence, host tests or unsupported syntax rejection alone.
Label proof evidence as abstract model, implementation-level invariant/refinement, or compiled guest execution; record bounds, assumptions, tool/version, solver result, mutant controls, and exact subject. Keep counterexamples and unknown results visible. A proof or local qualification never authorizes remote ref promotion.

## Batch handoff
Report PRs created, updated and merged (links and exact heads), conflict decisions, implementation changes, executed tests and negative controls, formal results and scope, exact-head CI, actual backend parity deltas, blockers, and ten next actions. Do not claim unexecuted work. Re-read repository rules and live refs immediately before a merge.
