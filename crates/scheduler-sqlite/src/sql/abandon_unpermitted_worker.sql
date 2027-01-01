-- Only for trusted launchers that never spawn without a committed launch intent.
-- Does not release a lease, acknowledge cancellation, or establish process exit.
INSERT INTO worker_cleanup
SELECT w.train_id,w.fence,w.nonce,c.now FROM pending_worker w CROSS JOIN clock c
WHERE w.train_id=?1 AND w.owner=?2 AND w.fence=?3 AND w.generation=?4 AND w.manifest=?5 AND w.nonce=?6
AND (SELECT count(*)=5 FROM sqlite_schema WHERE type='trigger' AND name IN
 ('scheduler_drain_guard','cancel_quarantine','quarantine_stale_release','worker_replacement_guard','worker_launch_intent_guard'))
AND NOT EXISTS(SELECT 1 FROM worker_launch_intent i WHERE i.train_id=w.train_id AND i.fence=w.fence);
