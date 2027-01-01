"""Process-death WAL regression for permit versus no-permit retirement.

SIGKILL a local fixture subprocess at explicit transaction boundaries. This
checks SQLite recovery, not power loss, an actual actor, or the Rust wrapper.
"""
import os
import signal
import sqlite3
import subprocess
import sys
import tempfile
from itertools import product
from pathlib import Path
from test_drain_permit_serialization import SQL, connect, setup, execute, journal, operation


def child(path, first, committed):
    db = connect(path)
    db.execute('PRAGMA synchronous=FULL')
    token = db.execute('SELECT id,owner,fence,lease_gen,manifest,lease_nonce FROM train WHERE id=1').fetchone()
    db.execute('BEGIN IMMEDIATE')
    assert operation(db, first, token)
    if committed:
        db.execute('COMMIT')
    print('transaction-boundary-reached', flush=True)
    os.kill(os.getpid(), signal.SIGKILL)
    raise AssertionError('SIGKILL returned')


def scenario(first, committed, stale):
    with tempfile.TemporaryDirectory() as tmp:
        path = str(Path(tmp)/'scheduler.db')
        seed = connect(path)
        token = setup(seed)
        assert journal(seed) == (0,0,0)
        # Keep an independent connection open, then recover after the child dies.
        result = subprocess.run([sys.executable, str(Path(__file__).resolve()),
                                 '--child', path, first, str(int(committed))],
                                capture_output=True, text=True, timeout=15)
        assert result.returncode == -signal.SIGKILL, result
        assert result.stdout == 'transaction-boundary-reached\n', result
        assert not result.stderr, result.stderr
        expected = ((0,1,0) if first == 'authorize' else (1,0,1)) if committed else (0,0,0)
        assert journal(seed) == expected
        seed.close()
        db = connect(path)
        assert journal(db) == expected
        db.execute('BEGIN IMMEDIATE')
        second = 'retire' if first == 'authorize' else 'authorize'
        assert operation(db, second, token) == (not committed)
        db.execute('COMMIT')
        permitted = (first == 'authorize') == committed
        db.execute(SQL['drain'])
        if stale in ('expiry','both'):
            db.execute('UPDATE clock SET now=2')
        if stale in ('generation','both'):
            db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
        db.execute(SQL['reap'])
        counts = (int(stale == 'none'),int(permitted),int(stale != 'none'))
        assert journal(db) == (1,int(permitted),int(not permitted))
        assert db.execute(SQL['tracked_drain_status']).fetchone() == counts
        assert not execute(db, 'authorize_worker_launch', token)
        assert not execute(db, 'abandon_unpermitted_worker', token)
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        assert db.execute('PRAGMA integrity_check').fetchone() == ('ok',)
        db.close()
        db = connect(path)
        try:
            assert journal(db) == (1,int(permitted),int(not permitted))
            assert db.execute(SQL['tracked_drain_status']).fetchone() == counts
        finally:
            db.close()


if __name__ == '__main__':
    if len(sys.argv) > 1:
        assert len(sys.argv) == 5 and sys.argv[1] == '--child'
        child(sys.argv[2], sys.argv[3], sys.argv[4] == '1')
    else:
        cases = list(product(('authorize','retire'), (False,True), ('none','expiry','generation','both')))
        for case in cases:
            scenario(*case)
        print(dict(sqlite=sqlite3.sqlite_version, crash_cases=len(cases),
                   committed_survive=len(cases)//2, uncommitted_rollback=len(cases)//2,
                   integrity_checks=len(cases), durable_reopens=len(cases)))
