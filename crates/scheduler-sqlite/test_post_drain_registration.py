"""Exact scheduler SQL regression for legacy claim after drain.

No real process is launched; cleanup represents a trusted no-spawn decision.
"""
from test_worker_registry import initialize
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_tracked_drain import poll


def scenario(release):
    db = connect()
    try:
        token = initialize(db)
        db.executescript(SQL['worker_launch_gate'])
        db.execute(SQL['drain'])
        assert poll(db) == (1, 0, 0)
        # Legacy registration is allowed, but the separate permit must fail.
        assert execute(db, 'register_worker', token)
        assert poll(db) == (1, 1, 0)
        assert not execute(db, 'authorize_worker_launch', token)
        assert db.execute('SELECT count(*) FROM worker_launch_intent').fetchone()[0] == 0
        if release == 'legacy':
            assert execute(db, 'cancel', token)
            assert poll(db) == (0, 1, 0)
        else:
            assert execute(db, 'request_cancellation', token)
            assert poll(db) == (1, 1, 1)
            assert not execute(db, 'ack_cancellation', token)
        assert execute(db, 'confirm_worker_cleanup', token)
        if release == 'requested':
            assert poll(db) == (1, 0, 1)
            assert execute(db, 'ack_cancellation', token)
        assert poll(db) == (0, 0, 0)
        assert not execute(db, 'authorize_worker_launch', token)
        assert db.execute('SELECT count(*) FROM receipt').fetchone()[0] == 0
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
    finally:
        db.close()


if __name__ == '__main__':
    for release in ('legacy', 'requested'):
        scenario(release)
    print('post-drain split registration: 2 SQL scenarios passed')
