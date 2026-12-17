# Exact staging-candidate qualification

Run:

```sh
cargo run -p staging-qualification -- \
  staging/materialization-receipt.json \
  staging/qualification-evidence.json \
  staging/qualification-policy.json \
  staging/qualification-report.json
```

The gate binds evidence to the exact candidate commit SHA, candidate tree SHA, and source manifest digest. Policies are repository-specific; workflow names must exactly match verified GitHub Actions workflow display names and required check policy.

**The checked-in qualification policy is deliberately empty.** It cannot qualify any candidate until an operator adds the verified required workflows, exact required job names for every workflow (including matrix labels), and negative-control suite names per repository. The example is a fail-closed template, not a claim that a particular generic check name is authoritative.

For each required workflow, the gate selects the latest evidence record by created-at timestamp and run ID, then requires exact candidate-head equality, a completed successful conclusion, a non-empty job set, and every job completed successfully with nonzero executed steps. A newer queued or failed run cannot be hidden by an older successful run. The `required_jobs` policy maps repository to workflow to an exact, nonempty list of distinct job names. Missing policy, omitted or additional jobs, duplicate names, and inconsistent total executed steps block qualification. The aggregate `executed_steps` must equal the sum of per-job executed steps; collect all job pages and count steps consistently. Existing policies must explicitly supply job rosters before qualifying. These structural checks do not authenticate a caller-supplied receipt or establish that the policy itself is trusted.

For each negative control, the latest receipt must target the exact candidate commit, report PASSED, and include nonzero executed tests/assertions plus evidence SHA and URL. Required formal checks must target the exact candidate commit, report PROVED, and include tool/version and evidence SHA/URL provenance.

Missing, stale, zero-step, failed, neutral, skipped, or incomplete evidence blocks qualification. The report always sets `remote_promotion_allowed=false`; this crate only validates evidence. It does not run workflows, update refs, push, approve, or promote. A separate operator-approved promotion component must recheck the exact remote base SHA and use compare-and-swap.

Job IDs must also be unique and nonzero across the entire submitted Actions inventory; future multi-provider evidence needs authenticated provider namespaces.

## Material-step receipts

The `required_material_steps` policy maps repository → workflow → exact job label → nonempty distinct names of material build/test steps, independently verified against the workflow definition. Every required job must have a policy entry. `steps` in each job receipt contains the GitHub step `number`, `name`, `status`, and `conclusion`. Require unique positive step numbers, completed status, and explicit success or skipped conclusions; each required material name must occur exactly once and succeed. Count successful steps only in `executed_steps`; explicitly skipped auxiliary steps are excluded. A setup-only, missing, duplicated, failed, ambiguous or skipped material step blocks qualification even if GitHub reports success. Old receipts and empty policy templates fail closed. This is a structural consistency check, not a claim of authenticated provider data or remote merge authorization. Populate the material names from reviewed workflow definitions, never from the untrusted receipt itself.

## Run-attempt identity

Collect one receipt per run ID with positive `run_attempt` and independently observed `latest_run_attempt` equal to that attempt. Every job must carry the enclosing `run_id` and `run_attempt`. Fetch all pages of the latest-attempt job inventory; do not pool jobs from earlier attempts or silently substitute an older successful job. Missing attempt metadata is rejected, including legacy receipts decoded with zero defaults. This conservative local check cannot establish that the latest-attempt field itself is authentic; a trusted collector must re-read the run before qualification and the promotion controller must recheck it before any remote mutation.
