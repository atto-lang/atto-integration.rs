# Local materializer safety rules

- Require a clean local checkout, matching GitHub origin, and exact base checkout SHA.
- Verify schema and SHA-256 digest before any Git operation.
- Reject cross-repository batches, different bases, duplicate PRs, overlapping paths, and invalid dependency order.
- Fetch exact PR heads into isolated local refs and compare full SHAs.
- Require a valid common merge base; stale branches are allowed for three-way merging.
- Run in a detached temporary worktree; never operate on the user's checked-out branch.
- Disable repository hooks and reject external merge drivers and checkout filters.
- Detect successful staged merges by MERGE_HEAD, not HEAD movement.
- Abort conflicts; do not synthesize conflict resolutions.
- Add source PR/head and manifest digest trailers.
- Create only local candidate refs with expected-absent compare-and-swap.
- Never push or update remote staging/main from this tool.
