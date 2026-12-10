INSERT INTO worker_claim
SELECT t.id,t.fence,t.repo,t.lease_gen,t.manifest,t.owner,t.lease_nonce,c.now
FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c
WHERE t.id=?1 AND t.owner=?2 AND t.fence=?3 AND t.lease_gen=?4 AND t.manifest=?5 AND t.lease_nonce=?6
AND t.state='running' AND t.deadline>c.now AND r.generation=t.lease_gen
AND NOT EXISTS(SELECT 1 FROM worker_claim w WHERE w.train_id=t.id AND w.fence=t.fence)
AND NOT EXISTS(SELECT 1 FROM pending_worker w WHERE w.repo=t.repo)
AND NOT EXISTS(SELECT 1 FROM pending_cancellation q WHERE q.repo=t.repo);
