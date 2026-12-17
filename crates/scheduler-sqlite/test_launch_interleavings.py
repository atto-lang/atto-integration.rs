"""Bounded local launch/cancel/cleanup refinement; no OS exit or remote attestation."""
from itertools import permutations
from test_worker_registry import initialize, replacement
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL


def prepare(db, token):
    db.execute('SAVEPOINT launch')
    try:
        ok = (db.execute(SQL['register_worker'], token).rowcount == 1 and
              db.execute(SQL['authorize_worker_launch'], token).rowcount == 1)
        if not ok:
            db.execute('ROLLBACK TO launch')
        db.execute('RELEASE launch')
        return ok
    except BaseException:
        db.execute('ROLLBACK TO launch')
        db.execute('RELEASE launch')
        raise


def main():
    histories = transitions = blocked = mutant = 0
    # Distinct events: authorization, cancellation, expiry, reap, trusted cleanup,
    # cancellation acknowledgement and a recorded (legacy) release. Every order.
    for events in permutations(('launch','request','expire','reap','cleanup','ack','release')):
        db = connect(); token = initialize(db)
        db.executescript(SQL['worker_launch_gate'])
        running = True; now = 0; claimed = cleaned = requested = acked = False
        for event in events:
            active = running and now < 2
            pending = claimed and not cleaned
            if event == 'launch':
                ok = active and not claimed and not requested
                assert prepare(db, token) == ok, events
                claimed |= ok
            elif event == 'request':
                ok = active and not requested
                assert execute(db, 'request_cancellation', token) == ok, events
                requested |= ok
            elif event == 'expire':
                now = 2; db.execute('UPDATE clock SET now=2')
            elif event == 'reap':
                db.execute(SQL['reap'])
                if running and not active:
                    running = False; requested = True
            elif event == 'cleanup':
                assert execute(db, 'confirm_worker_cleanup', token) == pending, events
                cleaned |= pending
            elif event == 'ack':
                ok = requested and not acked and not pending
                assert execute(db, 'ack_cancellation', token) == ok, events
                if ok:
                    acked = True; running = False
            else:
                assert execute(db, 'cancel', token) == active, events
                if active: running = False
            pending = claimed and not cleaned
            stale = running and now >= 2
            expected = not (running and not stale) and not ((requested or stale) and not acked) and not pending
            assert replacement(db, 2) == expected, (events,event)
            assert replacement(db, 3), (events,event)
            assert db.execute('SELECT count(*) FROM pending_worker').fetchone()[0] == int(pending)
            assert db.execute('SELECT count(*) FROM worker_launch_intent').fetchone()[0] == int(claimed)
            assert db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0] == int(requested and not acked)
            assert db.execute('SELECT count(*) FROM receipt').fetchone()[0] == 0
            blocked += int(pending and not expected)
            mutant += int(pending and not (running and not stale) and not ((requested or stale) and not acked))
            transitions += 1
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.close(); histories += 1
    print(dict(histories=histories, transitions=transitions, pending_worker_blocks=blocked,
               unsafe_without_worker_claim=mutant, sqlite=__import__('sqlite3').sqlite_version))


if __name__ == '__main__':
    main()
