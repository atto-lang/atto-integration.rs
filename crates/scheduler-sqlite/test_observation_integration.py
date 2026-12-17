"""Exact scheduler SQL integration tests; no authenticated evidence or Rust execution."""
import itertools
import sqlite3
import tempfile
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
KEY = tuple(bytes([i+1]) * (20 if i < 2 else 32) for i in range(9))
STATES = ('PASS', 'FAIL', 'NOT_EXECUTED', 'PENDING', 'REVOKED')


def connect(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=5)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    db.execute('PRAGMA synchronous=FULL')
    return db


def setup(db):
    db.executescript(SQL['schema'])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)", [(1,1,b'a'*32), (2,2,b'b'*32)])
    db.executescript(SQL['seal'])
    db.executescript(SQL['cache_observation'])


def acquire(db, train=1):
    db.execute('BEGIN IMMEDIATE')
    db.execute(SQL['reap'])
    token = db.execute(SQL['acquire'], (train, 'w', 3)).fetchone()
    db.execute('COMMIT')
    return token


def append(db, run, seq, attempt, status, generation=1):
    args = (1,generation,b'a'*32,run,attempt,seq,*KEY,status,1,1,1)
    db.execute('INSERT INTO scheduler_observation VALUES ('+','.join('?' for _ in args)+')', args)


def lookup(db, token, run, attempt=1, seq=1):
    args = (1,'w',*token,1,token[1],token[2],run,attempt,seq,*KEY,1,1,1)
    return bool(db.execute(SQL['lookup_observation'],args).fetchone()[0])


def histories():
    db = connect(':memory:')
    setup(db)
    token = acquire(db)
    accepted = count = 0
    for events in itertools.product(itertools.product((1,2),STATES), repeat=3):
        for order in itertools.permutations(range(3)):
            db.execute('SAVEPOINT history')
            for i in order:
                attempt,status = events[i]
                append(db,1,i+1,attempt,status)
            attempt,status = events[-1]
            expected = status=='PASS' and attempt==max(a for a,_ in events) and not any(a==attempt and s in ('FAIL','NOT_EXECUTED','REVOKED') for a,s in events)
            assert lookup(db,token,1,attempt,3)==expected,(events,order)
            assert not lookup(db,token,1,events[0][0],1)
            assert not lookup(db,token,1,events[1][0],2)
            accepted += expected
            count += 1
            db.execute('ROLLBACK TO history')
            db.execute('RELEASE history')
    assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==0
    assert not db.execute('PRAGMA foreign_key_check').fetchall()
    db.close()
    return count,accepted


def snapshot_and_retry():
    with tempfile.TemporaryDirectory() as directory:
        path = str(Path(directory)/'queue.db')
        a,b = connect(path),connect(path)
        setup(a)
        token=acquire(a)
        append(a,1,1,1,'PASS')
        a.execute('BEGIN')
        assert lookup(a,token,1)
        b.execute('BEGIN IMMEDIATE')
        append(b,1,2,1,'REVOKED')
        b.execute('COMMIT')
        # An already pinned reader snapshot is not a freshness guarantee.
        assert lookup(a,token,1)
        a.execute('COMMIT')
        assert not lookup(a,token,1)
        append(a,2,1,1,'PASS')
        b.execute('BEGIN IMMEDIATE')
        b.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
        assert lookup(a,token,2) # uncommitted changes are invisible
        b.execute('ROLLBACK')
        assert lookup(a,token,2)
        b.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
        assert not lookup(a,token,2)
        assert acquire(a) is None
        a.execute('UPDATE clock SET now=1')
        fresh=acquire(a)
        assert fresh and fresh[1]==2
        assert not lookup(a,fresh,2)
        append(a,3,1,1,'PASS',generation=2)
        assert lookup(a,fresh,3)
        assert not lookup(a,token,3)
        a.execute(SQL['settle'],(1,'w',*fresh,'infra'))
        assert not lookup(a,fresh,3)
        a.execute('UPDATE clock SET now=3')
        retry=acquire(a)
        assert retry and retry[1]==2
        assert lookup(a,retry,3)
        # Late revocation is recorded without a worker lease.
        a.execute('UPDATE clock SET now=6')
        assert not lookup(a,retry,3)
        append(b,3,2,1,'REVOKED',generation=2)
        assert not lookup(a,retry,3)
        assert a.execute('SELECT count(*) FROM receipt').fetchone()[0]==1
        assert not a.execute('PRAGMA foreign_key_check').fetchall()
        a.close(); b.close()


if __name__=='__main__':
    count,accepted=histories()
    snapshot_and_retry()
    print(dict(histories=count,accepted=accepted,rejected=count-accepted,lookup_checks=count*3,wal_snapshot_and_retry='PASS',sqlite=sqlite3.sqlite_version))
