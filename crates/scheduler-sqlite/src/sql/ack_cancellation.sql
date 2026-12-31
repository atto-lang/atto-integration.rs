INSERT INTO cancel_ack
SELECT q.train_id,q.fence,q.nonce,c.now FROM pending_cancellation q CROSS JOIN clock c
WHERE q.train_id=?1 AND q.owner=?2 AND q.fence=?3 AND q.generation=?4 AND q.manifest=?5 AND q.nonce=?6;
