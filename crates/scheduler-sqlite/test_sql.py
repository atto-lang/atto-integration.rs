"""Execute the exact SQL embedded in Rust; this is not a Rust compilation test."""
import itertools, sqlite3, tempfile, multiprocessing as mp, os, signal
from pathlib import Path
SQL = {p.stem:p.read_text() for p in (Path(__file__).parent/'src/sql').glob('*.sql')}
def connect(path):
    db=sqlite3.connect(path,isolation_level=None,timeout=5)
    db.execute('PRAGMA foreign_keys=ON'); db.execute('PRAGMA journal_mode=WAL'); db.execute('PRAGMA synchronous=FULL')
    return db

def setup(db):
    db.executescript(SQL['schema']); db.executemany('INSERT INTO repo VALUES(?,1)',[(1,),(2,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",[(i,1 if i<3 else 2,bytes([i])*32) for i in (1,2,3)])
    db.execute('INSERT INTO dep VALUES(3,1)'); db.executescript(SQL['seal'])
def acquire(db,i,owner='w',ttl=2):
    db.execute('SAVEPOINT acquire'); db.execute('UPDATE clock SET now=now'); db.execute(SQL['reap']); result=db.execute(SQL['acquire'],(i,owner,ttl)).fetchone(); db.execute('RELEASE acquire');return result

def settle(db,i,token,kind,owner='w'):
    if token is None:return False
    try:db.execute(SQL['settle'],(i,owner,*token,kind));return True
    except sqlite3.IntegrityError:return False

def renew(db,i,token,ttl=3,owner='w'):
    return token is not None and db.execute(SQL['renew'],(i,owner,*token,ttl)).rowcount==1

def tick(db,n):
    if n != 9007199254740000:
        return db.execute('UPDATE clock SET now=? WHERE now<=?',(n,n)).rowcount==1
    db.execute('SAVEPOINT terminal_clock')
    try:
        changed = db.execute('UPDATE clock SET now=? WHERE now<=?',(n,n)).rowcount==1
        if changed:
            db.execute(SQL['reap'])
        db.execute('RELEASE terminal_clock')
        return changed
    except BaseException:
        db.execute('ROLLBACK TO terminal_clock')
        db.execute('RELEASE terminal_clock')
        raise

def inval(db):db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
def state(db):return db.execute('SELECT id,state,attempts,ready,fence,owner,deadline,lease_gen FROM train ORDER BY id').fetchall()
def verify():
    db=connect(':memory:');setup(db)
    actions=('tick','invalidate','a1','a2','a3','pass1','fail1','infra1','pass2','pass3','renew1')
    histories=ops=stale=0
    for n in range(5):
      for history in itertools.product(actions,repeat=n):
        db.execute('SAVEPOINT hist'); now=0;gen={1:1,2:1};repos={1:1,2:1,3:2};m={i:[i,'queued',0,0,0,None,None,None] for i in repos};tokens={};receipts=0
        for action in history:
          if action=='tick':now+=1;assert tick(db,now)
          elif action=='invalidate':gen[1]+=1;inval(db)
          elif action.startswith('a'):
            i=int(action[1:]);r=m[i]
            for q in m.values():
              if q[1]=='running' and (q[6]<=now or q[7]!=gen[repos[q[0]]]):
                q[1]='exhausted' if q[2]==3 else 'queued';q[3]=now+2**(q[2]-1);q[5:]=[None,None,None]
            ok=r[1]=='queued' and r[2]<3 and r[3]<=now and (i!=3 or m[1][1]=='done') and not any(q[0]!=i and repos[q[0]]==repos[i] and q[1]=='running' for q in m.values())
            expected=None
            if ok:r[1]='running';r[2]+=1;r[4]+=1;r[5:]=['w',now+2,gen[repos[i]]];expected=(r[4],r[7],bytes([i])*32);
            actual=acquire(db,i)
            assert (actual[:3] if actual is not None else None)==expected,(history,action)
            if actual is not None:
              assert len(actual[3])==32 and any(actual[3]);tokens[i]=actual
          else:
            i=int(action[-1]);r=m[i];tok=tokens.get(i);active=r[1]=='running' and tok is not None and tok[:3]==(r[4],r[7],bytes([i])*32);ok=active and r[6]>now and r[7]==gen[repos[i]];stale+=int(active and not ok)
            if action.startswith('renew'):
              extended=ok and now+3>r[6];assert renew(db,i,tok)==extended
              if extended:r[6]=now+3
            else:
              kind={'pass':'pass','fail':'test_fail','infra':'infra'}[action[:-1]];assert settle(db,i,tok,kind)==ok
              if ok:
                receipts+=1;r[1]='done' if kind=='pass' else 'failed' if kind=='test_fail' else 'exhausted' if r[2]==3 else 'queued'
                if kind=='infra':r[3]=now+2**(r[2]-1)
                r[5:]=[None,None,None]
                if kind=='test_fail' and i==1 and m[3][1] in ('queued','exhausted'):m[3][1]='blocked'
          assert state(db)==[tuple(r) for r in m.values()],(history,action,state(db),m)
          assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==receipts;ops+=1
        db.execute('ROLLBACK TO hist');db.execute('RELEASE hist');histories+=1
    db.close();return histories,ops,stale

def race(path,i,q):
    db=connect(path);q.put(acquire(db,i,str(os.getpid())) is not None);db.close()
def crash(path):
    db=connect(path);db.execute('BEGIN IMMEDIATE');assert acquire(db,1);os.kill(os.getpid(),signal.SIGKILL)
def controls():
    with tempfile.TemporaryDirectory() as d:
      path=str(Path(d)/'queue.db');db=connect(path);setup(db)
      p=mp.Process(target=crash,args=(path,));p.start();p.join();assert p.exitcode==-signal.SIGKILL;assert state(db)[0][1]=='queued'
      q=mp.Queue();ps=[mp.Process(target=race,args=(path,i%2+1,q)) for i in range(8)];[p.start() for p in ps];[p.join() for p in ps];assert all(p.exitcode==0 for p in ps);assert sum(q.get(timeout=2) for _ in ps)==1
      db.close()
    db=connect(':memory:');setup(db);tok=acquire(db,1);assert not settle(db,1,(tok[0],tok[1],bytes([99])*32,tok[3]),'pass');assert not settle(db,1,tok,'pass','wrong');assert renew(db,1,tok);assert settle(db,1,tok,'pass');assert not settle(db,1,tok,'pass');assert acquire(db,3)
    for sql in ('DELETE FROM receipt','UPDATE receipt SET kind=\'infra\'','INSERT OR REPLACE INTO receipt SELECT * FROM receipt','INSERT INTO dep VALUES(2,1)','DELETE FROM train WHERE id=2','UPDATE repo SET generation=0','UPDATE clock SET now=-1','DELETE FROM clock','INSERT OR REPLACE INTO clock VALUES(1,0)'):
      try:db.execute(sql);raise AssertionError(sql)
      except sqlite3.IntegrityError:pass
    db.close()
def clock_boundary():
    maximum = 9007199254740000
    db = connect(':memory:'); setup(db)
    assert tick(db, maximum - 2)
    assert not acquire(db, 1, ttl=3)
    lease = acquire(db, 1, ttl=1); assert lease
    assert not renew(db, 1, lease, ttl=3)
    assert renew(db, 1, lease, ttl=2)
    assert state(db)[0][6] == maximum
    assert tick(db, maximum - 1)
    assert not renew(db, 1, lease, ttl=2)
    assert tick(db, maximum)
    assert state(db)[0][1] == 'queued'
    assert not settle(db, 1, lease, 'pass')
    assert not acquire(db, 2, ttl=1)
    assert state(db)[0][1] != 'running'
    db.close()

def terminal_clock_rollback():
    maximum = 9007199254740000
    db = connect(':memory:'); setup(db)
    assert tick(db, maximum-1)
    lease = acquire(db, 1, ttl=1); assert lease
    before = state(db)
    db.execute("CREATE TRIGGER injected_reap_failure BEFORE UPDATE ON train BEGIN SELECT RAISE(ABORT,'injected'); END")
    try:
        tick(db, maximum)
        raise AssertionError('failed reap committed')
    except sqlite3.IntegrityError:
        pass
    assert db.execute('SELECT now FROM clock').fetchone()[0] == maximum-1
    assert state(db) == before
    db.close()

if __name__=='__main__':
    terminal_clock_rollback(); print('terminal clock rollback: PASS')
    clock_boundary(); print('logical clock horizon: PASS')
    print(dict(zip(('histories','operations','stale_rejections'),verify())));controls();print('crash rollback, eight-process race, identity/replay, nine mutation controls: PASS')
