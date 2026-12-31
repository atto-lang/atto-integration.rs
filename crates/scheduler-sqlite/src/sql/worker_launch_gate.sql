-- Optional trusted launcher gate: permission is single-use, not evidence of a spawn.
CREATE TABLE worker_launch_intent(
 train_id INTEGER NOT NULL, fence INTEGER NOT NULL, nonce BLOB NOT NULL,
 authorized_at INTEGER NOT NULL, PRIMARY KEY(train_id,fence),
 FOREIGN KEY(train_id,fence) REFERENCES worker_claim(train_id,fence)
) STRICT;
CREATE VIEW eligible_worker_launch AS
 SELECT w.* FROM pending_worker w JOIN train t ON t.id=w.train_id
 JOIN repo r ON r.id=t.repo CROSS JOIN clock c
 WHERE t.state='running' AND t.deadline>c.now AND t.fence=w.fence
 AND t.repo=w.repo AND t.lease_gen=w.generation AND r.generation=w.generation
 AND t.manifest=w.manifest AND t.owner=w.owner AND t.lease_nonce=w.nonce
 AND NOT EXISTS(SELECT 1 FROM pending_cancellation q WHERE q.repo=w.repo)
 AND NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')
 AND NOT EXISTS(SELECT 1 FROM worker_launch_intent i WHERE i.train_id=w.train_id AND i.fence=w.fence);
CREATE TRIGGER worker_launch_intent_guard BEFORE INSERT ON worker_launch_intent
WHEN NOT EXISTS(SELECT 1 FROM eligible_worker_launch w CROSS JOIN clock c
 WHERE w.train_id=NEW.train_id AND w.fence=NEW.fence AND w.nonce=NEW.nonce
 AND NEW.authorized_at=c.now AND c.now>=w.claimed_at)
BEGIN SELECT RAISE(ABORT,'worker launch not eligible'); END;
CREATE TRIGGER worker_launch_intent_no_update BEFORE UPDATE ON worker_launch_intent BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER worker_launch_intent_no_delete BEFORE DELETE ON worker_launch_intent BEGIN SELECT RAISE(ABORT,'append only'); END;
