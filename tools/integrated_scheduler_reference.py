"""Executable SQLite integration reference. Local scheduling, NOT promotion authority."""
import itertools
import sqlite3
import tempfile
from pathlib import Path

SCHEMA = """
CREATE TABLE clock(now INTEGER NOT NULL CHECK(now>=0));
INSERT INTO clock VALUES(0);
CREATE TABLE repo(id INTEGER PRIMARY KEY, generation INTEGER NOT NULL CHECK(generation>0));
CREATE TABLE train(id INTEGER PRIMARY KEY, repo INTEGER NOT NULL REFERENCES repo,
 manifest TEXT NOT NULL UNIQUE, state TEXT NOT NULL CHECK(state IN
 ('queued','running','done','failed','blocked','exhausted')),
 attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts BETWEEN 0 AND 3),
 ready INTEGER NOT NULL DEFAULT 0, fence INTEGER NOT NULL DEFAULT 0,
 owner TEXT, deadline INTEGER, lease_gen INTEGER,
 CHECK((state='running' AND owner IS NOT NULL AND deadline IS NOT NULL AND lease_gen IS NOT NULL)
 OR (state<>'running' AND owner IS NULL AND deadline IS NULL AND lease_gen IS NULL)));
CREATE TABLE dep(child INTEGER REFERENCES train, parent INTEGER REFERENCES train,
 PRIMARY KEY(child,parent), CHECK(child<>parent));
CREATE TABLE receipt(train INTEGER REFERENCES train, fence INTEGER, generation INTEGER,
 manifest TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('pass','test_fail','infra')),
 PRIMARY KEY(train,fence));
CREATE TRIGGER immutable_train BEFORE UPDATE OF id,repo,manifest ON train
 BEGIN SELECT RAISE(ABORT,'immutable manifest'); END;
CREATE TRIGGER immutable_dep_update BEFORE UPDATE ON dep BEGIN SELECT RAISE(ABORT,'immutable edge'); END;
CREATE TRIGGER immutable_dep_delete BEFORE DELETE ON dep BEGIN SELECT RAISE(ABORT,'immutable edge'); END;
"""
CLEAR = "owner=NULL,deadline=NULL,lease_gen=NULL"


def open_db(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=5)
    db.execute('PRAGMA foreign_keys=ON')
    db.execute('PRAGMA journal_mode=WAL')
    db.execute('PRAGMA synchronous=FULL')
    return db


def setup(db, batch=((1, 1, 'a', ()), (2, 1, 'b', ()), (3, 2, 'c', (1,)))):
    # Fresh database; graph sealed before scheduling is exposed to callers.
    ids = {t[0] for t in batch}
    if not 0 < len(batch) <= 15 or len(ids) != len(batch):
        raise ValueError('invalid batch')
    for i, repo, manifest, parents in batch:
        if i <= 0 or repo <= 0 or not manifest or len(set(parents)) != len(parents) or i in parents or not set(parents) <= ids:
            raise ValueError('invalid identity/edge')
    remaining = {i: set(parents) for i, _, _, parents in batch}
    while remaining:
        ready = {i for i, ps in remaining.items() if not ps}
        if not ready:
            raise ValueError('cycle')
        remaining = {i: ps - ready for i, ps in remaining.items() if i not in ready}
    db.executescript(SCHEMA)
    with tx(db):
        db.executemany('INSERT INTO repo VALUES(?,1)', [(r,) for r in sorted({t[1] for t in batch})])
        db.executemany("INSERT INTO train(id,repo,manifest,state) VALUES(?,?,?,'queued')", [t[:3] for t in batch])
        db.executemany('INSERT INTO dep VALUES(?,?)', [(i,p) for i,_,_,ps in batch for p in ps])
        db.execute("CREATE TRIGGER sealed_dep BEFORE INSERT ON dep BEGIN SELECT RAISE(ABORT,'sealed graph'); END")


from contextlib import contextmanager
@contextmanager
def tx(db):
    db.execute('SAVEPOINT work')
    try:
        yield
    except BaseException:
        db.execute('ROLLBACK TO work')
        db.execute('RELEASE work')
        raise
    else:
        db.execute('RELEASE work')


def now(db):
    return db.execute('SELECT now FROM clock').fetchone()[0]


def advance(db, n):
    if not 0 <= n <= 2**53-1:
        raise ValueError('clock bound')
    return db.execute('UPDATE clock SET now=? WHERE now<=?', (n,n)).rowcount == 1


def invalidate(db, repo):
    return db.execute('UPDATE repo SET generation=generation+1 WHERE id=? AND generation<9007199254740991', (repo,)).rowcount == 1


def reap(db):
    # Expiry or policy change consumes an already-issued attempt, never a compiler failure.
    db.execute(f"""UPDATE train SET state=CASE WHEN attempts=3 THEN 'exhausted' ELSE 'queued' END,
 ready=(SELECT now FROM clock)+(1 << (attempts-1)), {CLEAR} WHERE state='running'
 AND (deadline<=(SELECT now FROM clock) OR lease_gen<>(SELECT generation FROM repo WHERE id=train.repo))""")


def acquire(db, i, owner='w', ttl=2):
    if not owner or not 0 < ttl <= 1000:
        raise ValueError('invalid lease')
    with tx(db):
        # Obtain the write lock first: no deferred read-to-write race.
        db.execute('UPDATE clock SET now=now')
        reap(db)
        return db.execute("""UPDATE train AS t SET state='running',attempts=attempts+1,fence=fence+1,
 owner=?,deadline=(SELECT now FROM clock)+?,lease_gen=(SELECT generation FROM repo WHERE id=t.repo)
 WHERE id=? AND state='queued' AND attempts<3 AND ready<=(SELECT now FROM clock)
 AND (SELECT now FROM clock)<=9007199254740991-?
 AND NOT EXISTS(SELECT 1 FROM dep JOIN train p ON p.id=dep.parent WHERE dep.child=t.id AND p.state<>'done')
 AND NOT EXISTS(SELECT 1 FROM train r WHERE r.repo=t.repo AND r.id<>t.id AND r.state='running')
 RETURNING fence,lease_gen,manifest""", (owner,ttl,i,ttl)).fetchone()


def settle(db, i, owner, token, kind):
    # Caller-supplied kind is a test fixture, NOT authenticated evidence.
    if token is None or kind not in ('pass','test_fail','infra'):
        return False
    fence, generation, manifest = token
    with tx(db):
        db.execute('UPDATE clock SET now=now')
        result = db.execute(f"""UPDATE train SET state=CASE WHEN ?='pass' THEN 'done' WHEN ?='test_fail' THEN 'failed'
 WHEN attempts=3 THEN 'exhausted' ELSE 'queued' END,
 ready=CASE WHEN ?='infra' THEN (SELECT now FROM clock)+(1 << (attempts-1)) ELSE ready END, {CLEAR}
 WHERE id=? AND state='running' AND owner=? AND fence=? AND lease_gen=? AND manifest=?
 AND deadline>(SELECT now FROM clock) AND lease_gen=(SELECT generation FROM repo WHERE id=train.repo)
 RETURNING id""", (kind,kind,kind,i,owner,fence,generation,manifest)).fetchone()
        if not result:
            return False
        db.execute('INSERT INTO receipt VALUES(?,?,?,?,?)', (i,fence,generation,manifest,kind))
        if kind=='test_fail':
            db.execute("""WITH RECURSIVE affected(id) AS (SELECT child FROM dep WHERE parent=? UNION
 SELECT d.child FROM dep d JOIN affected a ON d.parent=a.id)
 UPDATE train SET state='blocked' WHERE state IN ('queued','exhausted') AND id IN (SELECT id FROM affected)""", (i,))
        return True


def snapshot(db):
    return db.execute('SELECT id,state,attempts,ready,fence,owner,deadline,lease_gen FROM train ORDER BY id').fetchall()


def verify():
    db=open_db(':memory:'); setup(db)
    actions=('tick','invalidate','a1','a2','a3','pass1','fail1','infra1','pass2','pass3')
    histories=operations=stale=dependency=exclusion=0
    for length in range(5):
        for history in itertools.product(actions, repeat=length):
            db.execute('SAVEPOINT history')
            t=0; gen={1:1,2:1}; tokens={}; m={i:[i,'queued',0,0,0,None,None,None] for i in (1,2,3)}
            repos={1:1,2:1,3:2}; manifests={1:'a',2:'b',3:'c'}; receipts=0
            for action in history:
                if action=='tick':
                    t+=1; assert advance(db,t)
                elif action=='invalidate':
                    gen[1]+=1; assert invalidate(db,1)
                elif action.startswith('a'):
                    i=int(action[1:]); r=m[i]
                    for q in m.values():
                        if q[1]=='running' and (q[6]<=t or q[7]!=gen[repos[q[0]]]):
                            q[1]='exhausted' if q[2]==3 else 'queued';q[3]=t+2**(q[2]-1);q[5:]=[None,None,None]
                    available=r[1]=='queued' and r[2]<3 and r[3]<=t
                    dep=i!=3 or m[1][1]=='done'
                    free=not any(q[0]!=i and repos[q[0]]==repos[i] and q[1]=='running' for q in m.values())
                    dependency+=int(available and free and not dep);exclusion+=int(available and dep and not free)
                    expected=None
                    if available and dep and free:
                        r[1]='running';r[2]+=1;r[4]+=1;r[5:]=['w',t+2,gen[repos[i]]];expected=(r[4],r[7],manifests[i]);tokens[i]=expected
                    assert acquire(db,i)==expected
                else:
                    i=int(action[-1]);r=m[i];kind={'pass':'pass','fail':'test_fail','infra':'infra'}[action[:-1]];token=tokens.get(i)
                    active=r[1]=='running' and token==(r[4],r[7],manifests[i]);ok=active and r[6]>t and r[7]==gen[repos[i]]
                    stale+=int(active and not ok)
                    assert settle(db,i,'w',token,kind)==ok
                    if ok:
                        receipts+=1;r[1]='done' if kind=='pass' else 'failed' if kind=='test_fail' else 'exhausted' if r[2]==3 else 'queued'
                        if kind=='infra':r[3]=t+2**(r[2]-1)
                        r[5:]=[None,None,None]
                        if kind=='test_fail' and i==1 and m[3][1] in ('queued','exhausted'):m[3][1]='blocked'
                assert snapshot(db)==[tuple(r) for r in m.values()]
                assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==receipts
                operations+=1
            db.execute('ROLLBACK TO history');db.execute('RELEASE history');histories+=1
    db.close()
    # On-disk recovery, retry exhaustion and a forged manifest check.
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)/'queue.db';db=open_db(path);setup(db)
        for attempt in range(3):
            tok=acquire(db,1);assert tok and not settle(db,1,'w',(tok[0],tok[1],'wrong'),'pass')
            assert settle(db,1,'w',tok,'infra');assert not settle(db,1,'w',tok,'pass');assert not acquire(db,3)
            assert advance(db,now(db)+2**attempt)
        db.close();db=open_db(path);assert snapshot(db)[0][1]=='exhausted';assert not acquire(db,1);assert acquire(db,2);db.close()
    assert stale and dependency and exclusion
    print(dict(histories=histories,operations=operations,oracle_disagreements=0,stale_completion_controls=stale,dependency_controls=dependency,exclusion_controls=exclusion,retry_reopen='PASS',promotion_authorized=False))


if __name__=='__main__':
    verify()
