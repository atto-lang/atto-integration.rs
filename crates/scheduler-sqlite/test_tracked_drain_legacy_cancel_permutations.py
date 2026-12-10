"""Three registered workers: all orders of legacy cancellation and cleanup."""
from itertools import permutations
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL, install
from test_tracked_drain import poll


def main():
    db = connect()
    db.executescript(SQL['schema'])
    for i in range(1, 4):
        db.execute('INSERT INTO repo VALUES(?,1)', (i,))
        db.execute("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)", (i,i,bytes([i])*32))
    db.executescript(SQL['seal'])
    db.executescript(SQL['cancellation_protocol'])
    install(db)
    db.executescript(SQL['worker_registry'])
    db.executescript(SQL['worker_launch_gate'])
    tokens = []
    for i in range(1, 4):
        token = (i, 'w', *db.execute(SQL['acquire'], (i, 'w', 2)).fetchone())
        tokens.append(token)
        assert execute(db, 'register_worker', token)
        assert execute(db, 'authorize_worker_launch', token)
    db.execute(SQL['drain'])
    assert poll(db) == (3, 3, 0)
    histories = operations = duplicates = worker_only = 0
    for order in permutations((op, i) for op in ('cancel', 'confirm_worker_cleanup') for i in range(3)):
        db.execute('SAVEPOINT history')
        running = set(range(3))
        pending = set(running)
        for op, i in order:
            assert execute(db, op, tokens[i])
            (running if op == 'cancel' else pending).remove(i)
            actual = poll(db)
            assert actual == (len(running), len(pending), 0), (order, op, i, actual)
            assert not execute(db, op, tokens[i])
            assert poll(db) == actual
            duplicates += 1
            worker_only += int(not running and bool(pending))
            operations += 1
        assert poll(db) == (0, 0, 0)
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.execute('ROLLBACK TO history')
        db.execute('RELEASE history')
        histories += 1
    assert (histories, operations, duplicates, worker_only) == (720, 4320, 4320, 540)
    db.close()
    print(dict(histories=histories, operations=operations, duplicate_rejections=duplicates, worker_only_observations=worker_only))


if __name__ == '__main__':
    main()
