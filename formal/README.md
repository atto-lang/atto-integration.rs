# Formal methods

IntegrationTrain.tla is an initial state-machine sketch, not a checked proof. Extend it to bind candidate IDs to immutable SHAs; require exact-head receipts for every required check; model retries, cancellation, supersession, partial promotion, rollback, and concurrent ref updates; and add TLC configuration plus recorded tool versions/state-space bounds.

The executable Rust receipt gate is unit-tested but is not a substitute for model checking or backend semantic verification.
