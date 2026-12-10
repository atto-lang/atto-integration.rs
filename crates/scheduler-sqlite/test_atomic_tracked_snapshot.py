"""SQLite replay of atomic tracked drain; not Rust or process-exit proof."""
import sqlite3
import tempfile
from itertools import product
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
CHECK = "SELECT count(*)=5 FROM sqlite_schema WHERE type='trigger' AND name IN ('scheduler_drain_guard','cancel_quarantine','quarantine_stale_release','worker_replacement_guard','worker_launch_intent_guard')"
MARK = "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')"


def connect(path=':memory:'):
    db = sqlite3.connect(path, isolation_level=None, timeout=0.01)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    return db


def setup(db, states):
    db.executescript(SQL['schema'])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(i,) for i in range(1, len(states)+2)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)", [(i,i,bytes([i])*32) for i in range(1, len(states)+2)])
    for name in ('seal','cancellation_protocol','expiry_quarantine','worker_registry','worker_launch_gate'):
        db.executescript(SQL[name])
    for i, state in enumerate(states, 1):
        if state == 'idle':
            continue
        token = (i, 'w', *db.execute(SQL['acquire'], (i,'w',2)).fetchone())
        if state in ('worker','both','released','cleaned'):
            assert db.execute(SQL['register_worker'], token).rowcount == 1
            assert db.execute(SQL['authorize_worker_launch'], token).rowcount == 1
        if state in ('cancel','both','cleaned'):
            assert db.execute(SQL['request_cancellation'], token).rowcount == 1
        if state == 'released':
            assert db.execute(SQL['cancel'], token).rowcount == 1
        if state == 'cleaned':
            assert db.execute(SQL['confirm_worker_cleanup'], token).rowcount == 1
    return len(states)+1


def snapshot(db, begin=True, observe=None):
    db.execute('BEGIN IMMEDIATE')
    try:
        if begin:
            db.execute(SQL['drain'])  # executescript would implicitly commit
        if not db.execute(CHECK).fetchone()[0]:
            raise ValueError('incomplete tracking')
        db.execute(SQL['reap'])
        result = db.execute(SQL['tracked_drain_status']).fetchone()
        if observe is not None:
            observe(result)
        db.execute('COMMIT')
        return result
    except BaseException:
        db.execute('ROLLBACK')
        raise


def expected(states, expired):
    running = sum(s not in ('idle','released') for s in states)
    workers = sum(s in ('worker','both','released') for s in states)
    cancellations = sum(s in ('cancel','both','cleaned') for s in states)
    return (0 if expired else running, workers, running if expired else cancellations)


def census():
    cases = 0
    for states in product(('idle','lease','worker','cancel','both','released','cleaned'), repeat=3):
        for expired in (False, True):
            db = connect(); spare = setup(db, states)
            if expired:
                db.execute('UPDATE clock SET now=2')
            want = expected(states, expired)
            assert snapshot(db) == want, (states, expired, want)
            assert db.execute(SQL['acquire'], (spare,'w',2)).fetchone() is None
            assert snapshot(db, False) == want
            assert snapshot(db) == want
            assert not db.execute('PRAGMA foreign_key_check').fetchall()
            cases += 1
            db.close()
    return cases


def controls():
    for trigger in ('cancel_quarantine','quarantine_stale_release','worker_replacement_guard','worker_launch_intent_guard'):
        db = connect(); setup(db, ('lease',)); db.execute('DROP TRIGGER '+trigger)
        db.execute('UPDATE clock SET now=2')
        try:
            snapshot(db)
        except ValueError:
            pass
        else:
            raise AssertionError(trigger)
        assert not db.execute(MARK).fetchone()[0]
        assert db.execute("SELECT state FROM train WHERE id=1").fetchone()[0] == 'running'
        db.close()
    for fail in ('reap','snapshot'):
        db = connect(); setup(db, ('worker',)); db.execute('UPDATE clock SET now=2')
        if fail == 'reap':
            db.execute("CREATE TRIGGER injected_failure BEFORE UPDATE ON train BEGIN SELECT RAISE(ABORT,'injected'); END")
        else:
            db.execute('DROP VIEW pending_worker')
        try:
            snapshot(db)
        except sqlite3.Error:
            pass
        else:
            raise AssertionError(fail)
        assert not db.execute(MARK).fetchone()[0]
        assert db.execute("SELECT state FROM train WHERE id=1").fetchone()[0] == 'running'
        assert db.execute('SELECT count(*) FROM cancel_request').fetchone()[0] == 0
        db.close()
    with tempfile.TemporaryDirectory() as d:
        path = str(Path(d)/'drain.db'); a = connect(path); spare = setup(a, ('worker',)); b = connect(path)
        a.execute('UPDATE clock SET now=2')
        def observe(result):
            assert result == (0,1,1)
            assert not b.execute(MARK).fetchone()[0]
            assert b.execute("SELECT state FROM train WHERE id=1").fetchone()[0] == 'running'
            try:
                b.execute(SQL['acquire'], (spare,'w',2))
            except sqlite3.OperationalError as exc:
                assert 'locked' in str(exc).lower()
            else:
                raise AssertionError('concurrent writer entered snapshot')
        assert snapshot(a, observe=observe) == (0,1,1)
        assert b.execute(MARK).fetchone()[0]
        assert b.execute(SQL['tracked_drain_status']).fetchone() == (0,1,1)
        assert b.execute(SQL['acquire'], (spare,'w',2)).fetchone() is None
        a.close(); b.close(); b = connect(path)
        assert snapshot(b, False) == (0,1,1)
        b.close()
    return 7


if __name__ == '__main__':
    print(dict(sqlite=sqlite3.sqlite_version, snapshots=census(), rollback_and_isolation_controls=controls()))
