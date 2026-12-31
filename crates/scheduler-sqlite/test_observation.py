"""SQLite observation-ledger fixture; no provider authentication or Rust execution."""
import itertools
import sqlite3
from pathlib import Path

SQL = (Path(__file__).parent / 'src/sql/cache_observation.sql').read_text()
LOOKUP = (Path(__file__).parent / 'src/sql/lookup_observation.sql').read_text()
DIMS = ('tree','head','policy','profile','toolchain','environment','dependencies','harness','workflow')
KEY = tuple(bytes([i+1]) * (20 if i<2 else 32) for i in range(9))
STATES = ('PASS','FAIL','NOT_EXECUTED','PENDING','REVOKED')

def append(db, run, seq, attempt, status, *, repo=1, generation=1, manifest=b'a'*32, key=KEY, steps=1, roster=1, controls=1):
    args = (repo,generation,manifest,run,attempt,seq,*key,status,steps,roster,controls)
    db.execute('INSERT INTO scheduler_observation VALUES ('+','.join('?' for _ in args)+')', args)

def hints(db, run):
    return db.execute('SELECT attempt,seq FROM scheduler_observation_hints WHERE repo=1 AND run_id=?',(run,)).fetchall()

def rejected(fn):
    try:
        fn()
    except sqlite3.IntegrityError:
        return
    raise AssertionError('invalid operation accepted')

def main():
    db=sqlite3.connect(':memory:',isolation_level=None)
    db.execute('PRAGMA foreign_keys=ON')
    db.executescript('CREATE TABLE repo(id INTEGER PRIMARY KEY,generation INTEGER);CREATE TABLE train(repo INTEGER,manifest BLOB UNIQUE,id INTEGER,owner TEXT,fence INTEGER,lease_gen INTEGER,lease_nonce BLOB,state TEXT,deadline INTEGER);CREATE TABLE clock(now INTEGER);INSERT INTO clock VALUES(0);INSERT INTO repo VALUES(1,1),(2,1);')
    db.executemany('INSERT INTO train(repo,manifest) VALUES(?,?)',[(1,b'a'*32),(1,b'c'*32),(2,b'b'*32)])
    db.executescript(SQL)
    accepted=mutants=histories=0
    variants=list(itertools.product((1,2),STATES))
    for events in itertools.product(variants,repeat=3):
        run=100+histories
        for i in (2,0,1):
            attempt,status=events[i]
            append(db,run,i+1,attempt,status)
        attempt,status=events[-1]
        expected=status=='PASS' and attempt==max(e[0] for e in events) and not any(a==attempt and s in ('FAIL','NOT_EXECUTED','REVOKED') for a,s in events)
        assert hints(db,run)==([(attempt,3)] if expected else []),(events,hints(db,run))
        accepted+=expected
        mutants+=status=='PASS' and not expected
        histories+=1
    for i in range(len(KEY)):
        run=2000+i
        append(db,run,1,1,'PASS')
        key=list(KEY);key[i]=b'z'*len(key[i])
        append(db,run,2,1,'PASS',key=key)
        assert not hints(db,run)
    append(db,3000,1,1,'PASS')
    append(db,3000,2,1,'PASS',manifest=b'c'*32)
    assert not hints(db,3000)
    for kwargs in ({'steps':0},{'roster':0},{'controls':0},{'generation':2},{'manifest':b'b'*32}):
        rejected(lambda:append(db,3001,1,1,'PASS',**kwargs))
    append(db,3002,1,1,'PASS')
    rejected(lambda:append(db,3002,1,1,'PASS'))
    for stmt in ('UPDATE scheduler_observation SET status=\'REVOKED\'','DELETE FROM scheduler_observation','INSERT OR REPLACE INTO scheduler_observation SELECT * FROM scheduler_observation'):
        rejected(lambda:db.execute(stmt))
    db.execute('BEGIN IMMEDIATE');append(db,3003,1,1,'PASS');db.execute('ROLLBACK');assert not hints(db,3003)
    db.execute('UPDATE repo SET generation=2 WHERE id=1')
    assert not hints(db,3002)
    rejected(lambda:append(db,3002,2,1,'PASS'))
    append(db,3002,2,1,'PASS',generation=2);assert not hints(db,3002)
    append(db,3004,1,1,'PASS',generation=2);assert hints(db,3004)==[(1,1)]
    db.execute("UPDATE train SET id=1,owner='w',fence=1,lease_gen=2,lease_nonce=?,state='running',deadline=5 WHERE manifest=?",(b'n'*32,b'a'*32))
    args=(1,'w',1,2,b'a'*32,b'n'*32,1,2,b'a'*32,3004,1,1,*KEY,1,1,1)
    assert db.execute(LOOKUP,args).fetchone()[0]==1
    # Every expected lease and observation identity parameter is necessary.
    for i, value in enumerate(args):
        wrong=list(args)
        wrong[i]=b'z'*len(value) if isinstance(value,bytes) else ('other' if isinstance(value,str) else value+1)
        assert db.execute(LOOKUP,wrong).fetchone()[0]==0, i
    db.execute('UPDATE clock SET now=5')
    assert db.execute(LOOKUP,args).fetchone()[0]==0
    db.execute('UPDATE clock SET now=0')  # isolated fixture only
    append(db,3004,2,1,'REVOKED',generation=2)
    assert db.execute(LOOKUP,args).fetchone()[0]==0
    assert not db.execute('PRAGMA foreign_key_check').fetchall()
    print(dict(histories=histories,accepted=accepted,rejected=histories-accepted,last_observation_mutant=mutants,identity_conflicts=10,rollback=True,generation_fence=True, lookup_identity_checks=24, expiry_and_revocation=True))

if __name__=='__main__':
    main()
