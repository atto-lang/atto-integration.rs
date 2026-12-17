"""Bounded local launch-intent model. A permit does not prove process launch or exit."""
from itertools import product
import sqlite3
import tempfile
from pathlib import Path
from test_worker_registry import initialize, replacement
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL

ACTIONS = ('register','launch','cleanup','request','tick','invalidate','reap','cancel','drain')


def setup(db):
    token=initialize(db)
    db.executescript(SQL['worker_launch_gate'])
    return token


def histories():
    db=connect(); token=setup(db)
    h=o=admitted=denied=mutant=0
    for n in range(5):
        for events in product(ACTIONS, repeat=n):
            db.execute('SAVEPOINT history')
            now=0; gen=1; running=True; claimed=launched=cleaned=requested=draining=False
            for action in events:
                active=running and now<2 and gen==1
                if action=='register':
                    ok=active and not claimed and not requested
                    assert execute(db,'register_worker',token)==ok
                    claimed |= ok
                elif action=='launch':
                    ok=active and claimed and not cleaned and not requested and not launched and not draining
                    assert execute(db,'authorize_worker_launch',token)==ok,(events,action)
                    mutant+=int(claimed and not launched and not ok)
                    admitted+=int(ok);denied+=int(not ok);launched |= ok
                elif action=='cleanup':
                    ok=claimed and not cleaned
                    assert execute(db,'confirm_worker_cleanup',token)==ok
                    cleaned |= ok
                elif action=='request':
                    ok=active and not requested
                    assert execute(db,'request_cancellation',token)==ok
                    requested |= ok
                elif action=='tick':
                    now+=1;db.execute('UPDATE clock SET now=?',(now,))
                elif action=='invalidate':
                    gen+=1;db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
                elif action=='reap':
                    db.execute(SQL['reap'])
                    if running and not active:running=False;requested=True
                elif action=='cancel':
                    assert execute(db,'cancel',token)==active
                    if active:running=False
                else:
                    db.execute(SQL['drain']);db.execute(SQL['reap']);draining=True
                    if running and not active:running=False;requested=True
                eligible=running and now<2 and gen==1 and claimed and not cleaned and not requested and not launched and not draining
                assert db.execute('SELECT count(*) FROM eligible_worker_launch').fetchone()[0]==int(eligible),(events,action)
                assert db.execute('SELECT count(*) FROM worker_launch_intent').fetchone()[0]==int(launched)
                assert db.execute('SELECT count(*) FROM pending_worker').fetchone()[0]==int(claimed and not cleaned)
                o+=1
            db.execute('ROLLBACK TO history');db.execute('RELEASE history');h+=1
    assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()
    return dict(histories=h,operations=o,accepted_launches=admitted,rejected_launches=denied,unsafe_claim_only_mutant=mutant)


def controls():
    with tempfile.TemporaryDirectory() as d:
        path=str(Path(d)/'db');a=connect(path);token=setup(a);b=connect(path)
        assert execute(a,'register_worker',token)
        for i,v in enumerate(token):
            wrong=list(token);wrong[i]=b'z'*len(v) if isinstance(v,bytes) else 'other' if isinstance(v,str) else v+1
            assert not execute(a,'authorize_worker_launch',wrong)
        a.execute('BEGIN IMMEDIATE');assert execute(a,'authorize_worker_launch',token)
        try:b.execute(SQL['authorize_worker_launch'],token)
        except sqlite3.OperationalError as e:assert 'locked' in str(e).lower()
        else:raise AssertionError('second writer entered transaction')
        a.execute('ROLLBACK');assert execute(b,'authorize_worker_launch',token)
        assert not execute(a,'authorize_worker_launch',token)
        a.close();b.close();b=connect(path)
        assert not execute(b,'authorize_worker_launch',token)
        for stmt in ('DELETE FROM worker_launch_intent','UPDATE worker_launch_intent SET authorized_at=1','INSERT OR REPLACE INTO worker_launch_intent SELECT * FROM worker_launch_intent'):
            try:b.execute(stmt)
            except sqlite3.IntegrityError:pass
            else:raise AssertionError(stmt)
        assert execute(b,'request_cancellation',token)
        assert not replacement(b,2)
        assert execute(b,'confirm_worker_cleanup',token)
        assert execute(b,'ack_cancellation',token)
        assert replacement(b,2)
        assert not execute(b,'authorize_worker_launch',token)
        assert not b.execute('PRAGMA foreign_key_check').fetchall();b.close()
    return 'PASS'


if __name__=='__main__':
    print(histories());print('identity, writer exclusion, rollback, replay, append-only, reopen:',controls())
