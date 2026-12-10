"""Exercise no-permit reconciliation against the actual scheduler SQL.

Assumes every worker obeys the launch gate. No OS process exit is inferred.
"""
from test_worker_registry import initialize
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_tracked_drain import poll


def main():
    db = connect()
    try:
        a = initialize(db)
        db.executescript(SQL['worker_launch_gate'])
        b = (3, 'w', *db.execute(SQL['acquire'], (3, 'w', 2)).fetchone())
        for token in (a, b):
            assert execute(db, 'register_worker', token)
        assert execute(db, 'authorize_worker_launch', b)
        assert not execute(db, 'abandon_unpermitted_worker', a)
        db.execute(SQL['drain'])
        assert execute(db, 'request_cancellation', a)
        assert poll(db) == (2, 2, 1)
        for i, v in enumerate(a):
            wrong = list(a)
            wrong[i] = (b'z' * len(v) if isinstance(v, bytes)
                        else 'other' if isinstance(v, str) else v + 1)
            assert not execute(db, 'abandon_unpermitted_worker', tuple(wrong))
        assert not execute(db, 'abandon_unpermitted_worker', b)
        db.execute('BEGIN IMMEDIATE')
        assert execute(db, 'abandon_unpermitted_worker', a)
        db.execute('ROLLBACK')
        assert poll(db) == (2, 2, 1)
        assert execute(db, 'abandon_unpermitted_worker', a)
        assert not execute(db, 'abandon_unpermitted_worker', a)
        assert not execute(db, 'authorize_worker_launch', a)
        assert poll(db) == (2, 1, 1)
        assert execute(db, 'ack_cancellation', a)
        assert poll(db) == (1, 1, 0)
        assert db.execute('SELECT count(*) FROM receipt').fetchone()[0] == 0
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
    finally:
        db.close()
    print('unpermitted worker retirement: exact SQL checks passed')


if __name__ == '__main__':
    main()
