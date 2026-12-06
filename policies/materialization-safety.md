# Local materializer safety rules

- Require a clean local repository checkout.
- Require origin URL to match the manifest repository.
- Require HEAD to equal the exact common base SHA.
- Require a valid manifest digest and schema.
- Reject cross-repository batches, differing bases, duplicate PRs, overlapping paths, invalid head SHAs, and invalid dependency order.
- Fetch exact PR refs into private local namespaces and verify they equal the recorded manifest SHAs.
- Require each PR head to share a valid merge base with the recorded base; stale-base branches are handled by Git's three-way merge.
- Use an isolated detached worktree.
- Abort on any textual merge conflict; never auto-resolve.
- Include source PR/head and manifest digest trailers in integration commits.
- Create local candidate refs only with expected-absent compare-and-swap.
- Never push or update remote staging/main from this tool.
