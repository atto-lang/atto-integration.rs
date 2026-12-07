# Evidence Contract

## 1. Required identity

Every evidence receipt must bind to:
- repository full name;
- source PR number (when applicable);
- source PR head SHA;
- target branch and exact base SHA;
- generated candidate commit SHA;
- workflow/run/job identity;
- toolchain and test-suite version;
- outcome and timestamp.

A branch name, PR number, latest workflow status, or green badge without exact SHA linkage is insufficient.

## 2. Outcome vocabulary

| Outcome | Meaning | Promotion eligible? |
| --- | --- | --- |
| `PASS` | Required check executed successfully for exact candidate SHA | Yes, subject to all other gates |
| `FAIL` | Required check executed and failed | No |
| `NOT_EXECUTED` | No valid execution receipt (zero steps, no runner, skipped, cancelled, unavailable minutes, missing workflow, or absent exact-head run) | No |
| `STALE` | Result refers to an old head, base, candidate, or incompatible toolchain | No |
| `WAIVED` | Explicitly authorized, documented exception with owner, reason, scope, expiry, and compensating controls | Currently blocked; no waiver can open the gate |

Never normalize `NOT_EXECUTED`, `STALE`, or an empty job list to pass. The legacy `--allow-waivers` CLI switch is rejected; structured waiver authorization is not implemented and no unsigned waiver can satisfy a gate.

## 3. Minimum qualification

- Formatting, lint, unit tests, integration tests, and relevant compiler/backend suites.
- Negative tests and adversarial controls for changed safety or security boundaries.
- Exact-head confirmation before and after test execution.
- Artifact retention sufficient to reproduce or inspect the result.
- Cross-backend conformance tests for language semantics or shared runtime behavior.
- Performance and allocation regressions where the change affects hot paths.
- Formal proof, SMT, model checking, or exhaustive testing where the invariant and tractable state space justify it.

Formal verification evidence must state the property, assumptions, model/tool version, explored state space, solver result, and counterexample handling. A solver's `unknown`, timeout, or missing proof is not a proof of correctness.

## 4. Isolated mirror CI

When source-org Actions are unavailable or a private source repository cannot be checked out by a test-org token:

1. Create a temporary test-org repository branch.
2. Mirror the source candidate's Git tree, not its credentials.
3. Verify source tree SHA equals mirrored tree SHA.
4. Run tests entirely within the test organization using its own `GITHUB_TOKEN`.
5. Do not use cross-org checkout, copied secrets, or source credentials.
6. Record source repository, source commit/tree SHA, mirror repository/ref, mirror commit/tree SHA, workflow run, and executed job steps.

A run with no steps or no runner remains `NOT_EXECUTED`. A mirror can provide useful portable test evidence, but policy must distinguish it from native source-repository branch protection and exact-head checks.

## 5. Promotion gate

Promotion requires:
- candidate still references the expected source PR head(s);
- target trunk still matches the candidate's recorded base or the candidate has been rebuilt on the new base;
- every required check has a valid `PASS` receipt;
- no unresolved blocking review or required approval;
- required cross-backend compatibility checks pass;
- no unexpired blocker or unapproved waiver.

The promotion record must include the resulting commit SHA. If GitHub reports a successful merge but the resulting SHA cannot be verified, the promotion is incomplete from the ledger's perspective.


## Batch limits

The planner accepts batches of 1–15 candidates. The default is five. Larger integration campaigns must be split into smaller dependency-respecting batches; the cap is enforced in Rust as well as documented in configuration.
