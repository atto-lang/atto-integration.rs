# Formal verification plan and bounded model

## Safety properties

The integration train must preserve these invariants:

- **Exact candidate identity:** the candidate ref, tested SHA, PR head SHA, and promotion SHA must be identical.
- **Create-only publication:** an absent candidate ref may be created; an identical existing ref is idempotent; a different existing ref is never overwritten.
- **Evidence before enqueue:** every required check must have a current PASS receipt with executed successful steps.
- **Review and trunk binding:** approval, target base, and source head must still match the frozen candidate.
- **No bypass:** no promotion path may bypass branch protection or the native merge queue.
- **Merge-group completion:** queue enrollment does not itself merge; the candidate must pass merge-group checks before trunk changes.
- **Audit trail:** exact source heads, base, candidate, run IDs, and resulting merge SHA must remain inspectable.

## Executable bounded model

Run:

```sh
python3 scripts/check-integration-invariants.py
```

The script enumerates all combinations of three required-check outcomes (missing/pass/fail-or-not-executed), five independent promotion guards, and the merge-group result. It also exhaustively checks the candidate-ref create/idempotent/reject transition table and runs one mutation control for each promotion guard. A weakened guard must produce a counterexample.

## TLA+ model

`formal/IntegrationQueue.tla` describes the same state machine. `formal/IntegrationQueue.cfg` configures a finite two-SHA/two-check model for TLC. The checked configuration uses the current invariant names `MainUnchangedUntilQualifiedMerge` and `MainUpdatedOnlyToCandidate`; the initial merge base is pinned to the initial trunk SHA. The TLA+ invariants cover type correctness, no unqualified enqueue, no merge before merge-group PASS, candidate-ref immutability, and trunk unchanged until the exact candidate is merged after qualification. Initial evidence/approval/branch-protection/merge-group states are nondeterministic so TLC explores both passing and failing traces.

## Proof boundary

This is a bounded model of coordinator policy, not a proof of GitHub's API implementation, Actions runner availability, distributed transactions across repositories, or compiler/runtime semantics. Compiler correctness still needs separate per-backend models, SMT/exhaustive proofs, mutation controls, and actual compiled guest execution.
