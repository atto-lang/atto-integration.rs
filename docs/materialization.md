# Local staging materialization

Run:

```sh
cargo run -p staging-materializer -- \
  /path/to/atto-source.rs \
  staging/manifest.json \
  0
```

The command is local-only. It requires a clean checkout whose origin matches the batch repository and whose HEAD is exactly the manifest base SHA. It verifies the manifest SHA-256, candidate repository/base/head identities, batch size, changed-path disjointness, and dependency order.

It fetches each PR head into a namespaced local ref from `refs/pull/N/head`, compares the fetched full SHA to the manifest, and verifies that each PR head shares a valid Git merge base with the recorded base. A PR need not contain the latest base commit: stale-base branches are handled through a normal three-way merge. It then creates a disposable detached worktree and merges candidates in manifest order using Git's no-fast-forward merge engine. Merge conflicts abort immediately and report unmerged paths; no automatic semantic conflict resolution is attempted.

Successful merge commits include trailers recording source repository, PR, exact source head, and manifest digest. A local candidate ref is created under `refs/atto-integration/candidates/<manifest-digest>/batch-N` using an expected-absent ref lease. The receipt records the candidate commit/tree SHA, source PR heads and local-only status. The temporary worktree is removed.

This does not push, update remote staging/main, or re-run CI. Run the integrated qualification matrix against the exact candidate commit SHA. A materialized candidate is not qualified merely because Git created it.
