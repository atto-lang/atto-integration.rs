# Cross-backend parity contract

## Scope

The parity matrix lists nine compiler backends: Java, Rust, LLVM, Forge, Wasm, .NET, Cranelift, JavaScript, and Wasmtime. It defines shared contract suites without implying that the implementations are already equivalent.

Every backend is expected to qualify the same semantic obligations where that backend claims the corresponding capability:

1. Grammar, type checking, and diagnostics.
2. Ownership, borrowing, moves, and lifetimes.
3. Actor lifecycle, supervision, cancellation, and retirement.
4. Scheduler behavior, suspension, and continuation ownership.
5. Standard-library I/O and backpressure.
6. Scalar ABI, flattened layout, and checked arithmetic.
7. AOT, imports, package identity, and linking.
8. Proxy actor protocol and cross-process SDK ABI.
9. Negative/adversarial cases, including stale identity and resource limits.

## Promotion rule

- A contract/backend pair remains `NOT_QUALIFIED` until it has an executed exact-candidate-SHA receipt.
- A shared test corpus must be byte-pinned or have its digest recorded; a backend-specific adaptation must document why the adaptation is semantically equivalent.
- Host-only tests, source-free validators, and mocked output do not establish guest parity.
- The same negative controls must be run across backends; a missing or unsupported feature remains explicitly unqualified.
- A parity claim is earned only when every required contract for the named backend has current evidence, not when a PR is merged or a backend is listed in configuration.

The machine-readable matrix currently marks all 81 backend/contract pairs `NOT_QUALIFIED`. This is intentional: the coordinator must not manufacture parity claims.
