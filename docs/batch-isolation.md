# Dependency-closed batch failure isolation

The read-only prototype proposes test subsets of at most 15 topologically ordered candidates. Every subset includes its prerequisites. A failed aggregate can be bisected; a pending, unknown or unexecuted aggregate is not split as if it were a code defect. Passing subsets are diagnostic observations, not permission to promote their union. Failure groups can overlap, and the algorithm does not claim minimal culprit identification, particularly with non-monotonic semantic interactions. All observations must be supplied by a trusted caller that binds each subset to its exact cumulative tree, base, manifest and authenticated material CI receipt. This prototype does not collect or authenticate observations and always sets promotion_allowed=false.

Executed in-memory exhaustive check: 1099 ordered DAGs, 33866 single/multiple-fault scenarios, 120571 proposed test queries, 7 additional controls. Bounds: 1–5 vertices, all forward edges, all faulty-node subsets under a monotone synthetic failure oracle. This is not an exhaustive proof for 15 vertices or real compiler interactions.

Replay with node formal/batch-isolation.test.mjs.
