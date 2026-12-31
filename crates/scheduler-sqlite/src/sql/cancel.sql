-- Call only after a worker has acknowledged cancellation and stopped using resources.
UPDATE train SET state=CASE WHEN attempts=3 THEN 'exhausted' ELSE 'queued' END,
ready=(SELECT now FROM clock)+(1 << (attempts-1)), owner=NULL, deadline=NULL, lease_gen=NULL, lease_nonce=NULL
WHERE id=?1 AND owner=?2 AND fence=?3 AND lease_gen=?4 AND manifest=?5 AND lease_nonce=?6
AND state='running' AND deadline>(SELECT now FROM clock)
AND lease_gen=(SELECT generation FROM repo WHERE id=train.repo);
