# AttoLang Integration Train

A Rust-based coordinator for trunk-based development, exact-SHA integration candidates, cross-backend parity tracking, and guarded promotion.

## Policy
- Each source repository keeps `main` as its canonical trunk.
- Contributor branches are short-lived; staging refs are disposable.
- PRs are frozen by exact repository, PR number, base SHA, and head SHA.
- Planned batches are capped at 15 and are not merge authorization.
- A CI status without executed steps is `NOT_EXECUTED`, never PASS.
- Promotion requires every named exact-candidate check to pass, current approvals, exact source heads/base, and repository branch protection or native merge queue.
- Candidate refs are create-only; existing refs are never moved.
- Cross-repository release snapshots are vectors of exact promoted SHAs, not an atomic multi-repo merge.

## Commands
```sh
cargo run -- validate examples/candidate.json
cargo run -- plan examples/candidate.json --batch-size 5
cargo test --all-targets
python3 scripts/check-integration-invariants.py
python3 scripts/check-parity-matrix.py
```

GitHub discovery/evidence/queue commands are also available; see [GitHub adapter](docs/github-adapter.md).

## Current parity baseline
The matrix in `config/parity-contracts.json` names nine backends and nine required semantic contracts. All cells begin as `NOT_QUALIFIED`. A backend is not marked qualified merely because its repository exists or its host tests pass. Promotion requires an exact candidate SHA and executed receipts.

## Formal methods
- `formal/IntegrationQueue.tla` specifies create-only candidate publication, qualified enqueue, no bypass, exact-head/base checks, and merge-group completion.
- `scripts/check-integration-invariants.py` exhaustively enumerates a bounded state space and mutation controls.
- These models prove properties of the modeled abstraction only; they do not prove GitHub, Actions runners, cross-repository atomicity, or compiler semantics.

See `docs/operating-model.md`, `docs/evidence-contract.md`, `docs/parity-contracts.md`, and `docs/formal-verification.md`.
