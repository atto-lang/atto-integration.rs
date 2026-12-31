-- Optional trusted local pre-launch registry. No PID adoption or remote attestation.
CREATE TABLE worker_claim(
 train_id INTEGER NOT NULL REFERENCES train(id), fence INTEGER NOT NULL,
 repo INTEGER NOT NULL REFERENCES repo(id), generation INTEGER NOT NULL,
 manifest BLOB NOT NULL, owner TEXT NOT NULL, nonce BLOB NOT NULL,
 claimed_at INTEGER NOT NULL, PRIMARY KEY(train_id,fence)
) STRICT;
CREATE TABLE worker_cleanup(
 train_id INTEGER NOT NULL, fence INTEGER NOT NULL, nonce BLOB NOT NULL,
 cleaned_at INTEGER NOT NULL, PRIMARY KEY(train_id,fence),
 FOREIGN KEY(train_id,fence) REFERENCES worker_claim(train_id,fence)
) STRICT;
CREATE VIEW pending_worker AS SELECT w.* FROM worker_claim w
 WHERE NOT EXISTS(SELECT 1 FROM worker_cleanup c WHERE c.train_id=w.train_id AND c.fence=w.fence);
CREATE TRIGGER worker_claim_guard BEFORE INSERT ON worker_claim
WHEN EXISTS(SELECT 1 FROM worker_claim w WHERE w.train_id=NEW.train_id AND w.fence=NEW.fence)
 OR EXISTS(SELECT 1 FROM pending_worker w WHERE w.repo=NEW.repo)
 OR EXISTS(SELECT 1 FROM pending_cancellation q WHERE q.repo=NEW.repo)
 OR NOT EXISTS(SELECT 1 FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c
 WHERE t.id=NEW.train_id AND t.fence=NEW.fence AND t.repo=NEW.repo AND t.lease_gen=NEW.generation
 AND r.generation=NEW.generation AND t.manifest=NEW.manifest AND t.owner=NEW.owner AND t.lease_nonce=NEW.nonce
 AND t.state='running' AND t.deadline>c.now AND NEW.claimed_at=c.now)
BEGIN SELECT RAISE(ABORT,'invalid worker claim'); END;
CREATE TRIGGER worker_cleanup_guard BEFORE INSERT ON worker_cleanup
WHEN EXISTS(SELECT 1 FROM worker_cleanup c WHERE c.train_id=NEW.train_id AND c.fence=NEW.fence)
 OR NOT EXISTS(SELECT 1 FROM worker_claim w CROSS JOIN clock c WHERE w.train_id=NEW.train_id AND w.fence=NEW.fence
 AND w.nonce=NEW.nonce AND NEW.cleaned_at=c.now AND c.now>=w.claimed_at)
BEGIN SELECT RAISE(ABORT,'invalid worker cleanup'); END;
CREATE TRIGGER worker_claim_no_update BEFORE UPDATE ON worker_claim BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER worker_claim_no_delete BEFORE DELETE ON worker_claim BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER worker_cleanup_no_update BEFORE UPDATE ON worker_cleanup BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER worker_cleanup_no_delete BEFORE DELETE ON worker_cleanup BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER worker_replacement_guard BEFORE UPDATE OF state ON train
WHEN OLD.state<>'running' AND NEW.state='running' AND EXISTS(SELECT 1 FROM pending_worker w WHERE w.repo=NEW.repo)
BEGIN SELECT RAISE(ABORT,'worker cleanup pending'); END;
CREATE TRIGGER worker_receipt_guard BEFORE INSERT ON receipt
WHEN EXISTS(SELECT 1 FROM pending_worker w WHERE w.train_id=NEW.train_id AND w.fence=NEW.fence)
BEGIN SELECT RAISE(ABORT,'worker cleanup pending'); END;
CREATE TRIGGER worker_ack_guard BEFORE INSERT ON cancel_ack
WHEN EXISTS(SELECT 1 FROM pending_worker w WHERE w.train_id=NEW.train_id AND w.fence=NEW.fence)
BEGIN SELECT RAISE(ABORT,'worker cleanup pending'); END;
