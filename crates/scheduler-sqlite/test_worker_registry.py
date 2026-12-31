"""Bounded reference model of the optional pre-launch worker journal."""
from itertools import product
from test_cancellation_protocol import connect, setup, execute
from test_expiry_quarantine import install, SQL

ACTIONS = ('register', 'cleanup', 'request', 'ack', 'tick', 'invalidate', 'reap', 'settle', 'cancel')


def initialize(db):
    token = setup(db)
    install(db)
    db.executescript(SQL['worker_registry'])
    return token


def replacement(db, train):
    db.execute('SAVEPOINT probe')
    db.execute(SQL['reap'])
    blocked = db.execute('SELECT EXISTS(SELECT 1 FROM pending_worker w JOIN train t ON t.repo=w.repo WHERE t.id=?) OR EXISTS(SELECT 1 FROM pending_cancellation q JOIN train t ON t.repo=q.repo WHERE t.id=?)', (train,train)).fetchone()[0]
    actual = not blocked and db.execute(SQL['acquire'], (train,'w',2)).fetchone() is not None
    db.execute('ROLLBACK TO probe')
    db.execute('RELEASE probe')
    return actual


def histories():
    db = connect(); token = initialize(db)
    histories = operations = denials = 0
    for n in range(5):
        for history in product(ACTIONS, repeat=n):
            db.execute('SAVEPOINT history')
            now=0; gen=1; running=True; done=False; ready=0
            claimed=cleaned=requested=acked=False
            for action in history:
                active=running and now<2 and gen==1
                pending=claimed and not cleaned
                if action=='register':
                    ok=active and not claimed and not requested
                    assert execute(db,'register_worker',token)==ok
                    claimed |= ok
                elif action=='cleanup':
                    ok=pending
                    assert execute(db,'confirm_worker_cleanup',token)==ok
                    cleaned |= ok
                elif action=='request':
                    ok=active and not requested
                    assert execute(db,'request_cancellation',token)==ok
                    requested |= ok
                elif action=='ack':
                    ok=requested and not acked and not pending
                    assert execute(db,'ack_cancellation',token)==ok
                    if ok:
                        acked=True
                        if running: running=False; ready=now+1
                elif action=='tick':
                    now+=1; db.execute('UPDATE clock SET now=?',(now,))
                elif action=='invalidate':
                    gen+=1; db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
                elif action=='reap':
                    db.execute(SQL['reap'])
                    if running and not active: requested=True; running=False; ready=now+1
                elif action=='settle':
                    ok=active and not requested and not pending
                    assert execute(db,'settle',(*token,'pass'))==ok
                    if ok: running=False; done=True
                else:
                    assert execute(db,'cancel',token)==active
                    if active: running=False; ready=now+1
                assert db.execute('SELECT state,ready FROM train WHERE id=1').fetchone()==('running' if running else 'done' if done else 'queued',ready),(history,action)
                assert db.execute('SELECT count(*) FROM pending_worker').fetchone()[0]==int(claimed and not cleaned)
                assert db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0]==int(requested and not acked)
                assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==int(done)
                stale=running and (now>=2 or gen!=1)
                expected=not (running and not stale) and not ((requested or stale) and not acked) and not (claimed and not cleaned)
                assert replacement(db,2)==expected,(history,action)
                assert replacement(db,3)
                denials+=int(not running and claimed and not cleaned)
                operations+=1
            db.execute('ROLLBACK TO history');db.execute('RELEASE history');histories+=1
    assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()
    return histories,operations,denials


def controls():
    db=connect();token=initialize(db)
    for name in ('register_worker','confirm_worker_cleanup'):
        for i,v in enumerate(token):
            bad=list(token);bad[i]=b'z'*len(v) if isinstance(v,bytes) else 'other' if isinstance(v,str) else v+1
            assert not execute(db,name,bad)
        if name=='register_worker':assert execute(db,name,token)
    assert not execute(db,'register_worker',token)
    assert not execute(db,'settle',(*token,'pass'))
    assert execute(db,'request_cancellation',token)
    assert not execute(db,'ack_cancellation',token)
    db.execute('BEGIN IMMEDIATE');assert execute(db,'confirm_worker_cleanup',token);assert execute(db,'ack_cancellation',token);db.execute('ROLLBACK')
    assert not replacement(db,2)
    db.execute('BEGIN IMMEDIATE');assert execute(db,'confirm_worker_cleanup',token);assert execute(db,'ack_cancellation',token);db.execute('COMMIT')
    assert replacement(db,2)
    assert not execute(db,'confirm_worker_cleanup',token)
    for table in ('worker_claim','worker_cleanup'):
        for sql in (f'DELETE FROM {table}',f'UPDATE {table} SET fence=2',f'INSERT OR REPLACE INTO {table} SELECT * FROM {table}'):
            try:db.execute(sql)
            except Exception as e:
                import sqlite3
                assert isinstance(e,sqlite3.IntegrityError),e
            else:raise AssertionError(sql)
    db.close()


if __name__=='__main__':
    h,o,d=histories();controls();print(dict(histories=h,operations=o,registered_cleanup_denials=d,controls='PASS'))
