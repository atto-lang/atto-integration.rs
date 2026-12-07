# Promotion protocol model and backend parity

## Formal promotion model

`IntegrationPromotion.tla` models a remote staging promotion as a guarded state transition. The transition requires:
- Candidate receipt and evidence bound to the exact candidate commit and manifest.
- A completed required workflow, executed jobs, negative-control result, and formal proof result.
- An explicit approval transition.
- An expected target SHA equal to the current target immediately before promotion.

The model records the expected and old target SHA for every promotion. A concurrent target update makes the compare-and-swap guard false; no promotion transition can occur against the stale expected SHA. Rollback restores the pre-promotion target only while the promoted candidate remains the current target.

`IntegrationPromotion.cfg` checks type safety, promotion-without-evidence/approval/qualification, CAS, and history provenance invariants for a finite model configuration supplied to TLC. The model is a protocol specification; it is not yet an executed TLC receipt. A CI model-check job must pin a TLC distribution and attach the exact run log before this model can be described as mechanically checked.

## Backend parity ledger

`parity/backend-matrix.json` defines nine backend rows and a shared feature vocabulary. Every feature begins `UNKNOWN`; it is not inferred from source presence or proposal PRs. A row can be marked PASS only with exact-head compile/run evidence, negative controls, and (where applicable) formal proof receipts. Missing jobs or zero steps are NOT_EXECUTED, not PASS.

The feature dimensions distinguish parser/AST, type checking, ownership, generic instantiation, named calls, tuple/enum patterns, imports/namespaces, incremental compilation, AOT, guest execution, negative tests, formal proofs, and actor runtime ABI. This keeps backend parity measured by behavior rather than by file or API count.
