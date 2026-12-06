# Exact staging-candidate qualification

Run:

```sh
cargo run -p staging-qualification -- \
  staging/materialization-receipt.json \
  staging/qualification-evidence.json \
  staging/qualification-policy.json \
  staging/qualification-report.json
```

The gate binds evidence to the exact candidate commit SHA, candidate tree SHA, and source manifest digest. Policies are repository-specific; workflow names must exactly match the GitHub Actions workflow display names configured and inspected for that repository. The sample policy only illustrates this repository's `CI` workflow and is not asserted as the right policy for every compiler backend.

For each required workflow, the gate selects the latest evidence record by created-at timestamp and run ID, then requires exact candidate-head equality, a completed successful conclusion, a non-empty job set, and every job completed successfully with nonzero executed steps. A newer queued or failed run cannot be hidden by an older successful run.

For each negative control, the latest receipt must target the exact candidate commit, report PASSED, and include nonzero executed tests/assertions plus evidence SHA and URL. Required formal checks must target the exact candidate commit, report PROVED, and include tool/version and evidence SHA/URL provenance.

Missing, stale, zero-step, failed, neutral, skipped, or incomplete evidence blocks qualification. The report always sets `remote_promotion_allowed=false`; this crate only validates evidence. It does not run workflows, update refs, push, approve, or promote. A separate operator-approved promotion component must recheck the exact remote base SHA and use compare-and-swap.
