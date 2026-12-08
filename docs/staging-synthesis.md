# Dry-run staging synthesis

Run `cargo run -p staging-synthesizer -- discovery/snapshot.json staging/policy.json staging/manifest.json`.

The planner consumes schema-version-1 discovery snapshots and refuses partial/truncated inventories. Each candidate must be open, non-draft, explicitly mergeable, based on full SHAs, approved by the configured number of distinct latest reviewers, and pass every configured required workflow at its exact head SHA. Workflow display names are case-sensitive and must be copied from actual repository Actions/ruleset evidence; check-run names and workflow names are not interchangeable.

**The checked-in policy intentionally has empty required-workflow arrays.** This means all candidates remain blocked until an operator populates the exact required workflow names for each repository after reviewing branch protection/rulesets and actual workflow runs. The service must not guess that a generic workflow called `ci` exists or is required.

A qualifying run must be completed-successful, contain jobs, and every returned job must be completed-successful with at least one executed step. A run summary without jobs/steps is never enough.

Dependencies use typed owner/repository/PR identities (for example `atto-lang/atto-source.llvm#1875`). Missing or ineligible prerequisites block dependents. Cycles stop planning. Candidates are topologically ordered and batched only within one repository and identical base SHA; path overlap and dependency edges split batches. Batch size is capped at 15.

Output contains an immutable source manifest (base/head SHAs, paths, dependencies, approvals, required workflow names) plus SHA-256 digest. It is a dry-run recipe only. No Git tree/commit/ref is synthesized and no PR is changed. A later execution layer must materialize candidate trees, preserve source commits/provenance, qualify the exact staging SHA, and use expected-SHA compare-and-swap with explicit approval.
