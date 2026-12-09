"""Exact scheduler SQL tests. No native Rust or remote worker termination claim."""
import itertools
import sqlite3
import tempfile
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
MARK = "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')"


def connect(path=':memory:'):
    db = sqlite3.connect(path, isolation_level=None, timeout=0.1)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    db.execute('PRAGMA synchronous=FULL')
    return db


def setup(db):
    db.executescript(SQL['schema'])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)", [(1,1,b'a'*32), (2,2,b'b'*32)])
    db.executescript(SQL['seal'])


def acquire(db, train):
    db.execute('SAVEPOINT acquire')
    db.execute(SQL['reap'])
    token = db.execute(SQL['acquire'], (train,'w',2)).fetchone()
    db.execute('RELEASE acquire')
    return token


def drain(db):
    db.execute('SAVEPOINT drain')
    db.execute(SQL['drain'])
    db.execute(SQL['reap'])
    count = db.execute("SELECT count(*) FROM train WHERE state='running'").fetchone()[0]
    db.execute('RELEASE drain')
    return count


def state(db):
    return db.execute('SELECT id,state,attempts,ready,fence,owner,deadline,lease_gen FROM train ORDER BY id').fetchall()


def histories():
    db=connect();setup(db)
    actions=('drain','tick','acquire1','acquire2','renew1','cancel1','pass1','invalidate','reap')
    histories=operations=drain_denials=stale_cancels=0
    for n in range(5):
        for history in itertools.product(actions,repeat=n):
            db.execute('SAVEPOINT hist')
            now=0;gen=[0,1,1];stopped=False;tokens={};receipts=0
            m={i:[i,'queued',0,0,0,None,None,None] for i in (1,2)}
            def release(r):
                r[1]='exhausted' if r[2]==3 else 'queued';r[3]=now+2**(r[2]-1);r[5:]=[None,None,None]
            def reap():
                for i,r in m.items():
                    if r[1]=='running' and (r[6]<=now or r[7]!=gen[i]):release(r)
            for action in history:
                if action=='tick':
                    now+=1;db.execute('UPDATE clock SET now=?',(now,))
                elif action=='invalidate':
                    gen[1]+=1;db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
                elif action=='reap':
                    reap();db.execute(SQL['reap'])
                elif action=='drain':
                    stopped=True;reap();assert drain(db)==sum(r[1]=='running' for r in m.values())
                elif action.startswith('acquire'):
                    i=int(action[-1]);r=m[i];reap()
                    possible=r[1]=='queued' and r[2]<3 and r[3]<=now
                    drain_denials+=int(stopped and possible)
                    ok=possible and not stopped
                    token=acquire(db,i);assert (token is not None)==ok,(history,action)
                    if ok:
                        r[1]='running';r[2]+=1;r[4]+=1;r[5:]=['w',now+2,gen[i]]
                        assert token[:3]==(r[4],r[7],bytes([96+i])*32);tokens[i]=token
                else:
                    i=1;r=m[i];token=tokens.get(i)
                    active=(token is not None and r[1]=='running' and r[4]==token[0] and r[7]==token[1] and r[7]==gen[i] and r[6]>now)
                    if action=='renew1':
                        possible=active and now+3>r[6];ok=possible and not stopped
                        drain_denials+=int(stopped and possible)
                        actual=token is not None and db.execute(SQL['renew'],(1,'w',*token,3)).rowcount==1
                        assert actual==ok,(history,action)
                        if ok:r[6]=now+3
                    elif action=='cancel1':
                        stale_cancels+=int(token is not None and not active)
                        actual=token is not None and db.execute(SQL['cancel'],(1,'w',*token)).rowcount==1
                        assert actual==active,(history,action)
                        if active:release(r)
                    else:
                        actual=False
                        if token is not None:
                            try:db.execute(SQL['settle'],(1,'w',*token,'pass'));actual=True
                            except sqlite3.IntegrityError:pass
                        assert actual==active,(history,action)
                        if active:r[1]='done';r[5:]=[None,None,None];receipts+=1
                assert state(db)==[tuple(r) for r in m.values()],(history,action,state(db),m)
                assert bool(db.execute(MARK).fetchone()[0])==stopped
                assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==receipts
                operations+=1
            db.execute('ROLLBACK TO hist');db.execute('RELEASE hist');histories+=1
    assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()
    return dict(histories=histories,operations=operations,drain_denials=drain_denials,stale_cancels=stale_cancels)


def rejects(fn):
    try:fn()
    except sqlite3.IntegrityError:return
    raise AssertionError('expected guard rejection')


def controls():
    db=connect();setup(db);token=acquire(db,1)
    args=(1,'w',*token)
    for i,v in enumerate(args):
        bad=list(args);bad[i]=b'z'*len(v) if isinstance(v,bytes) else ('other' if isinstance(v,str) else v+1)
        assert db.execute(SQL['cancel'],bad).rowcount==0
    other=connect();setup(other);foreign=acquire(other,1)
    assert db.execute(SQL['cancel'],(1,'w',*foreign)).rowcount==0;other.close()
    assert db.execute(SQL['cancel'],args).rowcount==1
    assert db.execute(SQL['cancel'],args).rowcount==0
    rejects(lambda:db.execute(SQL['settle'],(*args,'pass')))
    for now in (1,3):
        db.execute('UPDATE clock SET now=?',(now,));token=acquire(db,1);assert token
        assert db.execute(SQL['cancel'],(1,'w',*token)).rowcount==1
    assert state(db)[0][1]=='exhausted'
    assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==0
    db.close()
    with tempfile.TemporaryDirectory() as d:
        path=str(Path(d)/'queue.db');a=connect(path);setup(a);b=connect(path);token=acquire(a,1)
        a.execute('BEGIN IMMEDIATE');a.execute(SQL['drain']);a.execute('ROLLBACK');assert not b.execute(MARK).fetchone()[0]
        a.execute('BEGIN IMMEDIATE');a.execute(SQL['drain']);a.execute(SQL['reap']);a.execute('COMMIT')
        assert b.execute(MARK).fetchone()[0] and acquire(b,2) is None
        assert b.execute(SQL['renew'],(1,'w',*token,3)).rowcount==0
        old_acquire=SQL['acquire'].replace("AND NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')\n",'')
        old_renew=SQL['renew'].replace("NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard') AND ",'')
        rejects(lambda:b.execute(old_acquire,(2,'w',2)).fetchone())
        rejects(lambda:b.execute(old_renew,(1,'w',*token,3)))
        a.close();b.close();b=connect(path);assert b.execute(MARK).fetchone()[0]
        b.execute(SQL['settle'],(1,'w',*token,'pass'));assert drain(b)==0
        assert acquire(b,2) is None;assert state(b)[1][1]=='queued';assert not b.execute('PRAGMA foreign_key_check').fetchall();b.close()
    return 'PASS'


if __name__=='__main__':
    print(histories());print('identity, replay, exhaustion, legacy-client guards, reopen, rollback:',controls())
