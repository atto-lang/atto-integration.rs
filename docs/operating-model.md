# Trunk-Based Operating Model

## 1. Daily development

- `main` is the integration trunk and should remain releasable.
- Prefer one logical change per PR; split independent concerns.
- Keep PRs small enough to review and diagnose. Avoid stacking unrelated feature branches.
- Open draft PRs early when work spans multiple days; include scope, design, test plan, evidence, risks, and blockers.
- Update against current `main` frequently. The target is integration within the same working day; 48 hours is the normal upper bound for a contributor branch.
- Use feature flags, branch by abstraction, or backward-compatible interfaces when a feature cannot be completed in one small change.
- Avoid long-running feature branches and permanent shared staging branches.

## 2. Integration queue lifecycle

1. **Discover:** collect open PRs that are reviewed, labelled, and otherwise eligible.
2. **Freeze:** record repository, PR number, base SHA, and head SHA. Do not plan against moving branch names.
3. **Order:** honor explicit dependencies and stack prerequisite changes before dependents.
4. **Build:** construct a disposable candidate from the latest trunk and exact PR heads.
5. **Qualify:** run required per-repository checks and combined integration tests.
6. **Review:** obtain required human approval for behavior-changing or high-risk integration resolutions.
7. **Promote:** verify candidate identity and expected trunk/head SHAs, then use protected merge/queue semantics.
8. **Record:** publish commit SHAs, checks, artifacts, approvals, and any deviations in the evidence ledger.
9. **Clean:** delete temporary candidate refs and worktrees after preserving the ledger.

Do not merge a candidate merely because it is next in queue. Eligibility is not qualification.

## 3. Batching and parallelism

- Default planning batch: 5 candidates.
- Maximum planning batch: 15, subject to small PR size and runtime budgets.
- The planner's batches are dependency-respecting planning groups, not a guarantee that every member can be merged simultaneously.
- Parallelize independent builds; serialize candidates that touch shared semantics, generated files, public interfaces, or the same compiler pipeline.
- Recompute the candidate after every trunk update that changes its merge base.
- Prefer a GitHub merge queue for each individual repository. Use the cross-repository coordinator for ecosystem snapshots and parity gates.

## 4. Feature flags and compatibility

Use feature flags for incomplete behavior, but ensure both enabled and disabled paths are tested. Prefer additive, backward-compatible API evolution. For incompatible changes, use an expand/migrate/contract sequence:

1. Add the compatible new representation or API.
2. Migrate callers and stored data.
3. Verify old and new paths.
4. Remove the old path in a separately qualified change.

A flag must not conceal broken compilation, unsafe memory behavior, or a failed required test.

## 5. Conflict policy

A Git conflict is a task to resolve, not a reason to abandon a PR. Resolve conflicts at the semantic level, preserving intended behavior from both sides where possible.

For every nontrivial resolution:
- identify the overlapping behavior and invariants;
- choose or design the combined semantics;
- add a regression test that would fail under either incorrect resolution;
- rerun relevant backend and cross-backend checks;
- record the resolution commit and evidence.

Never resolve a conflict by blindly taking `ours` or `theirs` for a whole file.

## 6. Promotion and rollback

Promotion should be a guarded operation against an expected trunk SHA and expected PR head SHA. Use branch protection and native merge queue wherever possible. If the expected SHA no longer matches, stop, rebuild, and qualify again.

Rollback is a new forward change or a revert commit, not force-pushing shared history. Record which promoted candidate is being reverted and why.
