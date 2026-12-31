"""Local SQLite protocol tests, not proof of external worker cleanup."""
import itertools
import sqlite3
import tempfile
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}


def connect(path=':memory:'):
    db = sqlite3.connect(path, isolation_level=None, timeout=0.1)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    db.execute('PRAGMA synchronous=FULL')
    return db


def setup(db):
    db.executescript(SQL['schema'])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)", [(1,1,b'a'*32),(2,1,b'b'*32),(3,2,b'c'*32)])
    db.executescript(SQL['seal'])
    db.executescript(SQL['cancellation_protocol'])
    return (1,'w',*db.execute(SQL['acquire'],(1,'w',2)).fetchone())


def execute(db, name, args):
    try:
        return db.execute(SQL[name], args).rowcount == 1
    except sqlite3.IntegrityError:
        return False


def acquire(db, train):
    try:
        return db.execute(SQL['acquire'], (train,'w',2)).fetchone() is not None
    except sqlite3.IntegrityError:
        return False


def histories():
    actions = ('request','ack','tick','invalidate','reap','settle','renew','legacy_cancel')
    count = ops = blocked = 0
    db=connect(); token=setup(db)
    for n in range(5):
        for events in itertools.product(actions, repeat=n):
            db.execute('SAVEPOINT hist')
            now=0;gen=1;running=True;deadline=2;requested=acked=done=False;ready=0
            for action in events:
                active=running and deadline>now and gen==1
                if action=='request':
                    ok=active and not requested
                    assert execute(db,'request_cancellation',token)==ok
                    requested |= ok
                elif action=='ack':
                    ok=requested and not acked
                    assert execute(db,'ack_cancellation',token)==ok
                    if ok:
                        acked=True
                        if running:running=False;ready=now+1
                elif action=='tick':
                    now+=1;db.execute('UPDATE clock SET now=?',(now,))
                elif action=='invalidate':
                    gen+=1;db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
                elif action=='reap':
                    db.execute(SQL['reap'])
                    if running and not active:running=False;ready=now+1
                elif action=='settle':
                    ok=active and not requested
                    assert execute(db,'settle',(*token,'pass'))==ok
                    if ok:running=False;done=True
                elif action=='renew':
                    ok=active and not (requested and not acked) and now+3>deadline
                    assert execute(db,'renew',(*token,3))==ok
                    if ok:deadline=now+3
                else:
                    assert execute(db,'cancel',token)==active
                    if active:running=False;ready=now+1
                assert db.execute('SELECT state,ready,deadline FROM train WHERE id=1').fetchone()==('running' if running else 'done' if done else 'queued',ready,deadline if running else None),(events,action)
                assert db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0]==int(requested and not acked)
                assert db.execute('SELECT count(*) FROM cancel_ack').fetchone()[0]==int(acked)
                assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==int(done)
                db.execute('SAVEPOINT probe')
                assert acquire(db,2)==(not running and not (requested and not acked))
                blocked+=int(not running and requested and not acked)
                assert acquire(db,3)
                db.execute('ROLLBACK TO probe');db.execute('RELEASE probe')
                ops+=1
            db.execute('ROLLBACK TO hist');db.execute('RELEASE hist');count+=1
    assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()
    return count,ops,blocked


def controls():
    db=connect();token=setup(db)
    for i,v in enumerate(token):
        wrong=list(token);wrong[i]=b'z'*len(v) if isinstance(v,bytes) else 'other' if isinstance(v,str) else v+1
        assert not execute(db,'request_cancellation',wrong)
    assert execute(db,'request_cancellation',token)
    for i,v in enumerate(token):
        wrong=list(token);wrong[i]=b'z'*len(v) if isinstance(v,bytes) else 'other' if isinstance(v,str) else v+1
        assert not execute(db,'ack_cancellation',wrong)
    assert not execute(db,'settle',(*token,'pass'))
    db.execute('UPDATE clock SET now=2');db.execute(SQL['reap'])
    assert not acquire(db,2)
    db.execute('BEGIN IMMEDIATE');assert execute(db,'ack_cancellation',token);db.execute('ROLLBACK')
    assert not acquire(db,2)
    assert execute(db,'ack_cancellation',token);assert not execute(db,'ack_cancellation',token)
    assert acquire(db,2)
    assert db.execute('SELECT ready FROM train WHERE id=1').fetchone()[0]==3
    for table in ('cancel_request','cancel_ack'):
        for stmt in (f'DELETE FROM {table}',f'UPDATE {table} SET fence=2',f'INSERT OR REPLACE INTO {table} SELECT * FROM {table}'):
            try:db.execute(stmt)
            except sqlite3.IntegrityError:pass
            else:raise AssertionError(stmt)
    db.close()
    with tempfile.TemporaryDirectory() as d:
        path=str(Path(d)/'db');a=connect(path);token=setup(a);b=connect(path)
        a.execute('BEGIN IMMEDIATE');assert execute(a,'request_cancellation',token)
        try:b.execute(SQL['settle'],(*token,'pass'))
        except sqlite3.OperationalError as error:assert 'locked' in str(error).lower()
        else:raise AssertionError('writer entered transaction')
        a.execute('COMMIT');assert not execute(b,'settle',(*token,'pass'))
        a.close();b.close();b=connect(path);assert b.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0]==1
        assert execute(b,'ack_cancellation',token);assert acquire(b,2);b.close()
    return 'PASS'


if __name__=='__main__':
    count,ops,blocked=histories()
    print(dict(histories=count,operations=ops,quarantine_denials=blocked,controls=controls(),sqlite=sqlite3.sqlite_version))
