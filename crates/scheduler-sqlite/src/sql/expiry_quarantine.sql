-- Optional extension to the trusted local cancellation protocol.
-- A reaper may journal the exact still-recorded lease after expiry/invalidation.
DROP TRIGGER cancel_request_guard;
CREATE TRIGGER cancel_request_guard BEFORE INSERT ON cancel_request
WHEN EXISTS(SELECT 1 FROM cancel_request q WHERE q.train_id=NEW.train_id AND q.fence=NEW.fence)
 OR NOT EXISTS(SELECT 1 FROM train t CROSS JOIN clock c
 WHERE t.id=NEW.train_id AND t.fence=NEW.fence AND t.repo=NEW.repo AND t.lease_gen=NEW.generation
 AND t.manifest=NEW.manifest AND t.owner=NEW.owner AND t.lease_nonce=NEW.nonce
 AND t.state='running' AND NEW.requested_at=c.now)
BEGIN SELECT RAISE(ABORT,'invalid cancellation request'); END;
CREATE TRIGGER quarantine_stale_release BEFORE UPDATE OF state ON train
WHEN OLD.state='running' AND NEW.state<>'running'
 AND (OLD.deadline<=(SELECT now FROM clock) OR OLD.lease_gen<>(SELECT generation FROM repo WHERE id=OLD.repo))
 AND NOT EXISTS(SELECT 1 FROM cancel_request q WHERE q.train_id=OLD.id AND q.fence=OLD.fence)
BEGIN
 INSERT INTO cancel_request VALUES(OLD.id,OLD.fence,OLD.repo,OLD.lease_gen,OLD.manifest,OLD.owner,OLD.lease_nonce,(SELECT now FROM clock));
END;
