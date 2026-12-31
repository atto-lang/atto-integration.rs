# Adapter and Candidate Builder Contract

## Adapter boundaries

The core crate defines ports in `src/adapters.rs`. Concrete GitHub adapters should be separate modules or crates so HTTP, credentials, pagination, and retry policy do not leak into planning logic.

- `PullRequestSource`: enumerate and refresh PR snapshots. Always return immutable base/head commit SHAs alongside PR metadata.
- `CandidateBuilder`: build a disposable candidate from a repository, frozen base SHA, and ordered exact PR heads.
- `CheckCollector`: collect checks and their actual executed steps, not just aggregate status.
- `EvidenceStore`: append receipts and evaluate promotion policy.
- `TrunkPromoter`: compare-and-swap promotion against the expected trunk SHA and return the resulting commit SHA.

The adapters intentionally do not provide a generic `merge_now` shortcut. A caller must construct a candidate, collect evidence, evaluate the gate, refresh source PRs and trunk, then promote with an expected-SHA lease.

## Local candidate builder

`scripts/build-candidate.sh` is the first reference implementation. It consumes a local clone that already contains the supplied commit objects, creates a detached Git worktree at the exact base SHA, and merges the supplied exact commit SHAs in order.

It does not push refs, update contributor branches, or touch the local clone's checked-out branch. On conflict it exits nonzero and discards the temporary worktree. On success it prints the candidate SHA. The caller must retain the source base/head tuple and must still run CI against that resulting candidate SHA.

Example:

```sh
scripts/build-candidate.sh ../atto-source.rs \
  <40-char-main-sha> <40-char-pr-head-sha> <40-char-next-pr-head-sha>
```

The script does not fetch remote refs or resolve conflicts automatically. Fetching and authentication stay with the calling environment. Resolve conflicts semantically in an explicit PR or integration-fix commit, then rebuild.

## Evidence ledger

`EvidenceLedger` stores newline-delimited JSON receipts. Each append validates its identity and outcome; reading validates every record. The ledger is append-only by API: corrections are new receipts, not silent edits to old evidence.

A `PASS` receipt with zero executed steps is rejected. `NOT_EXECUTED` requires zero executed steps. The promotion gate only accepts receipts for the exact candidate SHA and all expected check names. A stale result, failure, or not-executed result blocks promotion.

The first implementation is a local JSONL store. A later durable service can implement `EvidenceStore` using SQLite/PostgreSQL or object storage while preserving the same contract.
