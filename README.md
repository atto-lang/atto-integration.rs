# AttoLang Integration Train

A Rust-based integration coordinator for safely collecting, ordering, qualifying, and promoting changes across the AttoLang compiler ecosystem.

**Development model:** trunk-based development with short-lived contributor branches, small pull requests, speculative integration candidates, exact-head CI evidence, and guarded promotion to each repository's canonical `main`.

This repository coordinates integration; it does not replace Git, GitHub pull requests, repository-local CI, or each compiler's own test suite.

## The operating rule

> Integrate small changes continuously. Validate the combined state before promotion. Keep the trunk releasable.

- `main` is the only long-lived development trunk in each source repository.
- Contributor branches are short-lived (target: same day; normally no more than 48 hours).
- Pull requests should be small, reviewable, and continuously rebased/updated against current `main`.
- Staging refs are disposable integration candidates, not alternative development branches.
- A candidate is identified by immutable repository + PR + head SHA tuples.
- A zero-step, no-runner, skipped, cancelled, or absent CI run is **NOT_EXECUTED**, never a pass.
- Promotion is allowed only for the exact candidate SHA whose required checks and evidence have completed successfully.

## What lives here

| Path | Purpose |
| --- | --- |
| `src/` | Manifest validation and deterministic dependency ordering |
| `schemas/` | Machine-readable candidate manifest contract |
| `config/` | Backend matrix and default integration policy |
| `docs/architecture.md` | Cross-repository coordinator design |
| `docs/operating-model.md` | Trunk-based development and integration-queue procedure |
| `docs/evidence-contract.md` | Exact-SHA CI, test, and formal-methods evidence rules |
| `docs/rollout.md` | Incremental adoption plan |
| `.github/workflows/ci.yml` | Coordinator crate checks |

## Quick start

The coordinator accepts a JSON manifest describing a proposed integration batch:

```sh
cargo run -- validate examples/candidate.json
cargo run -- plan examples/candidate.json --batch-size 5
cargo test --all-targets
```

The initial executable focuses on deterministic manifest validation and planning. GitHub queue orchestration, remote ref creation, check collection, and promotion are deliberately separate adapters: they must enforce the evidence contract rather than silently turning an unavailable CI service into a successful result.

## Supported backend family

The initial policy matrix covers `java`, `rs`, `llvm`, `forge`, `wasm`, `net`, `cranelift`, `js`, and `wasmtime`. The matrix is configuration, not a claim that every backend is currently qualified or at parity.

See [the architecture](docs/architecture.md), [operating model](docs/operating-model.md), and [evidence contract](docs/evidence-contract.md).
