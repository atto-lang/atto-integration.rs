"""Finite two-worker shutdown model; optional differential replay against scheduler SQL."""
from collections import deque
import sys

EVENTS = ('drain', 'expire', 'request0', 'request1', 'cleanup0', 'cleanup1', 'ack0', 'ack1', 'cancel0', 'cancel1')
INITIAL = (False, False, 3, 0, 0, 0)  # drain, expired, running, cleaned, requested, acked


def step(state, event):
    draining, expired, running, cleaned, requested, acked = state
    accepted = None
    if event == 'drain':
        draining = True
    elif event == 'expire':
        expired = True
    else:
        bit = 1 << int(event[-1])
        if event.startswith('request'):
            accepted = bool(running & bit and not expired and not requested & bit)
            if accepted:
                requested |= bit
        elif event.startswith('cleanup'):
            accepted = not bool(cleaned & bit)
            if accepted:
                cleaned |= bit
        elif event.startswith('cancel'):
            # Exercise the legacy release path even without worker cleanup evidence.
            accepted = bool(running & bit and not expired)
            if accepted:
                running &= ~bit
        else:
            accepted = bool(requested & cleaned & bit and not acked & bit)
            if accepted:
                acked |= bit
                running &= ~bit
    if draining and expired:
        requested |= running
        running = 0
    return (draining, expired, running, cleaned, requested, acked), accepted


def counts(state):
    draining, _, running, cleaned, requested, acked = state
    return (running.bit_count(), 2-cleaned.bit_count(), (requested & ~acked).bit_count()) if draining else None


def explore():
    paths = {INITIAL: ()}
    queue = deque([INITIAL])
    edges = []
    witnesses = set()
    count_witnesses = set()
    while queue:
        state = queue.popleft()
        for event in EVENTS:
            nxt, _ = step(state, event)
            edges.append((paths[state], event))
            draining, expired, running, cleaned, requested, acked = nxt
            assert not (acked & ~cleaned or acked & ~requested or acked & running)
            assert not (draining and expired and running)
            if draining:
                c = counts(nxt)
                assert (c == (0, 0, 0)) == (running == 0 and cleaned == 3 and requested == acked)
                for i in range(3):
                    if c[i]:
                        count_witnesses.add(i)
                        if all(not v for j, v in enumerate(c) if j != i):
                            witnesses.add(i)
                if counts(state) == (0, 0, 0):
                    assert c == (0, 0, 0), (state, event, nxt)
                # With explicit expiry, cleanup and acknowledgement, drain eventually completes.
                finish = nxt
                for e in ('expire', 'cleanup0', 'cleanup1', 'ack0', 'ack1'):
                    finish, _ = step(finish, e)
                assert counts(finish) == (0, 0, 0)
            if nxt not in paths:
                paths[nxt] = paths[state] + (event,)
                queue.append(nxt)
    assert count_witnesses == {0, 1, 2}, count_witnesses
    assert witnesses == {0, 1, 2}, witnesses  # each count independently prevents false quiescence
    return paths, edges


def replay_sql(edges):
    from test_worker_registry import initialize
    from test_cancellation_protocol import connect, execute
    from test_expiry_quarantine import SQL
    from test_tracked_drain import poll
    db = connect()
    token = initialize(db)
    db.executescript(SQL['worker_launch_gate'])
    other = (3, 'w', *db.execute(SQL['acquire'], (3, 'w', 2)).fetchone())
    tokens = (token, other)
    for t in tokens:
        assert execute(db, 'register_worker', t)
        assert execute(db, 'authorize_worker_launch', t)
    assert poll(db) is None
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
                name = {'request': 'request_cancellation', 'cleanup': 'confirm_worker_cleanup', 'ack': 'ack_cancellation', 'cancel': 'cancel'}[e[:-1]]
                assert execute(db, name, tokens[int(e[-1])]) == accepted, (prefix, event, e)
            assert poll(db) == counts(state), (prefix, event, e, state)
            operations += 1
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.execute('ROLLBACK TO history')
        db.execute('RELEASE history')
    db.close()
    return operations


if __name__ == '__main__':
    paths, edges = explore()
    print(dict(model_states=len(paths), model_edges=len(edges), count_omission_controls=3, quiescence_omission_controls=3))
    if '--model-only' not in sys.argv:
        print(dict(sql_replay_operations=replay_sql(edges)))
