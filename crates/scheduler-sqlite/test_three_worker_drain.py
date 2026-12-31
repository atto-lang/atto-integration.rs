"""Three independent repositories; exhaustive finite local drain graph and SQL replay."""
from collections import deque
import sys

N = 3
EVENTS = ('drain', 'expire') + tuple((op, i) for i in range(N)
    for op in ('request', 'cleanup', 'ack', 'cancel', 'invalidate'))
INITIAL = (False, False, ((True, False, False, False, False),) * N)


def step(state, event):
    draining, expired, workers = state
    workers = list(workers)
    accepted = None
    if event == 'drain':
        draining = True
    elif event == 'expire':
        expired = True
    else:
        op, i = event
        running, cleaned, requested, acked, invalidated = workers[i]
        if op == 'invalidate':
            invalidated = True
        elif op == 'request':
            accepted = running and not expired and not invalidated and not requested
            requested = requested or accepted
        elif op == 'cleanup':
            accepted = not cleaned
            cleaned = True
        elif op == 'ack':
            accepted = requested and cleaned and not acked
            if accepted:
                running, acked = False, True
        else:
            accepted = running and not expired and not invalidated
            running = running and not accepted
        workers[i] = (running, cleaned, requested, acked, invalidated)
    if draining:
        workers = [(r and not (expired or g), c, q or (r and (expired or g)), a, g)
                   for r, c, q, a, g in workers]
    return (draining, expired, tuple(workers)), accepted


def counts(state):
    draining, _, workers = state
    if not draining:
        return None
    return tuple(map(sum, zip(*[(r, not c, q and not a) for r, c, q, a, _ in workers])))


def explore():
    paths = {INITIAL: ()}
    queue = deque([INITIAL])
    edges = []
    witnesses = set()
    isolation_checks = stale_denials = monotone_checks = 0
    while queue:
        state = queue.popleft()
        for event in EVENTS:
            nxt, accepted = step(state, event)
            edges.append((paths[state], event))
            for r, c, q, a, g in nxt[2]:
                assert not a or (c and q and not r)
                assert not (nxt[0] and (nxt[1] or g) and r)
            if isinstance(event, tuple):
                op, i = event
                if op == 'invalidate':
                    assert all(state[2][j] == nxt[2][j] for j in range(N) if j != i)
                    isolation_checks += 1
                if op in ('request', 'cancel') and state[2][i][4]:
                    assert accepted is False
                    stale_denials += 1
            c = counts(nxt)
            if c is not None:
                if counts(state) == (0, 0, 0):
                    assert c == (0, 0, 0)
                    monotone_checks += 1
                if sum(v != 0 for v in c) == 1:
                    witnesses.add(next(i for i, v in enumerate(c) if v))
                finish, _ = step(nxt, 'expire')
                for i in range(N):
                    finish, _ = step(finish, ('cleanup', i))
                    finish, _ = step(finish, ('ack', i))
                assert counts(finish) == (0, 0, 0)
            if nxt not in paths:
                paths[nxt] = paths[state] + (event,)
                queue.append(nxt)
    assert witnesses == {0, 1, 2}
    assert isolation_checks and stale_denials and monotone_checks
    print(dict(isolation_checks=isolation_checks, stale_denials=stale_denials,
               monotone_checks=monotone_checks), flush=True)
    return paths, edges


def replay(edges):
    from test_cancellation_protocol import connect, execute, SQL
    from test_expiry_quarantine import install
    from test_tracked_drain import poll
    db = connect()
    db.executescript(SQL['schema'])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(i,) for i in range(1, N+1)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",
                   [(i, i, bytes([i])*32) for i in range(1, N+1)])
    db.executescript(SQL['seal'])
    db.executescript(SQL['cancellation_protocol'])
    install(db)
    db.executescript(SQL['worker_registry'])
    db.executescript(SQL['worker_launch_gate'])
    tokens = [(i, 'w', *db.execute(SQL['acquire'], (i, 'w', 2)).fetchone()) for i in range(1, N+1)]
    for t in tokens:
        assert execute(db, 'register_worker', t)
        assert execute(db, 'authorize_worker_launch', t)
    operations = 0
    for prefix, event in edges:
        db.execute('SAVEPOINT history')
        state = INITIAL
        for e in (*prefix, event):
            state, accepted = step(state, e)
            if e == 'drain':
                db.execute(SQL['drain'])
            elif e == 'expire':
                db.execute('UPDATE clock SET now=2')
            else:
                op, i = e
                if op == 'invalidate':
                    db.execute('UPDATE repo SET generation=generation+1 WHERE id=?', (i+1,))
                else:
                    name = {'request': 'request_cancellation', 'cleanup': 'confirm_worker_cleanup',
                            'ack': 'ack_cancellation', 'cancel': 'cancel'}[op]
                    assert execute(db, name, tokens[i]) == accepted, (prefix, event, e)
            assert poll(db) == counts(state), (prefix, event, e, state)
            # Check identity-specific state as well as aggregate drain counts.
            running = {i for i, in db.execute("SELECT id FROM train WHERE state='running'")}
            pending = {i for i, in db.execute('SELECT train_id FROM pending_worker')}
            cancellations = {i for i, in db.execute('SELECT train_id FROM pending_cancellation')}
            invalidated = {i for i, in db.execute('SELECT id FROM repo WHERE generation<>1')}
            assert running == {i for i, (r, c, q, a, g) in enumerate(state[2], 1) if r}
            assert pending == {i for i, (r, c, q, a, g) in enumerate(state[2], 1) if not c}
            assert cancellations == {i for i, (r, c, q, a, g) in enumerate(state[2], 1) if q and not a}
            assert invalidated == {i for i, (r, c, q, a, g) in enumerate(state[2], 1) if g}
            operations += 1
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.execute('ROLLBACK TO history')
        db.execute('RELEASE history')
    db.close()
    return operations


if __name__ == '__main__':
    paths, edges = explore()
    print(dict(states=len(paths), edges=len(edges), omission_controls=3), flush=True)
    if '--model-only' not in sys.argv:
        print(dict(sql_operations=replay(edges)))
