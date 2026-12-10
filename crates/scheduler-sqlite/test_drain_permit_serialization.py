"""Two-connection WAL serialization of drain, launch and no-permit retirement.

Tests SQL and durable journal state, not physical process termination or Rust.
"""
import sqlite3
import tempfile
from itertools import product
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
MARK = "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')"


def connect(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=0.01)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    return db


def setup(db):
    db.executescript(SQL['schema'])
    db.execute('INSERT INTO repo VALUES(1,1)')
    db.execute("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(1,1,?,'queued',0,0,0)", (b'a'*32,))
    for name in ('seal','cancellation_protocol','expiry_quarantine','worker_registry','worker_launch_gate'):
        db.executescript(SQL[name])
    token = (1, 'worker', *db.execute(SQL['acquire'], (1,'worker',2)).fetchone())
    assert execute(db, 'register_worker', token)
    return token


def execute(db, name, token):
    return db.execute(SQL[name], token).rowcount == 1


def journal(db):
    return (db.execute(MARK).fetchone()[0],
            db.execute('SELECT count(*) FROM worker_launch_intent').fetchone()[0],
            db.execute('SELECT count(*) FROM worker_cleanup').fetchone()[0])


def operation(db, kind, token):
    if kind == 'authorize':
        return execute(db, 'authorize_worker_launch', token)
    db.execute(SQL['drain'])
    return execute(db, 'abandon_unpermitted_worker', token)


def scenario(first, commit, reverse, stale):
    with tempfile.TemporaryDirectory() as tmp:
        path = str(Path(tmp)/'scheduler.db')
        a = connect(path); token = setup(a); b = connect(path)
        writer, peer = (b,a) if reverse else (a,b)
        second = 'retire' if first == 'authorize' else 'authorize'
        writer.execute('BEGIN IMMEDIATE')
        assert operation(writer, first, token)
        assert journal(peer) == (0,0,0)
        try:
            peer.execute('BEGIN IMMEDIATE')
        except sqlite3.OperationalError as error:
            assert 'locked' in str(error).lower(), error
        else:
            peer.execute('ROLLBACK')
            raise AssertionError('second writer entered uncommitted transaction')
        writer.execute('COMMIT' if commit else 'ROLLBACK')
        peer.execute('BEGIN IMMEDIATE')
        assert operation(peer, second, token) == (not commit)
        peer.execute('COMMIT')
        # A rolled-back drain must not permanently deny the subsequent permit.
        # A rolled-back permit must not permanently prevent retirement.
        permitted = (first == 'authorize') == commit
        peer.execute(SQL['drain'])
        assert journal(peer) == (1,int(permitted),int(not permitted))
        if stale in ('expiry','both'):
            peer.execute('UPDATE clock SET now=2')
        if stale in ('generation','both'):
            peer.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
        peer.execute(SQL['reap'])
        assert not execute(peer, 'authorize_worker_launch', token)
        assert not execute(peer, 'abandon_unpermitted_worker', token)
        assert journal(peer) == (1,int(permitted),int(not permitted))
        counts = (int(stale == 'none'),int(permitted),int(stale != 'none'))
        assert peer.execute(SQL['tracked_drain_status']).fetchone() == counts
        assert not peer.execute('PRAGMA foreign_key_check').fetchall()
        a.close(); b.close()
        db = connect(path)
        try:
            assert journal(db) == (1,int(permitted),int(not permitted))
            assert db.execute(SQL['tracked_drain_status']).fetchone() == counts
            assert not execute(db, 'authorize_worker_launch', token)
            assert not execute(db, 'abandon_unpermitted_worker', token)
        finally:
            db.close()


if __name__ == '__main__':
    cases = list(product(('authorize','retire'), (False,True), (False,True), ('none','expiry','generation','both')))
    for case in cases:
        scenario(*case)
    print(dict(sqlite=sqlite3.sqlite_version, serialization_cases=len(cases), writer_lock_denials=len(cases), durable_reopen_checks=len(cases)))
