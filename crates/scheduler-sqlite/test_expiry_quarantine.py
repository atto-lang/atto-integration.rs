"""Exact SQL tests for optional expiry quarantine; no external cleanup proof."""
import itertools
import sqlite3
import tempfile
from pathlib import Path
from test_cancellation_protocol import connect, setup, execute

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
MARK = "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='cancel_quarantine')"
PENDING = 'SELECT EXISTS(SELECT 1 FROM pending_cancellation q JOIN train t ON t.repo=q.repo WHERE t.id=?)'


def install(db):
    db.execute('BEGIN IMMEDIATE')
    try:
        # sqlite3.executescript commits implicitly; use complete statements explicitly.
        stmt = ''
        for line in SQL['expiry_quarantine'].splitlines(keepends=True):
            stmt += line
            if sqlite3.complete_statement(stmt):
                db.execute(stmt)
                stmt = ''
        assert not stmt.strip()
        db.execute(SQL['reap'])
        db.execute('COMMIT')
    except BaseException:
        db.execute('ROLLBACK')
        raise


def acquire(db, train):
    db.execute('SAVEPOINT acquire')
    try:
        db.execute(SQL['reap'])
        blocked = db.execute(MARK).fetchone()[0] and db.execute(PENDING,(train,)).fetchone()[0]
        token = None if blocked else db.execute(SQL['acquire'], (train,'w',2)).fetchone()
        db.execute('RELEASE acquire')
        return token
    except BaseException:
        db.execute('ROLLBACK TO acquire');db.execute('RELEASE acquire');raise


def histories():
    db=connect();token=setup(db);install(db)
    actions=('tick','invalidate','reap','request','ack','settle','renew','cancel')
    count=ops=automatic=denials=0
    for n in range(5):
        for events in itertools.product(actions,repeat=n):
            db.execute('SAVEPOINT hist')
            now=0;gen=1;running=True;deadline=2;requested=acked=done=False;ready=0
            for action in events:
                active=running and deadline>now and gen==1
                if action=='tick':
                    now+=1;db.execute('UPDATE clock SET now=?',(now,))
                elif action=='invalidate':
                    gen+=1;db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
                elif action=='reap':
                    db.execute(SQL['reap'])
                    if running and not active:
                        automatic+=int(not requested);requested=True;running=False;ready=now+1
                elif action=='request':
                    ok=active and not requested;assert execute(db,'request_cancellation',token)==ok
                    requested|=ok
                elif action=='ack':
                    ok=requested and not acked;assert execute(db,'ack_cancellation',token)==ok
                    if ok:
                        acked=True
                        if running:running=False;ready=now+1
                elif action=='settle':
                    ok=active and not requested;assert execute(db,'settle',(*token,'pass'))==ok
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
                assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==int(done)
                db.execute('SAVEPOINT probe')
                stale=running and (deadline<=now or gen!=1)
                expected=not (running and not stale) and not ((requested or stale) and not acked)
                assert (acquire(db,2) is not None)==expected,(events,action)
                denials+=int((stale or not running) and not expected)
                assert acquire(db,3) is not None
                db.execute('ROLLBACK TO probe');db.execute('RELEASE probe');ops+=1
            db.execute('ROLLBACK TO hist');db.execute('RELEASE hist');count+=1
    assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()
    return count,ops,automatic,denials


def controls():
    for reason in ('expire','invalidate'):
        with tempfile.TemporaryDirectory() as d:
            path=str(Path(d)/'queue.db');a=connect(path);token=setup(a);install(a);b=connect(path)
            if reason=='expire':a.execute('UPDATE clock SET now=2')
            else:a.execute('UPDATE repo SET generation=2 WHERE id=1')
            # The acquisition must commit the journal even when it returns no lease.
            assert acquire(a,2) is None
            assert b.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0]==1
            assert b.execute('SELECT state FROM train WHERE id=1').fetchone()[0]=='queued'
            a.close();b.close();b=connect(path)
            assert acquire(b,2) is None
            wrong=list(token);wrong[-1]=b'z'*32
            assert not execute(b,'ack_cancellation',wrong)
            b.execute('BEGIN IMMEDIATE');assert execute(b,'ack_cancellation',token);b.execute('ROLLBACK')
            assert acquire(b,2) is None
            assert execute(b,'ack_cancellation',token);assert not execute(b,'ack_cancellation',token)
            assert acquire(b,2) is not None
            assert not execute(b,'settle',(*token,'pass'))
            assert not b.execute('PRAGMA foreign_key_check').fetchall();b.close()
    # Installation sweeps a stale still-recorded lease, and is non-repeatable.
    db=connect();token=setup(db);db.execute('UPDATE clock SET now=2');install(db)
    assert db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0]==1
    try:install(db)
    except sqlite3.OperationalError:pass
    else:raise AssertionError('repeated installation succeeded')
    assert acquire(db,2) is None;assert execute(db,'ack_cancellation',token);assert acquire(db,2);db.close()
    # Valid local completion and acknowledged legacy release do not invent requests.
    for action in ('settle','cancel'):
        db=connect();token=setup(db);install(db)
        assert execute(db,action,(*token,'infra') if action=='settle' else token)
        assert db.execute('SELECT count(*) FROM cancel_request').fetchone()[0]==0;db.close()


if __name__=='__main__':
    count,ops,automatic,denials=histories();controls()
    print(dict(histories=count,operations=ops,automatic_requests=automatic,quarantine_denials=denials,controls='PASS',sqlite=sqlite3.sqlite_version))
