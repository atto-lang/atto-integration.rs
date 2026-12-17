"""Bounded SQLite projection check, not a production transition refinement."""
from itertools import product
from pathlib import Path
import sqlite3

SQL = (Path(__file__).parent / "src/sql/tracked_drain_status.sql").read_text()


def main():
    with sqlite3.connect(":memory:") as db:
        # Minimal relation shapes consumed by the actual production SELECT.
        db.executescript("""
            CREATE TABLE train(state TEXT NOT NULL);
            CREATE TABLE pending_worker(id INTEGER NOT NULL);
            CREATE TABLE pending_cancellation(id INTEGER NOT NULL);
        """)
        states = legacy_false = 0
        for running, idle, workers, cancels in product(range(4), repeat=4):
            db.execute("DELETE FROM train")
            db.execute("DELETE FROM pending_worker")
            db.execute("DELETE FROM pending_cancellation")
            db.executemany("INSERT INTO train VALUES (?)",
                           [("running",)] * running + [("idle",)] * idle)
            db.executemany("INSERT INTO pending_worker VALUES (?)",
                           [(i,) for i in range(workers)])
            db.executemany("INSERT INTO pending_cancellation VALUES (?)",
                           [(i,) for i in range(cancels)])
            observed = db.execute(SQL).fetchone()
            expected = (running, workers, cancels)
            assert observed == expected, (observed, expected)
            assert (observed == (0, 0, 0)) == (running == workers == cancels == 0)
            legacy_false += int(running == 0 and (workers != 0 or cancels != 0))
            states += 1
        assert states == 256 and legacy_false == 60
        print(f"PASS tracked drain SQLite projection states={states} legacy_false={legacy_false}")


if __name__ == "__main__":
    main()
