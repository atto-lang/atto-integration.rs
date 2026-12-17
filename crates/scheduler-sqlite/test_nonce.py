"""Regression tests against the exact SQL, not Rust execution or proof of entropy."""
import sqlite3
import tempfile
from pathlib import Path
import test_sql as t


def cross_queue_checks():
    nonce_rejections = 0
    mutant_accepts = 0
    for _ in range(32):
        a=t.connect(':memory:'); b=t.connect(':memory:')
        try:
            t.setup(a); t.setup(b)
            x=t.acquire(a,1); y=t.acquire(b,1)
            assert x[:3]==y[:3] and x[3]!=y[3]
            for db,foreign,local in [(a,y,x),(b,x,y)]:
                before=t.state(db)
                assert not t.renew(db,1,foreign)
                assert not t.settle(db,1,foreign,'pass')
                assert t.state(db)==before
                assert db.execute('SELECT count(*) FROM receipt').fetchone()[0]==0
                nonce_rejections+=2
                # Negative control: remove the nonce condition from renewal.
                db.execute('SAVEPOINT mutant')
                sql=t.SQL['renew'].replace(' AND lease_nonce=?6','')
                assert db.execute(sql,(1,'w',*foreign,3)).rowcount==1
                mutant_accepts+=1
                db.execute('ROLLBACK TO mutant');db.execute('RELEASE mutant')
                # Negative control: remove the nonce condition from settlement.
                db.execute('SAVEPOINT mutant')
                db.execute('DROP TRIGGER receipt_guard')
                guard=next(line for line in t.SQL['schema'].splitlines() if line.startswith('CREATE TRIGGER receipt_guard '))
                db.execute(guard.replace(' AND t.lease_nonce=NEW.lease_nonce',''))
                assert t.settle(db,1,foreign,'pass')
                mutant_accepts+=1
                db.execute('ROLLBACK TO mutant');db.execute('RELEASE mutant')
                assert t.renew(db,1,local)
                assert t.settle(db,1,local,'pass')
                assert not t.settle(db,1,local,'pass')
        finally:
            a.close();b.close()
    assert nonce_rejections==128 and mutant_accepts==128
    return nonce_rejections,mutant_accepts


def rollback_checks():
    with tempfile.TemporaryDirectory() as d:
        p=str(Path(d)/'queue.db'); db=t.connect(p);t.setup(db)
        db.execute('BEGIN IMMEDIATE');old=t.acquire(db,1);db.execute('ROLLBACK')
        fresh=t.acquire(db,1);assert old[:3]==fresh[:3] and old[3]!=fresh[3]
        assert not t.renew(db,1,old)
        assert not t.settle(db,1,old,'pass')
        db.close();db=t.connect(p)
        assert t.renew(db,1,fresh)
        assert t.settle(db,1,fresh,'pass')
        assert not t.settle(db,1,fresh,'pass')
        db.close()
    return 'PASS'

if __name__=='__main__':
    rejected,mutants=cross_queue_checks()
    print({'cross_database_rejections':rejected,'nonce_omission_mutant_admissions':mutants,'rollback_reissued_lease_and_reopen':rollback_checks()})
