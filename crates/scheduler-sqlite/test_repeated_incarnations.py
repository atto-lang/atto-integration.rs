"""Exact scheduler SQL: bounded retries, stale identities and unrelated repository isolation."""
from itertools import product
from pathlib import Path
import sqlite3

SQL = {p.stem:p.read_text() for p in (Path(__file__).parent/'src/sql').glob('*.sql')}
MODES = ('request', 'requested_expiry', 'expiry', 'invalidate', 'legacy_release')
OPS = ('register_worker','authorize_worker_launch','confirm_worker_cleanup',
       'request_cancellation','ack_cancellation','cancel','settle')
TABLES = ('train','worker_claim','worker_launch_intent','worker_cleanup','cancel_request','cancel_ack','receipt')


def execute(db, name, token):
    try:
        return db.execute(SQL[name], (*token,'pass') if name=='settle' else token).rowcount == 1
    except sqlite3.IntegrityError:
        return False


def snapshot(db):
    return tuple(tuple(db.execute('SELECT * FROM '+t+' ORDER BY 1,2')) for t in TABLES)


def acquire(db, train, ttl=2):
    try:
        row=db.execute(SQL['acquire'],(train,'worker',ttl)).fetchone()
        return (train,'worker',*row) if row else None
    except sqlite3.IntegrityError:
        return None


def setup():
    db=sqlite3.connect(':memory:',isolation_level=None)
    db.execute('PRAGMA foreign_keys=ON')
    db.executescript(SQL['schema'])
    db.executemany('INSERT INTO repo VALUES(?,1)',[(1,),(2,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",[(1,1,b'a'*32),(2,1,b'b'*32),(3,2,b'c'*32)])
    for name in ('cancellation_protocol','expiry_quarantine','worker_registry','worker_launch_gate'):
        db.executescript(SQL[name])
    return db


def stale_probes(db, current, previous):
    count=0
    before=snapshot(db)
    for old in previous:
        choices=[tuple(set((a,b))) for a,b in zip(old,current)]
        for candidate in product(*choices):
            if candidate==current:
                continue
            for op in OPS:
                assert not execute(db,op,candidate),(op,candidate,current)
                count+=1
    assert snapshot(db)==before
    return count


def main():
    histories=incarnations=stale=blocks=0
    for modes in product(MODES,repeat=3):
        db=setup();old=[]
        peer=acquire(db,3,1000);assert peer
        assert execute(db,'register_worker',peer)
        assert execute(db,'authorize_worker_launch',peer)
        peer_state=db.execute('SELECT * FROM train WHERE id=3').fetchone()
        now=0
        for index,mode in enumerate(modes,1):
            token=acquire(db,1);assert token and token[2]==index
            assert all(token[-1]!=x[-1] for x in old)
            assert execute(db,'register_worker',token)
            assert execute(db,'authorize_worker_launch',token)
            assert not execute(db,'authorize_worker_launch',token)
            stale+=stale_probes(db,token,old)
            if mode in ('request','requested_expiry'):
                assert execute(db,'request_cancellation',token)
            if mode in ('expiry','requested_expiry'):
                now+=2;db.execute('UPDATE clock SET now=?',(now,));db.execute(SQL['reap'])
            elif mode=='invalidate':
                db.execute('UPDATE repo SET generation=generation+1 WHERE id=1');db.execute(SQL['reap'])
            elif mode=='legacy_release':
                # Negative control: recorded release alone must not clear physical ownership.
                assert execute(db,'cancel',token)
            stale+=stale_probes(db,token,old)
            assert not acquire(db,2);blocks+=1
            assert not execute(db,'ack_cancellation',token)
            assert not execute(db,'settle',token)
            assert execute(db,'confirm_worker_cleanup',token)
            assert not execute(db,'confirm_worker_cleanup',token)
            if mode!='legacy_release':
                assert not acquire(db,2);blocks+=1
                assert execute(db,'ack_cancellation',token)
                assert not execute(db,'ack_cancellation',token)
            assert not execute(db,'settle',token)
            assert db.execute('SELECT count(*) FROM pending_worker WHERE repo=1').fetchone()[0]==0
            assert db.execute('SELECT count(*) FROM pending_cancellation WHERE repo=1').fetchone()[0]==0
            assert db.execute('SELECT * FROM train WHERE id=3').fetchone()==peer_state
            assert db.execute('SELECT count(*) FROM pending_worker WHERE repo=2').fetchone()[0]==1
            assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==0
            state,ready=db.execute('SELECT state,ready FROM train WHERE id=1').fetchone()
            assert state==('exhausted' if index==3 else 'queued')
            now=ready;db.execute('UPDATE clock SET now=?',(now,));old.append(token)
            incarnations+=1
        assert not acquire(db,1)
        assert acquire(db,2)
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.close();histories+=1
    print(dict(histories=histories,incarnations=incarnations,stale_operation_rejections=stale,blocked_replacements=blocks,sqlite=sqlite3.sqlite_version))


if __name__=='__main__':
    main()
