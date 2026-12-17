"""Concrete scheduler SQL regression for worker-only drain debt."""
from test_worker_registry import initialize
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_tracked_drain import poll


def main():
    db = connect()
    first = initialize(db)
    db.executescript(SQL['worker_launch_gate'])
    second = (3, 'w', *db.execute(SQL['acquire'], (3, 'w', 2)).fetchone())
    tokens = (first, second)
    for token in tokens:
        assert execute(db, 'register_worker', token)
        assert execute(db, 'authorize_worker_launch', token)
    db.execute(SQL['drain'])
    assert poll(db) == (2, 2, 0)
    # Legacy cancellation releases logical leases, not registered worker debt.
    for token in tokens:
        assert execute(db, 'cancel', token)
    assert poll(db) == (0, 2, 0)
    assert not execute(db, 'cancel', first)
    assert execute(db, 'confirm_worker_cleanup', first)
    assert poll(db) == (0, 1, 0)
    assert not execute(db, 'confirm_worker_cleanup', first)
    assert execute(db, 'confirm_worker_cleanup', second)
    assert poll(db) == (0, 0, 0)
    assert not db.execute('PRAGMA foreign_key_check').fetchall()
    db.close()
    print('legacy cancellation worker-only drain regression PASS')


if __name__ == '__main__':
    main()
