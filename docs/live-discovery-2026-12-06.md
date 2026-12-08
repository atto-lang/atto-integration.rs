# Live compiler PR discovery — 2026-12-06

A read-only connector inspection selected the most recently updated representative open PR from each configured backend. This is a point-in-time inventory, not a complete list of open PRs and not a merge recommendation.

| Repository | PR | Draft | Exact head SHA | Workflow-run observation |
|---|---:|---|---|---|
| atto-source.java | [#3339](https://github.com/atto-lang/atto-source.java/pull/3339) | Yes | `077fd21aab3b4f47c3a002718057ea4a79b62a4a` | Many queued; two completed failures |
| atto-source.rs | [#1620](https://github.com/atto-lang/atto-source.rs/pull/1620) | Yes | `4253612d0be4d6bfcf2fd79ad91299b8399c0e8a` | Queued/pending |
| atto-source.llvm | [#1876](https://github.com/atto-lang/atto-source.llvm/pull/1876) | Yes | `12602fd6e082907e611619ab47a90fe045d046d2` | Many queued; some completed failures |
| atto-source.wasm | [#133](https://github.com/atto-lang/atto-source.wasm/pull/133) | No | `0f49be29ecb65e7260130fd7fd9e3511d0515b84` | Five completed failures |
| atto-source.net | [#132](https://github.com/atto-lang/atto-source.net/pull/132) | No | `d06ccc9d2c9510701cf80741e6cee04ae7efad04` | No associated pull_request runs returned |
| atto-source.cranelift | [#603](https://github.com/atto-lang/atto-source.cranelift/pull/603) | Yes | `9204622b86d8b2bd1b2e1907009ae1474e42b62e` | Eleven completed successes |
| atto-source.forge | [#951](https://github.com/atto-lang/atto-source.forge/pull/951) | Yes | `0f0d067acd40feba6a591429fe8176e5275b8880` | Queued |
| atto-source.js | [#896](https://github.com/atto-lang/atto-source.js/pull/896) | Yes | `6e140b502ce41ff7bee1fbf630714e7111ec1529` | Three completed successes; others queued |
| atto-source.wasmtime | [#69](https://github.com/atto-lang/atto-source.wasmtime/pull/69) | Yes | `4fb0d5279507aeb2ab8931107ed4d6c31c549de6` | One completed failure |

## Interpretation

- GitHub's mergeable flag is only a textual/mergeability hint; it is not a qualification result.
- Draft state, explicit prerequisites, and documented blockers must be preserved.
- Queued workflows are in progress, not passed.
- A workflow run with no associated jobs or zero executed steps must be classified NOT_EXECUTED.
- Several PRs explicitly distinguish abstract model evidence from concrete backend/runtime qualification.
- No PR was merged or modified during this discovery pass.

The machine-readable client in `github-discovery` supersedes this selected sample for future inventories.
