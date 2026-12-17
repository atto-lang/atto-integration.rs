# Local materializer safety rules

- Audit local executable Git settings before any checkout inspection.
- Require a clean, non-bare checkout at its actual repository root.
- Require a canonical GitHub.com HTTPS or SSH origin matching the manifest repository.
- Verify schema and SHA-256 digest before fetching source refs.
- Reject cross-repository batches, different bases, duplicate PRs, overlapping paths, invalid SHAs, and invalid dependency order.
- Fetch exact PR heads into isolated local refs and compare full SHAs.
- Require a valid common merge base; stale branches are allowed for three-way merging.
- Disable Git hooks on every Git invocation.
- Reject local external merge drivers, checkout filters, credential helpers, custom SSH/askpass commands, fsmonitor commands, and worktree overrides.
- Use a detached temporary worktree; never modify the user's checked-out branch.
- Detect a staged merge through MERGE_HEAD, not HEAD movement; treat no-op merges separately.
- Abort conflicts and remove temporary worktrees; never synthesize conflict resolutions.
- Normalize PR titles and add source PR/head and manifest digest trailers.
- Create only local candidate refs with expected-absent compare-and-swap.
- Never push or update remote staging/main from this tool.
- Run full qualification against the exact resulting candidate SHA before considering remote promotion.
