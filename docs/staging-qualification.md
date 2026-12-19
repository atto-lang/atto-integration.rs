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

## Evidence schema 4: attempt, runner, head and material checkout binding

Qualification evidence now requires schema_version 4. Each workflow record must carry positive `run_attempt` and `latest_observed_attempt` values that agree. Each job must carry its provider `run_id` and `run_attempt` matching the enclosing workflow record. Legacy schemas 1–3 are rejected. Collect the current run and its attempt-specific complete job roster using authenticated provider requests; do not synthesize the current-attempt value from a historical job list. One record per run ID is still required. This structural gate cannot establish authenticity, completeness, chronological ordering of distinct runs, or atomic freshness at remote promotion. The existing report remains local-only.

Every job record additionally requires provider `head_sha` and numeric `runner_id`. Required successful jobs must have positive runner IDs and all job heads must match the enclosing run. A green summary or copied aggregate count cannot substitute for these fields. These fields alone do not authenticate provider responses or prove the actual checkout tree; a trusted collector and material checkout verification remain mandatory.

### Material-step checkout observations

Every required successful step carries `checkout`: run_id, run_attempt, job_id, runner_id, step_number, before_commit, before_tree, after_commit, after_tree, before_clean, after_clean, manifest_sha256, evidence_sha256. Both Git observations must match the exact combined candidate and report clean source input. The SHA-256 identifies an independently verified observation artifact, not a signature. Auxiliary steps need not carry checkout evidence. Old schema 3 receipts fail closed. The trusted collector must verify the digest and provider provenance, and the reviewed wrapper must actually execute the material command in the observed isolated source tree; pre/post snapshots do not prevent temporary mutation or compilation of unrelated inputs. This structural gate does not collect or authenticate evidence, grant mirror authorization or allow promotion. Mirrored commit equivalence needs a separate authorized profile; this schema admits direct exact-commit observations only.
