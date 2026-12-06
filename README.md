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

The CLI also supports read-only GitHub PR discovery, exact-SHA Actions job/step evidence collection, SQLite persistence, promotion-gate evaluation, and explicit promotion PR operations. Remote writes are separate commands; merging requires the evidence gate and an additional `--execute` flag.

Set `GITHUB_TOKEN` (or `GH_TOKEN`) with least-privilege repository access:

```sh
atto-integration github-discover --repos atto-lang/atto-source.rs,atto-lang/atto-source.java --out queue.json
atto-integration github-evidence --repo atto-lang/atto-source.rs --sha <candidate-sha>
atto-integration gate --repo atto-lang/atto-source.rs --sha <candidate-sha> --checks 'CI/Rust checks'
# Build candidate from exact source commit SHAs in an isolated worktree.
scripts/build-candidate.sh ../atto-source.rs <base-sha> <pr-head-sha>
# Publish a locally built candidate commit using a create-only lease; existing refs are never overwritten.
scripts/publish-candidate-ref.sh ../atto-source.rs origin integration/candidate-123 <candidate-sha> <base-sha>
# Open a promotion PR from that ref, after independent candidate qualification.
atto-integration open-promotion --repo atto-lang/atto-source.rs --candidate-ref integration/candidate-123 --sha <candidate-sha> --base main --checks 'CI/Rust checks' --db .atto-integration/evidence.sqlite --title 'Promote qualified candidate' --body-file promotion.md
# Dry run, then explicitly enqueue the exact tested head into GitHub's merge queue.
atto-integration enqueue --repo atto-lang/atto-source.rs --pr 123 --sha <candidate-sha> --checks 'CI/Rust checks'
atto-integration enqueue --repo atto-lang/atto-source.rs --pr 123 --sha <candidate-sha> --checks 'CI/Rust checks' --execute
# Query the asynchronous enqueue request using the returned request UUID.
atto-integration merge-result --repo atto-lang/atto-source.rs --pr 123 --request-id <uuid>
# The async result "enqueued" is final; query the PR for eventual merge status.
atto-integration pr-status --repo atto-lang/atto-source.rs --pr 123
# Direct merge is a separate, guarded fallback where no merge queue is configured.
```

The evidence database defaults to `.atto-integration/evidence.sqlite`. A missing workflow run or in-progress job leaves the required gate unsatisfied. The publish script only creates a new `integration/candidate-*` branch, verifies the remote ref SHA, and refuses to overwrite an existing candidate ref. The `enqueue` command submits an asynchronous GitHub merge-queue request; `enqueued` is not `merged`. A planned batch and a locally built candidate are not promotion authorization; native merge-group checks, protected-branch rules, and review remain required.

## Supported backend family

The initial policy matrix covers `java`, `rs`, `llvm`, `forge`, `wasm`, `net`, `cranelift`, `js`, and `wasmtime`. The matrix is configuration, not a claim that every backend is currently qualified or at parity.

See [the architecture](docs/architecture.md), [operating model](docs/operating-model.md), and [evidence contract](docs/evidence-contract.md).
