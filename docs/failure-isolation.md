# Dependency-aware failure isolation

The stack planner now exposes an advisory retry plan: exclude explicitly confirmed individual failures and their transitive dependents, then batch the remaining dependency-closed inventory in deterministic order, with at most 15 candidates per batch.

A failed combined candidate does not identify a failing member. An unexecuted, cancelled or runner-blocked job is not a semantic failure. The caller must first obtain authenticated individual evidence bound to the pinned manifest/head/tree. This API does not authenticate receipts, partition interaction failures, publish branches or authorize promotion. Every retry batch must be materialized and qualified again.

## Reproduce
- cargo test -p stack-planner
- cargo fmt --all -- --check
- node formal/FailureIsolation.mjs

The standalone model enumerates all 1,024 DAGs over five topologically numbered nodes and 32 failure subsets. The independent Floyd-Warshall reachability oracle checks exact blocked-set equality (safety and no unnecessary quarantine). Direct-only and ignore-failure mutations must be detected. This model is separate from the Rust implementation and is not implementation CI.
