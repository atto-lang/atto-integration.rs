# Dry-run staging synthesis

Run `cargo run -p staging-synthesizer -- discovery/snapshot.json staging/policy.json staging/manifest.json`.

The planner consumes schema-version-1 discovery snapshots. It refuses partial/truncated repository inventories. Each candidate must be open, non-draft, explicitly mergeable, based on a full SHA, approved by the configured number of distinct reviewers, and have every configured required workflow at its exact head SHA. A qualifying run must be completed-successful, contain jobs, and every returned job must be completed-successful with at least one executed step. A run summary without jobs/steps is never enough.

Dependencies use typed owner/repository/PR identities (for example `atto-lang/atto-source.llvm#1875`). Missing or ineligible prerequisites block dependents. Cycles stop planning. Candidates are topologically ordered and batched only within one repository and identical base SHA; path overlap and dependency edges split batches. Batch size is capped at 15.

Output contains an immutable source manifest (base/head SHAs, paths, dependencies, approvals, required workflow names) plus SHA-256 digest. It is a dry-run recipe only. No Git tree/commit/ref is synthesized and no PR is changed. A later execution layer must materialize candidate trees, preserve source commits/provenance, qualify the exact staging SHA, and use expected-SHA compare-and-swap with explicit approval.

The checked-in required-workflow names and approval counts are starter defaults. Align them with repository rulesets/branch protection before operational use; do not infer policy from generic workflow names.
