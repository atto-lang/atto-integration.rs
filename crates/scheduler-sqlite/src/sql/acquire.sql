UPDATE train AS t SET state='running', attempts=attempts+1, fence=fence+1, owner=?2, deadline=(SELECT now FROM clock)+?3, lease_gen=(SELECT generation FROM repo WHERE id=t.repo), lease_nonce=randomblob(32)
WHERE id=?1 AND state='queued' AND attempts<3 AND ready<=(SELECT now FROM clock) AND ?3 BETWEEN 1 AND 1000 AND length(?2)>0 AND (SELECT now FROM clock)<=9007199254740000-?3
AND NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')
AND NOT EXISTS(SELECT 1 FROM dep JOIN train p ON p.id=dep.parent WHERE dep.child=t.id AND p.state<>'done')
AND NOT EXISTS(SELECT 1 FROM train r WHERE r.repo=t.repo AND r.id<>t.id AND r.state='running') RETURNING fence,lease_gen,manifest,lease_nonce;
