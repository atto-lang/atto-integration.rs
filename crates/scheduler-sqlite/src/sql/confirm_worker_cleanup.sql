INSERT INTO worker_cleanup
SELECT w.train_id,w.fence,w.nonce,c.now FROM pending_worker w CROSS JOIN clock c
WHERE w.train_id=?1 AND w.owner=?2 AND w.fence=?3 AND w.generation=?4 AND w.manifest=?5 AND w.nonce=?6;
