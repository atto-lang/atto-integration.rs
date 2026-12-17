# Local staging materialization

Run:
```sh
cargo run -p staging-materializer -- /path/to/atto-source.rs staging/manifest.json 0
```

The local-only tool checks manifest digest/schema, batch size, repository/base/head identities, duplicate PRs, path overlap and typed dependency ordering. It requires a clean checkout, matching GitHub origin, and HEAD equal to the recorded base.

It fetches exact PR heads into local-only refs and verifies the fetched SHAs. Each PR head must share a common Git merge base with the base; stale-base PRs can be three-way merged. It creates a detached worktree, processes batches cumulatively for one repository, and uses Git's no-fast-forward merge engine. The implementation detects a real `--no-commit` merge using `MERGE_HEAD` (HEAD intentionally does not move before the explicit commit), and treats an up-to-date/no-op merge separately. PR titles are normalized to one line before being embedded in provenance metadata. A no-op/up-to-date PR does not create a synthetic merge commit.

Conflicts abort immediately. Repository-local hooks are disabled; external configured merge drivers, clean/smudge/process filters, credential helpers, SSH command overrides, askpass helpers, fsmonitor commands, and worktree overrides are rejected. The tool also verifies that the supplied directory is the actual non-bare checkout root and that the origin is a canonical GitHub.com HTTPS/SSH URL. For private repositories, use a trusted SSH-agent-backed GitHub SSH origin; credential-helper execution is intentionally disabled. Successful merge commits carry source repository/PR/head/manifest trailers. The final result is a local-only namespaced candidate ref created with an expected-absent update-ref lease.

No push or remote staging update is performed. Run the complete qualification matrix against the exact candidate commit SHA. Local materialization is not a qualification receipt.
