"""Local atomic-launch SQL and owned-child reference, not native Rust qualification."""
import itertools, sqlite3, tempfile, threading, subprocess, sys
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from test_worker_registry import initialize
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
CHECK="SELECT count(*)=4 FROM sqlite_schema WHERE type='trigger' AND name IN ('cancel_quarantine','quarantine_stale_release','worker_replacement_guard','worker_launch_intent_guard')"
def setup(db):
    token=initialize(db)
    db.executescript(SQL['worker_launch_gate'])
    return token

def prepare(db, token):
    db.execute('BEGIN IMMEDIATE')
    try:
        if not db.execute(CHECK).fetchone()[0]:
            db.execute('ROLLBACK'); return False
        if db.execute(SQL['register_worker'],token).rowcount != 1 or db.execute(SQL['authorize_worker_launch'],token).rowcount != 1:
            db.execute('ROLLBACK');return False
        db.execute('COMMIT');return True
    except BaseException:
        db.execute('ROLLBACK');raise

def counts(db):
    return tuple(db.execute('SELECT count(*) FROM '+t).fetchone()[0] for t in ('worker_claim','worker_launch_intent','pending_worker'))

cases=0
for reason,wrong in itertools.product(('live','expired','invalidated','drain','cancel_requested','registered','cleaned','authorized'),range(7)):
    db=connect();tok=setup(db)
    if reason=='expired':db.execute('UPDATE clock SET now=2')
    if reason=='invalidated':db.execute('UPDATE repo SET generation=2 WHERE id=1')
    if reason=='drain':db.execute(SQL['drain'])
    if reason=='cancel_requested':assert execute(db,'request_cancellation',tok)
    if reason in ('registered','cleaned','authorized'):assert execute(db,'register_worker',tok)
    if reason=='cleaned':assert execute(db,'confirm_worker_cleanup',tok)
    if reason=='authorized':assert execute(db,'authorize_worker_launch',tok)
    before=counts(db);arg=list(tok)
    if wrong:
        i=wrong-1;v=arg[i];arg[i]=b'z'*len(v) if isinstance(v,bytes) else 'other' if isinstance(v,str) else v+1
    ok=reason=='live' and not wrong
    assert prepare(db,arg)==ok,(reason,wrong)
    assert counts(db)==((1,1,1) if ok else before),(reason,wrong,counts(db),before)
    assert not db.execute('PRAGMA foreign_key_check').fetchall()
    db.close();cases+=1
# Incomplete setup and injected second-step failure: rollback claim.
db=connect();tok=initialize(db);assert not prepare(db,tok);assert db.execute('SELECT count(*) FROM worker_claim').fetchone()[0]==0;db.close()
db=connect();tok=setup(db);db.execute("CREATE TRIGGER inject_fault BEFORE INSERT ON worker_launch_intent BEGIN SELECT RAISE(ABORT,'injected'); END;")
try:prepare(db,tok)
except sqlite3.IntegrityError:pass
else:raise AssertionError('injected failure admitted')
assert counts(db)==(0,0,0);db.close()
# 8 competing trusted launchers, one committed intent; actual owned child only for winner.
races=8; launches=0; denials=0
for _ in range(races):
    with tempfile.TemporaryDirectory() as d:
        path=str(Path(d)/'db.sqlite');db=connect(path);tok=setup(db);db.close()
        barrier=threading.Barrier(8)
        def contender(i):
            c=connect(path);c.execute('PRAGMA busy_timeout=5000');barrier.wait(timeout=5)
            try:
                if not prepare(c,tok): return False
                result=subprocess.run([sys.executable,'-c','print("fixture child")'],capture_output=True,text=True,timeout=5,check=True)
                assert result.stdout.strip()=='fixture child'
                return True
            finally:c.close()
        with ThreadPoolExecutor(max_workers=8) as pool:results=list(pool.map(contender,range(8)))
        assert sum(results)==1,results;launches+=sum(results);denials+=len(results)-sum(results)
        db=connect(path);assert counts(db)==(1,1,1);assert not prepare(db,tok);assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()
print(dict(sqlite=sqlite3.sqlite_version,identity_state_cases=cases,setup_fault_controls=2,concurrent_races=races,contenders=races*8,owned_test_children=launches,denied_contenders=denials))
