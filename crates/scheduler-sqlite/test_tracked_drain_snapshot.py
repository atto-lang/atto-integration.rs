"""Bounded snapshot oracle, not a scheduler transition/refinement proof.

Run: python3 crates/scheduler-sqlite/test_tracked_drain_snapshot.py
Uses the real SQL query and real pending-view definitions with minimal tables.
"""
import itertools
import re
import sqlite3
from pathlib import Path

SQL_DIR = Path(__file__).parent / "src" / "sql"


def view(filename, name):
    text = (SQL_DIR / filename).read_text(encoding="utf-8")
    match = re.search(r"CREATE VIEW " + name + r"\b[^;]*;", text)
    assert match is not None, name
    return match.group(0)


def main():
    sql = (SQL_DIR / "tracked_drain_status.sql").read_text(encoding="utf-8")
    db = sqlite3.connect(":memory:")
    db.executescript("""
        CREATE TABLE train(id INTEGER PRIMARY KEY, state TEXT);
        CREATE TABLE worker_claim(train_id, fence);
        CREATE TABLE worker_cleanup(train_id, fence);
        CREATE TABLE cancel_request(train_id, fence);
        CREATE TABLE cancel_ack(train_id, fence);
    """ + view("worker_registry.sql", "pending_worker")
        + view("cancellation_protocol.sql", "pending_cancellation"))
    # Each identity independently has a running bit and absent/pending/settled
    # worker and cancellation records. This overapproximates reachable states.
    options = tuple(itertools.product(range(2), range(3), range(3)))
    mutants = [0] * 4
    checked = 0
    for states in itertools.product(options, repeat=3):
        db.executescript("""
            DELETE FROM train; DELETE FROM worker_claim;
            DELETE FROM worker_cleanup; DELETE FROM cancel_request;
            DELETE FROM cancel_ack;
        """)
        for i, (running, worker, cancel) in enumerate(states):
            db.execute("INSERT INTO train VALUES(?,?)",
                       (i, "running" if running else "queued"))
            if worker:
                db.execute("INSERT INTO worker_claim VALUES(?,2)", (i,))
            if worker == 2:
                db.execute("INSERT INTO worker_cleanup VALUES(?,2)", (i,))
            if cancel:
                db.execute("INSERT INTO cancel_request VALUES(?,2)", (i,))
            if cancel == 2:
                db.execute("INSERT INTO cancel_ack VALUES(?,2)", (i,))
            # A historical receipt for a different fence cannot clear current debt.
            db.execute("INSERT INTO worker_cleanup VALUES(?,1)", (i,))
            db.execute("INSERT INTO cancel_ack VALUES(?,1)", (i,))
        result = db.execute(sql).fetchone()
        oracle = (sum(r for r, w, q in states),
                  sum(w == 1 for r, w, q in states),
                  sum(q == 1 for r, w, q in states))
        assert result == oracle, (states, result, oracle)
        quiescent = not any(oracle)
        for m, keep in enumerate(((0,), (0, 1), (0, 2), (1, 2))):
            mutants[m] += not any(result[j] for j in keep) and not quiescent
        checked += 1
    assert checked == 5832
    assert mutants == [665, 152, 152, 448], mutants
    print(f"{checked} snapshots; zero mismatches; false-quiescence mutants: {mutants}")


if __name__ == "__main__":
    main()
