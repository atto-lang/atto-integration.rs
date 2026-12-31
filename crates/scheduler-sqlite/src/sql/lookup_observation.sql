SELECT EXISTS (
    SELECT 1 FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c
    JOIN scheduler_observation_hints h ON h.repo=r.id AND h.generation=r.generation AND h.manifest=t.manifest
    WHERE t.id=?1 AND t.owner=?2 AND t.fence=?3 AND t.lease_gen=?4 AND t.manifest=?5 AND t.lease_nonce=?6
      AND t.state='running' AND t.deadline>c.now AND r.generation=t.lease_gen
      AND h.repo=?7 AND h.generation=?8 AND h.manifest=?9 AND h.run_id=?10 AND h.attempt=?11 AND h.seq=?12
      AND h.tree=?13 AND h.head=?14 AND h.policy=?15 AND h.profile=?16 AND h.toolchain=?17
      AND h.environment=?18 AND h.dependencies=?19 AND h.harness=?20 AND h.workflow=?21
      AND h.material_steps=?22 AND h.complete_roster=?23 AND h.negative_controls=?24
);
