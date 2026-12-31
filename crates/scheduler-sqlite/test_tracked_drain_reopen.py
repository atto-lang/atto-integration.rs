"""Bounded WAL reopen/rollback refinement; not external worker termination evidence."""
from pathlib import Path
from tempfile import TemporaryDirectory
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_worker_registry import initialize
from test_tracked_drain import poll
from test_tracked_drain_repeated import EVENTS, INITIAL, counts, explore, step

TABLES = ('clock', 'repo', 'train', 'worker_claim', 'worker_launch_intent',
          'worker_cleanup', 'cancel_request', 'cancel_ack', 'receipt')


def snapshot(db):
    rows = tuple(tuple(db.execute('SELECT * FROM ' + table + ' ORDER BY 1,2'))
                 if table not in ('clock', 'repo') else
                 tuple(db.execute('SELECT * FROM ' + table + ' ORDER BY 1'))
                 for table in TABLES)
    marker = db.execute("SELECT sql FROM sqlite_schema WHERE name='scheduler_drain_guard'").fetchone()
    return rows, marker


def check(db, tokens, state):
    assert poll(db) == counts(state), state
    _, _, invalidated, running, cleaned, requested, acked = state
    for i, token in enumerate(tokens):
        bit = 1 << i
        train, _, fence, generation, _, _ = token
        assert db.execute("SELECT state='running' FROM train WHERE id=?", (train,)).fetchone()[0] == bool(running & bit)
        assert db.execute('SELECT generation<>? FROM repo WHERE id=?', (generation, i+1)).fetchone()[0] == bool(invalidated & bit)
        for table, mask in [('worker_cleanup', cleaned), ('cancel_request', requested), ('cancel_ack', acked)]:
            assert db.execute('SELECT count(*) FROM '+table+' WHERE train_id=? AND fence=?', (train, fence)).fetchone()[0] == bool(mask & bit)
    assert not db.execute('PRAGMA foreign_key_check').fetchall()


def apply(db, tokens, state, event):
    nxt, accepted = step(state, event)
    if event == 'drain':
        db.execute(SQL['drain'])
    elif event == 'expire':
        db.execute('UPDATE clock SET now=2')
    elif event.startswith('invalidate'):
        db.execute('UPDATE repo SET generation=generation+1 WHERE id=?', (int(event[-1])+1,))
    else:
        name = {'request': 'request_cancellation', 'cleanup': 'confirm_worker_cleanup',
                'ack': 'ack_cancellation', 'cancel': 'cancel'}[event[:-1]]
        assert execute(db, name, tokens[int(event[-1])]) == accepted, (state, event)
    check(db, tokens, nxt)
    return nxt


def main():
    paths, _ = explore()
    seed = connect()
    token = initialize(seed)
    seed.executescript(SQL['worker_launch_gate'])
    other = (3, 'w', *seed.execute(SQL['acquire'], (3, 'w', 2)).fetchone())
    tokens = (token, other)
    for t in tokens:
        assert execute(seed, 'register_worker', t)
        assert execute(seed, 'authorize_worker_launch', t)
    check(seed, tokens, INITIAL)
    replayed = rollback = committed = changed = 0
    with TemporaryDirectory() as directory:
        path = str(Path(directory) / 'queue.db')
        for expected, prefix in paths.items():
            db = connect(path)
            seed.backup(db)
            db.execute('BEGIN IMMEDIATE')
            state = INITIAL
            for event in prefix:
                state = apply(db, tokens, state, event)
                replayed += 1
            assert state == expected
            db.execute('COMMIT')
            before = snapshot(db)
            db.close()
            db = connect(path)
            check(db, tokens, expected)
            assert snapshot(db) == before
            # Prefer a state-changing edge, but exercise terminal self-loops too.
            event = next((e for e in EVENTS if step(expected, e)[0] != expected), 'drain')
            nxt = step(expected, event)[0]
            changed += int(nxt != expected)
            db.execute('BEGIN IMMEDIATE')
            assert apply(db, tokens, expected, event) == nxt
            # Closing a live transaction models rollback on connection loss;
            # it is not a power-loss or external-process cleanup test.
            db.close()
            db = connect(path)
            check(db, tokens, expected)
            assert snapshot(db) == before, (expected, event, 'rollback')
            rollback += 1
            db.execute('BEGIN IMMEDIATE')
            assert apply(db, tokens, expected, event) == nxt
            db.execute('COMMIT')
            after = snapshot(db)
            db.close()
            db = connect(path)
            check(db, tokens, nxt)
            assert snapshot(db) == after, (expected, event, 'commit')
            db.close()
            committed += 1
    seed.close()
    print(dict(reopened_states=len(paths), replayed_prefix_operations=replayed,
               rollback_controls=rollback, committed_controls=committed,
               state_changing_probes=changed))


if __name__ == '__main__':
    main()
