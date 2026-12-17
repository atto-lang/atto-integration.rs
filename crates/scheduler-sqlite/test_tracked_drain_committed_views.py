"""Bounded WAL snapshot/rollback census of real scheduler SQL, not OS cleanup proof."""
from itertools import permutations, product
from pathlib import Path
import sqlite3
import tempfile

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}


def connect(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=1)
    db.execute('PRAGMA foreign_keys=ON')
    assert db.execute('PRAGMA journal_mode=WAL').fetchone()[0] == 'wal'
    return db


def write(db, name, token):
    try:
        return db.execute(SQL[name], token).rowcount == 1
    except sqlite3.IntegrityError:
        return False


def observe(db):
    return db.execute(SQL['tracked_drain_status']).fetchone()


def expected(clean, ack):
    return (2 - sum(ack), 2 - sum(clean), 2 - sum(ack))


def main():
    histories = attempts = rollbacks = denied = snapshots = 0
    for order in permutations((('cleanup', 0), ('ack', 0), ('cleanup', 1), ('ack', 1))):
        for commits in product((False, True), repeat=4):
            with tempfile.TemporaryDirectory() as directory:
                path = str(Path(directory) / 'drain.db')
                a = connect(path)
                for name in ('schema', 'cancellation_protocol', 'worker_registry'):
                    a.executescript(SQL[name])
                a.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,), (3,)])
                a.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",
                              [(i, i, bytes([i])*32) for i in (1, 2, 3)])
                tokens = [(i, 'w', *a.execute(SQL['acquire'], (i, 'w', 20)).fetchone()) for i in (1, 2)]
                for token in tokens:
                    assert write(a, 'register_worker', token)
                    assert write(a, 'request_cancellation', token)
                a.execute(SQL['drain'])
                b = connect(path)
                clean, ack = [False, False], [False, False]
                for (event, i), commit in zip(order, commits):
                    before = expected(clean, ack)
                    assert observe(a) == observe(b) == before
                    b.execute('BEGIN')
                    assert observe(b) == before
                    a.execute('BEGIN IMMEDIATE')
                    c, k = clean.copy(), ack.copy()
                    if event == 'cleanup':
                        ok = not c[i]
                        assert write(a, 'confirm_worker_cleanup', tokens[i]) == ok
                        c[i] |= ok
                    else:
                        ok = c[i] and not k[i]
                        assert write(a, 'ack_cancellation', tokens[i]) == ok
                        k[i] |= ok
                    denied += int(not ok)
                    assert observe(a) == expected(c, k)
                    assert observe(b) == before
                    a.execute('COMMIT' if commit else 'ROLLBACK')
                    if commit:
                        clean, ack = c, k
                    else:
                        rollbacks += 1
                    assert observe(b) == before
                    b.execute('COMMIT')
                    assert observe(a) == observe(b) == expected(clean, ack)
                    assert a.execute(SQL['acquire'], (3, 'w', 20)).fetchone() is None
                    attempts += 1
                    snapshots += 1
                for i in range(2):
                    if not clean[i]:
                        assert write(a, 'confirm_worker_cleanup', tokens[i])
                    if not ack[i]:
                        assert write(a, 'ack_cancellation', tokens[i])
                    assert not write(a, 'confirm_worker_cleanup', tokens[i])
                    assert not write(a, 'ack_cancellation', tokens[i])
                assert observe(a) == observe(b) == (0, 0, 0)
                assert a.execute(SQL['acquire'], (3, 'w', 20)).fetchone() is None
                assert not a.execute('PRAGMA foreign_key_check').fetchall()
                b.close()
                a.close()
                histories += 1
    assert (histories, attempts, rollbacks, snapshots) == (384, 1536, 768, 1536)
    print(dict(histories=histories, attempts=attempts, rollbacks=rollbacks,
               denied_acks=denied, reader_snapshots=snapshots, sqlite=sqlite3.sqlite_version))


if __name__ == '__main__':
    main()
