"""Bounded two-worker drain accounting, not proof of external process exit."""
from itertools import permutations
from test_worker_registry import initialize
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL

CHECK = SQL['tracked_drain_schema']


def poll(db):
    db.execute('SAVEPOINT tracked_drain')
    if not db.execute(CHECK).fetchone()[0]:
        db.execute('ROLLBACK TO tracked_drain'); db.execute('RELEASE tracked_drain')
        return None
    db.execute(SQL['reap'])
    counts = db.execute(SQL['tracked_drain_status']).fetchone()
    db.execute('RELEASE tracked_drain')
    return counts


def main():
    db = connect(); token = initialize(db)
    db.executescript(SQL['worker_launch_gate'])
    other = (3,'w',*db.execute(SQL['acquire'],(3,'w',2)).fetchone())
    tokens = [token, other]
    for t in tokens:
        assert execute(db,'register_worker',t)
        assert execute(db,'authorize_worker_launch',t)
    assert poll(db) is None
    histories = operations = polls = false_zeros = 0
    for events in permutations(('drain','expire','request0','cleanup0','ack0','cleanup1','ack1')):
        db.execute('SAVEPOINT history')
        running = [True,True]; cleaned = [False,False]
        requested = [False,False]; acked = [False,False]
        draining = expired = False
        for event in events:
            if event == 'drain':
                db.execute(SQL['drain']); draining = True
            elif event == 'expire':
                db.execute('UPDATE clock SET now=2'); expired = True
            elif event == 'request0':
                ok = running[0] and not expired and not requested[0]
                assert execute(db,'request_cancellation',tokens[0]) == ok
                requested[0] |= ok
            elif event.startswith('cleanup'):
                i = int(event[-1]); assert execute(db,'confirm_worker_cleanup',tokens[i]); cleaned[i] = True
            else:
                i = int(event[-1]); ok = requested[i] and cleaned[i] and not acked[i]
                assert execute(db,'ack_cancellation',tokens[i]) == ok
                if ok: acked[i] = True; running[i] = False
            actual = poll(db)
            if draining:
                for i in range(2):
                    if running[i] and expired:
                        running[i] = False; requested[i] = True
                expected = (sum(running), sum(not c for c in cleaned), sum(r and not a for r,a in zip(requested,acked)))
                assert actual == expected,(events,event,actual,expected)
                false_zeros += int(actual[0] == 0 and any(actual[1:]))
                polls += 1
            else:
                assert actual is None
            operations += 1
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.execute('ROLLBACK TO history'); db.execute('RELEASE history'); histories += 1
    # Incomplete optional schema is not interpreted as zero debt.
    missing = connect(); initialize(missing); missing.execute(SQL['drain']); assert poll(missing) is None; missing.close()
    db.close()
    print(dict(histories=histories,transitions=operations,tracked_polls=polls,lease_only_false_zeros=false_zeros))


def schema_controls():
    """Each real optional trigger is required; failed polls must not reap."""
    db = connect(); token = initialize(db)
    db.executescript(SQL['worker_launch_gate'])
    assert execute(db, 'register_worker', token)
    db.execute(SQL['drain'])
    assert poll(db) == (1, 1, 0)
    names = (
        'scheduler_drain_guard',
        'cancel_request_guard',
        'cancel_ack_guard',
        'cancel_request_no_update',
        'cancel_request_no_delete',
        'cancel_ack_no_update',
        'cancel_ack_no_delete',
        'cancel_quarantine',
        'cancel_receipt_guard',
        'cancel_ack_release',
        'quarantine_stale_release',
        'worker_claim_guard',
        'worker_cleanup_guard',
        'worker_claim_no_update',
        'worker_claim_no_delete',
        'worker_cleanup_no_update',
        'worker_cleanup_no_delete',
        'worker_replacement_guard',
        'worker_receipt_guard',
        'worker_ack_guard',
        'worker_launch_intent_guard',
        'worker_launch_intent_no_update',
        'worker_launch_intent_no_delete',
    )
    for name in names:
        db.execute('SAVEPOINT missing_guard')
        db.execute('DROP TRIGGER ' + name)
        db.execute('UPDATE clock SET now=2')
        assert poll(db) is None, name
        assert db.execute(SQL['tracked_drain_status']).fetchone() == (1, 1, 0), name
        db.execute('ROLLBACK TO missing_guard')
        db.execute('RELEASE missing_guard')
        assert poll(db) == (1, 1, 0), name
    db.close()
    print(dict(missing_real_trigger_controls=len(names)))


if __name__ == '__main__':
    main()
    schema_controls()
