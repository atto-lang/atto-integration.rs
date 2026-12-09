-- Persistent one-way drain marker. Old clients also encounter this guard.
CREATE TRIGGER IF NOT EXISTS scheduler_drain_guard BEFORE UPDATE OF state,deadline ON train
WHEN NEW.state='running' AND (OLD.state<>'running' OR NEW.deadline>OLD.deadline)
BEGIN SELECT RAISE(ABORT,'scheduler draining'); END;
