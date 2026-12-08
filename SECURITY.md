# Security policy

Report vulnerabilities privately to maintainers. Never file public issues containing credentials or exploitable details.

- Supply GitHub credentials only at runtime through approved secret storage.
- Never log tokens or authorization headers.
- Guard all ref writes with expected-SHA compare-and-swap.
- Deny promotion on missing, stale, failed, or NOT_EXECUTED evidence.
- Semantic automation must fail closed when confidence is insufficient.
- Mirror CI must record source and mirror identities and prove tree equivalence.
