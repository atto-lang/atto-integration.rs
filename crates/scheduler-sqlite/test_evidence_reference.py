"""Fixture-only evidence references; never authenticated qualification or promotion."""
import itertools
import sqlite3
from pathlib import Path

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
KEY = tuple(bytes([i+1]) * (20 if i < 2 else 32) for i in range(9))
STATES = ('PASS','FAIL','NOT_EXECUTED','PENDING','REVOKED')
AUDIT = """
CREATE TABLE fixture_evidence_ref(
    train_id INTEGER NOT NULL, fence INTEGER NOT NULL,
    repo INTEGER NOT NULL, generation INTEGER NOT NULL, manifest BLOB NOT NULL,
    owner TEXT NOT NULL, nonce BLOB NOT NULL,
    run_id INTEGER NOT NULL, attempt INTEGER NOT NULL, seq INTEGER NOT NULL,
    PRIMARY KEY(train_id,fence),
    FOREIGN KEY(train_id,fence) REFERENCES receipt(train_id,fence) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(repo,run_id,seq) REFERENCES scheduler_observation(repo,run_id,seq)
) STRICT;
CREATE TRIGGER fixture_ref_guard BEFORE INSERT ON fixture_evidence_ref
WHEN EXISTS(SELECT 1 FROM fixture_evidence_ref f WHERE f.train_id=NEW.train_id AND f.fence=NEW.fence)
 OR NOT EXISTS(SELECT 1 FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c
 JOIN scheduler_observation_hints h ON h.repo=r.id AND h.generation=r.generation AND h.manifest=t.manifest
 WHERE t.id=NEW.train_id AND t.fence=NEW.fence AND t.state='running' AND t.deadline>c.now
 AND t.owner=NEW.owner AND t.lease_nonce=NEW.nonce AND t.lease_gen=NEW.generation
 AND r.generation=NEW.generation AND r.id=NEW.repo AND t.manifest=NEW.manifest
 AND h.run_id=NEW.run_id AND h.attempt=NEW.attempt AND h.seq=NEW.seq)
BEGIN SELECT RAISE(ABORT,'invalid fixture evidence reference'); END;
CREATE TRIGGER fixture_ref_no_update BEFORE UPDATE ON fixture_evidence_ref
BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER fixture_ref_no_delete BEFORE DELETE ON fixture_evidence_ref
BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER fixture_ref_receipt_guard BEFORE INSERT ON receipt
WHEN EXISTS(SELECT 1 FROM fixture_evidence_ref f WHERE f.train_id=NEW.train_id AND f.fence=NEW.fence
 AND (NEW.kind<>'pass' OR NEW.generation<>f.generation OR NEW.manifest<>f.manifest
 OR NEW.owner<>f.owner OR NEW.lease_nonce<>f.nonce OR NOT EXISTS(
 SELECT 1 FROM scheduler_observation_hints h WHERE h.repo=f.repo AND h.generation=f.generation
 AND h.manifest=f.manifest AND h.run_id=f.run_id AND h.attempt=f.attempt AND h.seq=f.seq)))
BEGIN SELECT RAISE(ABORT,'fixture receipt reference no longer matches'); END;
CREATE VIEW fixture_reference_current AS SELECT f.* FROM fixture_evidence_ref f
 JOIN receipt r ON r.train_id=f.train_id AND r.fence=f.fence AND r.kind='pass'
 JOIN scheduler_observation_hints h ON h.repo=f.repo AND h.generation=f.generation AND h.manifest=f.manifest
 AND h.run_id=f.run_id AND h.attempt=f.attempt AND h.seq=f.seq;
"""


def setup():
    db = sqlite3.connect(':memory:', isolation_level=None)
    db.execute('PRAGMA foreign_keys=ON')
    db.executescript(SQL['schema'])
    db.execute('INSERT INTO repo VALUES(1,1)')
    db.execute("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(1,1,?,'queued',0,0,0)", (b'a'*32,))
    db.executescript(SQL['cache_observation'])
    db.executescript(AUDIT)
    token = db.execute(SQL['acquire'], (1,'w',3)).fetchone()
    return db,token


def append(db, seq, attempt, status):
    args = (1,1,b'a'*32,1,attempt,seq,*KEY,status,1,1,1)
    db.execute('INSERT INTO scheduler_observation VALUES ('+','.join('?' for _ in args)+')', args)


def reference(token, attempt, seq):
    fence,generation,manifest,nonce = token
    return (1,fence,1,generation,manifest,'w',nonce,1,attempt,seq)


def insert_ref(db, args):
    db.execute('INSERT INTO fixture_evidence_ref VALUES (?,?,?,?,?,?,?,?,?,?)',args)


def rejected(fn):
    try:
        fn()
    except sqlite3.IntegrityError:
        return
    raise AssertionError('invalid operation accepted')


def counts(db):
    return tuple(db.execute('SELECT count(*) FROM '+table).fetchone()[0]
                 for table in ('fixture_evidence_ref','receipt','fixture_reference_current'))


def histories():
    accepted = 0
    for events in itertools.product(itertools.product((1,2),STATES),repeat=3):
        db,token=setup()
        for i in (2,0,1):
            append(db,i+1,*events[i])
        attempt,status=events[-1]
        expected=status=='PASS' and attempt==max(a for a,_ in events) and not any(a==attempt and s in ('FAIL','NOT_EXECUTED','REVOKED') for a,s in events)
        args=(1,'w',*token,1,token[1],token[2],1,attempt,3,*KEY,1,1,1)
        assert bool(db.execute(SQL['lookup_observation'],args).fetchone()[0])==expected
        db.execute('BEGIN IMMEDIATE')
        ref=reference(token,attempt,3)
        if expected:
            insert_ref(db,ref)
            db.execute(SQL['settle'],(1,'w',*token,'pass'))
            db.execute('COMMIT')
            assert counts(db)==(1,1,1)
            rejected(lambda:insert_ref(db,ref))
            accepted+=1
        else:
            rejected(lambda:insert_ref(db,ref))
            db.execute('ROLLBACK')
            assert counts(db)==(0,0,0)
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        db.close()
    return accepted


def controls():
    for i in range(10):
        db,token=setup();append(db,1,1,'PASS')
        args=list(reference(token,1,1));v=args[i]
        args[i]=b'z'*len(v) if isinstance(v,bytes) else ('other' if isinstance(v,str) else v+1)
        rejected(lambda:insert_ref(db,args));assert counts(db)==(0,0,0);db.close()
    for kind in ('infra','test_fail'):
        db,token=setup();append(db,1,1,'PASS');db.execute('BEGIN IMMEDIATE')
        insert_ref(db,reference(token,1,1));rejected(lambda:db.execute(SQL['settle'],(1,'w',*token,kind)))
        db.execute('ROLLBACK');assert counts(db)==(0,0,0);db.close()
    db,token=setup();append(db,1,1,'PASS');db.execute('BEGIN IMMEDIATE')
    insert_ref(db,reference(token,1,1));rejected(lambda:db.execute('COMMIT'))
    db.execute('ROLLBACK');assert counts(db)==(0,0,0)
    db.execute('BEGIN IMMEDIATE');insert_ref(db,reference(token,1,1));append(db,2,1,'REVOKED')
    rejected(lambda:db.execute(SQL['settle'],(1,'w',*token,'pass')))
    db.execute('ROLLBACK');assert counts(db)==(0,0,0)
    db.execute('BEGIN IMMEDIATE');insert_ref(db,reference(token,1,1));db.execute(SQL['settle'],(1,'w',*token,'pass'))
    db.execute('ROLLBACK');assert counts(db)==(0,0,0)
    db.execute('BEGIN IMMEDIATE');insert_ref(db,reference(token,1,1));db.execute(SQL['settle'],(1,'w',*token,'pass'));db.execute('COMMIT')
    assert counts(db)==(1,1,1)
    for stmt in ('DELETE FROM fixture_evidence_ref','UPDATE fixture_evidence_ref SET seq=2','INSERT OR REPLACE INTO fixture_evidence_ref SELECT * FROM fixture_evidence_ref'):
        rejected(lambda:db.execute(stmt))
    append(db,2,1,'REVOKED');assert counts(db)==(1,1,0)
    db.execute('UPDATE repo SET generation=2');assert counts(db)==(1,1,0)
    assert not db.execute('PRAGMA foreign_key_check').fetchall();db.close()


if __name__=='__main__':
    accepted=histories();controls()
    print(dict(histories=1000,accepted=accepted,rejected=1000-accepted,identity_controls=10,
               nonpass_controls=2,missing_receipt_rollback=True,revocation_before_receipt=True,
               rollback=True,append_only=True,late_revocation=True,sqlite=sqlite3.sqlite_version))
