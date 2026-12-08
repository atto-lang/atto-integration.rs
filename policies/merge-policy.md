# Integration and promotion policy

## Non-negotiable invariants

1. Identity includes repository, PR number, base SHA, and full head SHA.
2. A candidate manifest is immutable; a changed head creates a new candidate.
3. Missing dependencies and dependency cycles block planning.
4. Overlapping file paths are separated conservatively. Disjoint paths are not proof of semantic compatibility.
5. AST, type-system, ownership/lifetime, runtime ABI, public API, and generated-code conflicts require domain checks; uncertain semantic resolutions require human approval.
6. Required checks execute against the exact candidate SHA.
7. Zero jobs, zero steps, skipped workflows, unavailable runners, and exhausted minutes are NOT_EXECUTED, never PASS.
8. Negative controls and failure-path tests are first-class evidence.
9. Missing, stale, failed, or NOT_EXECUTED evidence blocks promotion.
10. Preserve source PRs, input SHAs, integration recipe, resulting staging SHA, and receipts.

## Sequence

Collect -> validate -> dependency analysis -> plan -> synthesize isolated staging candidate -> qualify -> review evidence -> promote.

This scaffold does not yet call GitHub APIs, create merge commits, update staging refs, or promote main. Those operations must be introduced behind dry-run-by-default interfaces and compare-and-swap ref updates.

## CI fallback

A test-org mirror is acceptable only if it contains the exact source Git tree and records both source and mirror identities plus a tree-equivalence proof. Mirror evidence is supplemental; never describe it as CI executed inside the source repository.
