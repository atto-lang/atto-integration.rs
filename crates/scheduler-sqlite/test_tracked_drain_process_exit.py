"""SQLite process-exit recovery, not power-loss or external-worker attestation."""
from itertools import product
from pathlib import Path
import os
import sqlite3
import subprocess
import sys
import tempfile

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
EVENTS = ('cleanup', 'ack')


def connect(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=1)
    db.execute('PRAGMA foreign_keys=ON')
    assert db.execute('PRAGMA journal_mode=WAL').fetchone()[0] == 'wal'
    db.execute('PRAGMA synchronous=FULL')
    return db


def apply(db, event, token):
    name = 'confirm_worker_cleanup' if event == 'cleanup' else 'ack_cancellation'
    try:
        return db.execute(SQL[name], token).rowcount == 1
    except sqlite3.IntegrityError:
        return False


def observe(db):
    return db.execute(SQL['tracked_drain_status']).fetchone()


def setup(db, initial):
    for name in ('schema', 'cancellation_protocol', 'worker_registry'):
        db.executescript(SQL[name])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,), (3,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",
                   [(i, i, bytes([i])*32) for i in (1, 2, 3)])
    tokens = [(i, 'w', *db.execute(SQL['acquire'], (i, 'w', 20)).fetchone()) for i in (1, 2)]
    for i, token in enumerate(tokens):
        assert db.execute(SQL['register_worker'], token).rowcount == 1
        assert db.execute(SQL['request_cancellation'], token).rowcount == 1
        if initial[i]:
            assert apply(db, 'cleanup', token)
    db.execute(SQL['drain'])
    return tokens


def child(path, event, train_id, mode, accepted):
    db = connect(path)
    token = db.execute('SELECT train_id,owner,fence,generation,manifest,nonce FROM worker_claim WHERE train_id=?',
                       (train_id,)).fetchone()
    assert token is not None
    db.execute('BEGIN IMMEDIATE')
    assert apply(db, event, token) == accepted
    if mode == 'commit':
        db.execute('COMMIT')
    elif mode == 'rollback':
        db.execute('ROLLBACK')
    else:
        assert mode == 'uncommitted' and db.in_transaction
    # Deliberately bypass Python cleanup on this isolated test subprocess.
    os._exit(71)


def main():
    histories = accepted_count = uncommitted = committed = rejected = 0
    for initial, event, i, mode in product(product((False, True), repeat=2), EVENTS, range(2),
                                          ('uncommitted', 'commit', 'rollback')):
        with tempfile.TemporaryDirectory() as directory:
            path = str(Path(directory) / 'drain.db')
            db = connect(path)
            tokens = setup(db, initial)
            before = (2, 2 - sum(initial), 2)
            assert observe(db) == before
            db.close()
            accepted = not initial[i] if event == 'cleanup' else initial[i]
            result = subprocess.run([sys.executable, __file__, 'child', path, event, str(i+1), mode,
                                     str(int(accepted))], timeout=10, check=False)
            assert result.returncode == 71, result.returncode
            db = connect(path)
            expected = list(before)
            if accepted and mode == 'commit':
                if event == 'cleanup':
                    expected[1] -= 1
                else:
                    expected[0] -= 1
                    expected[2] -= 1
            assert observe(db) == tuple(expected), (initial, event, i, mode)
            assert db.execute('PRAGMA integrity_check').fetchone() == ('ok',)
            assert not db.execute('PRAGMA foreign_key_check').fetchall()
            assert db.execute(SQL['acquire'], (3, 'w', 20)).fetchone() is None
            for token in tokens:
                apply(db, 'cleanup', token)
                apply(db, 'ack', token)
            assert observe(db) == (0, 0, 0)
            for token in tokens:
                assert not apply(db, 'cleanup', token)
                assert not apply(db, 'ack', token)
            db.close()
            histories += 1
            accepted_count += int(accepted)
            rejected += int(not accepted)
            uncommitted += int(mode == 'uncommitted')
            committed += int(mode == 'commit')
    assert (histories, accepted_count, rejected, uncommitted, committed) == (48, 24, 24, 16, 16)
    print(dict(histories=histories, accepted=accepted_count, rejected=rejected,
               uncommitted_exits=uncommitted, committed_exits=committed,
               rolled_back_exits=histories-uncommitted-committed, sqlite=sqlite3.sqlite_version))


if __name__ == '__main__':
    if len(sys.argv) == 7 and sys.argv[1] == 'child':
        child(sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5], bool(int(sys.argv[6])))
    else:
        main()
