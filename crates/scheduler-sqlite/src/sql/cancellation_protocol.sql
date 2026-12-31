-- Local trusted-worker protocol; acknowledgement is not proof of external process exit.
CREATE TABLE cancel_request(
 train_id INTEGER NOT NULL REFERENCES train(id), fence INTEGER NOT NULL,
 repo INTEGER NOT NULL REFERENCES repo(id), generation INTEGER NOT NULL,
 manifest BLOB NOT NULL, owner TEXT NOT NULL, nonce BLOB NOT NULL,
 requested_at INTEGER NOT NULL, PRIMARY KEY(train_id,fence)
) STRICT;
CREATE TABLE cancel_ack(
 train_id INTEGER NOT NULL, fence INTEGER NOT NULL, nonce BLOB NOT NULL,
 acknowledged_at INTEGER NOT NULL, PRIMARY KEY(train_id,fence),
 FOREIGN KEY(train_id,fence) REFERENCES cancel_request(train_id,fence)
) STRICT;
CREATE TRIGGER cancel_request_guard BEFORE INSERT ON cancel_request
WHEN EXISTS(SELECT 1 FROM cancel_request q WHERE q.train_id=NEW.train_id AND q.fence=NEW.fence)
 OR NOT EXISTS(SELECT 1 FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c
 WHERE t.id=NEW.train_id AND t.fence=NEW.fence AND t.repo=NEW.repo AND t.lease_gen=NEW.generation
 AND r.generation=NEW.generation AND t.manifest=NEW.manifest AND t.owner=NEW.owner AND t.lease_nonce=NEW.nonce
 AND t.state='running' AND t.deadline>c.now AND NEW.requested_at=c.now)
BEGIN SELECT RAISE(ABORT,'invalid cancellation request'); END;
CREATE TRIGGER cancel_ack_guard BEFORE INSERT ON cancel_ack
WHEN EXISTS(SELECT 1 FROM cancel_ack a WHERE a.train_id=NEW.train_id AND a.fence=NEW.fence)
 OR NOT EXISTS(SELECT 1 FROM cancel_request q CROSS JOIN clock c WHERE q.train_id=NEW.train_id AND q.fence=NEW.fence
 AND q.nonce=NEW.nonce AND NEW.acknowledged_at=c.now AND c.now>=q.requested_at)
BEGIN SELECT RAISE(ABORT,'invalid cleanup acknowledgement'); END;
CREATE TRIGGER cancel_request_no_update BEFORE UPDATE ON cancel_request BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER cancel_request_no_delete BEFORE DELETE ON cancel_request BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER cancel_ack_no_update BEFORE UPDATE ON cancel_ack BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER cancel_ack_no_delete BEFORE DELETE ON cancel_ack BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE VIEW pending_cancellation AS SELECT q.* FROM cancel_request q
 WHERE NOT EXISTS(SELECT 1 FROM cancel_ack a WHERE a.train_id=q.train_id AND a.fence=q.fence);
-- Even expiry, generation changes or legacy release cannot clear this quarantine.
CREATE TRIGGER cancel_quarantine BEFORE UPDATE OF state,deadline ON train
WHEN NEW.state='running' AND (OLD.state<>'running' OR NEW.deadline>OLD.deadline)
 AND EXISTS(SELECT 1 FROM pending_cancellation q WHERE q.repo=NEW.repo)
BEGIN SELECT RAISE(ABORT,'cleanup acknowledgement pending'); END;
CREATE TRIGGER cancel_receipt_guard BEFORE INSERT ON receipt
WHEN EXISTS(SELECT 1 FROM cancel_request q WHERE q.train_id=NEW.train_id AND q.fence=NEW.fence)
BEGIN SELECT RAISE(ABORT,'cancellation requested'); END;
-- Acknowledge and release the exact recorded lease atomically, even if it expired.
-- If already reaped, do not change state or retry readiness.
CREATE TRIGGER cancel_ack_release AFTER INSERT ON cancel_ack BEGIN
 UPDATE train SET state=CASE WHEN attempts=3 THEN 'exhausted' ELSE 'queued' END,
 ready=(SELECT now FROM clock)+(1 << (attempts-1)), owner=NULL, deadline=NULL, lease_gen=NULL, lease_nonce=NULL
 WHERE id=NEW.train_id AND fence=NEW.fence AND lease_nonce=NEW.nonce AND state='running'
 AND EXISTS(SELECT 1 FROM cancel_request q WHERE q.train_id=NEW.train_id AND q.fence=NEW.fence
 AND q.repo=train.repo AND q.generation=train.lease_gen AND q.manifest=train.manifest AND q.owner=train.owner AND q.nonce=train.lease_nonce);
END;
