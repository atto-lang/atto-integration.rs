# Local staging materialization

Run:
```sh
cargo run -p staging-materializer -- /path/to/atto-source.rs staging/manifest.json 0
```

The local-only tool checks manifest digest/schema, batch size, repository/base/head identities, duplicate PRs, path overlap and typed dependency ordering. It requires a clean checkout, matching GitHub origin, and HEAD equal to the recorded base.

It fetches exact PR heads into local-only refs and verifies the fetched SHAs. Each PR head must share a common Git merge base with the base; stale-base PRs can be three-way merged. It creates a detached worktree, processes batches cumulatively for one repository, and uses Git's no-fast-forward merge engine. The implementation detects a real `--no-commit` merge using `MERGE_HEAD` (HEAD intentionally does not move before the explicit commit), and treats an up-to-date/no-op merge separately. PR titles are normalized to one line before being embedded in provenance metadata. A no-op/up-to-date PR does not create a synthetic merge commit.

Conflicts abort immediately. Repository-local hooks are disabled; external configured merge drivers, clean/smudge/process filters, credential helpers, SSH command overrides, askpass helpers, fsmonitor commands, and worktree overrides are rejected. The tool also verifies that the supplied directory is the actual non-bare checkout root and that the origin is a canonical GitHub.com HTTPS/SSH URL. For private repositories, use a trusted SSH-agent-backed GitHub SSH origin; credential-helper execution is intentionally disabled. Successful merge commits carry source repository/PR/head/manifest trailers. The final result is a local-only namespaced candidate ref created with an expected-absent update-ref lease.

No push or remote staging update is performed. Run the complete qualification matrix against the exact candidate commit SHA. Local materialization is not a qualification receipt.

## Explicit reviewed-content resolution adapter v1

The materializer accepts an optional fourth argument, a local JSON plan. This is explicit operator-supplied content, NOT proof of independent review or authority to merge. The operator must arrange independent semantic review of the exact replacement blobs. A plan targets one conflicted candidate in the cumulative batch. The file contains `manifest_sha256`, `repository`, `pull_request`, `prior_tree`, `incoming_head`, and `files`. Every file entry has `path`, `mode`, `base`, `ours`, `theirs`, and `resolved`. The last four are full Git blob object IDs. The replacement blob must already exist in the trusted local object store (e.g., after reviewing a file, `git hash-object -w -- <file>`). Never use unreviewed generated content. The prior tree is the actual cumulative pre-merge tree, not necessarily the original branch base. Use the manifest's exact digest and immutable incoming commit.

The adapter requires a real in-progress two-parent merge and complete conflict roster, validates all three stage objects and a matching regular-file mode for each path before updating the index, then installs only those exact replacement blobs. A plan supplied for a clean merge, stale stage, unrelated candidate, missing object, unsupported conflict shape, or incomplete roster fails closed. No automatic ours/theirs fallback. Delete/modify, add/add, mode-changing and other shapes lacking three same-mode regular-file stages remain unsupported. Rename semantics need additional explicit classification. The commit records the adapter version and each conflict path hash with original and replacement blob IDs. The resulting combined candidate still needs exact-tree qualification and independent policy review. This adapter does not authenticate the operator plan, prove semantic equivalence, isolate arbitrary Git filters, or make a remote merge. The local checkout remains a trusted execution boundary.

Synthetic Git tests exercise a real content merge, retained unrelated addition, exact merge parents and clean worktree, plus delete/modify rejection and abort. The independent bounded admission model is abstract; native Rust workspace execution is pending.

### Reviewed-content adapter v2 (modify/delete)

V2 extends v1 to same-path, same-mode regular-file modify/delete conflicts. The base blob is mandatory; `ours` and `theirs` must be explicitly provided as a full blob ID or JSON null. Exactly one may be null for modify/delete. `resolved` must explicitly be a full existing blob ID to retain content, or null to delete in the modify/delete case. Missing fields fail deserialization; null is not inferred. All three source-tree entries must agree with the actual index stages, using a unique merge base and literal tree paths. This rejects unsupported relocated rename shapes, directory/file overlap, and mode changes. All decisions are validated before updates, and the complete post-resolution index must equal the expected index (including every nonconflicting entry). V1 string-valued content plans remain readable. V2 records absent blobs with '-' in merge trailers. No automatic semantic choice or authenticated review is implied. Native Rust qualification and real historical PR reconciliation remain pending.
