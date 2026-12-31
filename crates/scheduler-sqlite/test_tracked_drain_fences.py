"""Bounded multi-fence snapshot oracle; not a reachable-state proof."""
import itertools
import sqlite3
from test_tracked_drain_snapshot import SQL_DIR, view


def main():
    sql = (SQL_DIR / "tracked_drain_status.sql").read_text(encoding="utf-8")
    worker = view("worker_registry.sql", "pending_worker")
    cancel = view("cancellation_protocol.sql", "pending_cancellation")
    db = sqlite3.connect(":memory:")
    db.executescript("""
        CREATE TABLE train(id INTEGER PRIMARY KEY, state TEXT);
        CREATE TABLE worker_claim(train_id, fence);
        CREATE TABLE worker_cleanup(train_id, fence);
        CREATE TABLE cancel_request(train_id, fence);
        CREATE TABLE cancel_ack(train_id, fence);
    """ + worker + cancel)
    # Each mutated view drops one component of the receipt identity.
    mutants = (
        (worker, " AND c.fence=w.fence", "pending_worker", 1),
        (worker, "c.train_id=w.train_id AND ", "pending_worker", 1),
        (cancel, " AND a.fence=q.fence", "pending_cancellation", 2),
        (cancel, "a.train_id=q.train_id AND ", "pending_cancellation", 2),
    )
    queries = []
    for i, (source, omitted, name, index) in enumerate(mutants):
        assert source.count(omitted) == 1
        alias = f"mutant_{i}"
        db.execute(source.replace(name, alias).replace(omitted, ""))
        queries.append((f"SELECT count(*) FROM {alias}", index))
    caught = [0] * len(mutants)
    checked = 0
    identities = tuple(itertools.product(range(2), (1, 2)))
    states = tuple(itertools.product(range(3), repeat=2))
    for snapshot in itertools.product(states, repeat=4):
        db.executescript("""
            DELETE FROM train; DELETE FROM worker_claim;
            DELETE FROM worker_cleanup; DELETE FROM cancel_request;
            DELETE FROM cancel_ack;
        """)
        for identity, (w, q) in zip(identities, snapshot):
            for flag, pending, settled in (
                (w, "worker_claim", "worker_cleanup"),
                (q, "cancel_request", "cancel_ack"),
            ):
                if flag:
                    db.execute(f"INSERT INTO {pending} VALUES(?,?)", identity)
                if flag == 2:
                    db.execute(f"INSERT INTO {settled} VALUES(?,?)", identity)
        for running in itertools.product(range(2), repeat=2):
            db.execute("DELETE FROM train")
            db.executemany("INSERT INTO train VALUES(?,?)", (
                (i, "running" if r else "queued") for i, r in enumerate(running)
            ))
            expected = (sum(running), sum(w == 1 for w, q in snapshot),
                        sum(q == 1 for w, q in snapshot))
            assert db.execute(sql).fetchone() == expected, (snapshot, running)
            for i, (query, index) in enumerate(queries):
                caught[i] += db.execute(query).fetchone()[0] != expected[index]
            checked += 1
    assert checked == 26244
    assert all(caught), caught
    print(f"{checked} snapshots; zero mismatches; receipt-identity mutants: {caught}")


if __name__ == "__main__":
    main()
