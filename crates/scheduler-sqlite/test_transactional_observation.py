"""Fixture-only atomicity tests. Never a production qualification or promotion gate."""
import itertools
import sqlite3
import tempfile
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
KEY = tuple(bytes([i + 1]) * (20 if i < 2 else 32) for i in range(9))
STATES = ('PASS', 'FAIL', 'NOT_EXECUTED', 'PENDING', 'REVOKED')


def connect(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=0.1)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    db.execute('PRAGMA synchronous=FULL')
    return db


def setup(db):
    db.executescript(SQL['schema'])
    db.execute('INSERT INTO repo VALUES(1,1)')
    db.execute("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(1,1,?,'queued',0,0,0)", (b'a'*32,))
    db.executescript(SQL['seal'])
    db.executescript(SQL['cache_observation'])
    return db.execute(SQL['acquire'], (1, 'w', 3)).fetchone()


def append(db, seq, attempt, status):
    args = (1, 1, b'a'*32, 1, attempt, seq, *KEY, status, 1, 1, 1)
    db.execute('INSERT INTO scheduler_observation VALUES ('+','.join('?' for _ in args)+')', args)


def expected_args(token, attempt=1, seq=1):
    return (1, 'w', *token, 1, token[1], token[2], 1, attempt, seq, *KEY, 1, 1, 1)


def lookup(db, args):
    return bool(db.execute(SQL['lookup_observation'], args).fetchone()[0])


def fixture_transaction(db, token, args, *, abort=False):
    # Only a test of the local write transaction; caller-supplied PASS is not authenticated.
    # The existing fixture API remains unchanged. Never call from production code.
    db.execute('BEGIN IMMEDIATE')
    try:
        if not lookup(db, args):
            db.execute('ROLLBACK')
            return False
        assert args[:6] == (1, 'w', *token)
        db.execute(SQL['settle'], (1, 'w', *token, 'pass'))
        if abort:
            db.execute('ROLLBACK')
            return False
        db.execute('COMMIT')
        return True
    except BaseException:
        db.execute('ROLLBACK')
        raise


def state(db):
    return (db.execute('SELECT state FROM train').fetchone()[0],
            db.execute('SELECT count(*) FROM receipt').fetchone()[0])


def histories():
    accepted = rejected = 0
    for events in itertools.product(itertools.product((1, 2), STATES), repeat=3):
        db = connect(':memory:')
        try:
            token = setup(db)
            for i in (2, 0, 1):
                append(db, i+1, *events[i])
            attempt, status = events[-1]
            expected = (status == 'PASS' and attempt == max(a for a, _ in events)
                        and not any(a == attempt and s in ('FAIL','NOT_EXECUTED','REVOKED') for a,s in events))
            actual = fixture_transaction(db, token, expected_args(token, attempt, 3))
            assert actual == expected, events
            assert state(db) == (('done',1) if expected else ('running',0))
            assert not fixture_transaction(db, token, expected_args(token, attempt, 3))
            assert not db.execute('PRAGMA foreign_key_check').fetchall()
            accepted += actual
            rejected += not actual
        finally:
            db.close()
    return accepted, rejected


def controls():
    count = 0
    for i in range(24):
        db = connect(':memory:')
        token = setup(db)
        append(db,1,1,'PASS')
        args = list(expected_args(token))
        value = args[i]
        args[i] = (b'z'*len(value) if isinstance(value,bytes) else
                   'other' if isinstance(value,str) else value+1)
        assert not fixture_transaction(db, token, tuple(args)), i
        assert state(db) == ('running',0)
        count += 1
        db.close()
    for action in ('expire','invalidate','rollback'):
        db = connect(':memory:')
        token = setup(db)
        append(db,1,1,'PASS')
        if action == 'expire':
            db.execute('UPDATE clock SET now=3')
        elif action == 'invalidate':
            db.execute('UPDATE repo SET generation=2')
        assert not fixture_transaction(db, token, expected_args(token), abort=action=='rollback')
        assert state(db) == ('running',0)
        if action == 'rollback':
            assert fixture_transaction(db, token, expected_args(token))
        db.close()
    return count


def serialization():
    for first in ('revoke','settle'):
        with tempfile.TemporaryDirectory() as directory:
            path = str(Path(directory)/'db.sqlite')
            a,b = connect(path),connect(path)
            token = setup(a)
            append(a,1,1,'PASS')
            args = expected_args(token)
            if first == 'revoke':
                a.execute('BEGIN')
                assert lookup(a,args)
                append(b,2,1,'REVOKED')
                assert lookup(a,args)  # stale snapshot is expected, never authorization
                a.execute('COMMIT')
                assert not fixture_transaction(a,token,args)
                assert state(a) == ('running',0)
            else:
                a.execute('BEGIN IMMEDIATE')
                assert lookup(a,args)
                try:
                    append(b,2,1,'REVOKED')
                except sqlite3.OperationalError as error:
                    assert 'locked' in str(error).lower(), error
                else:
                    raise AssertionError('concurrent writer entered transaction')
                a.execute(SQL['settle'],(1,'w',*token,'pass'))
                a.execute('COMMIT')
                append(b,2,1,'REVOKED')
                assert not lookup(b,args)
                # Later revocation is retained; it does not retroactively undo a local fixture result.
                assert state(b) == ('done',1)
                assert b.execute('SELECT count(*) FROM scheduler_observation').fetchone()[0] == 2
            a.close(); b.close()


if __name__ == '__main__':
    accepted,rejected = histories()
    controls_count = controls()
    serialization()
    print(dict(histories=accepted+rejected, accepted=accepted, rejected=rejected,
               replay_checks=accepted+rejected, identity_controls=controls_count,
               expiry_invalidation_rollback='PASS', wal_serialization='PASS', sqlite=sqlite3.sqlite_version))
