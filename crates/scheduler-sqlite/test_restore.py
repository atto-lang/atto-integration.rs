"""Explicit quarantined-copy recovery; not automatic rollback detection."""
import sqlite3
import tempfile
from pathlib import Path
import test_sql as t


def recover(db):
    db.execute('BEGIN IMMEDIATE')
    try:
        db.execute(t.SQL['restore'])
        db.execute(t.SQL['reap'])
        db.execute('COMMIT')
    except BaseException:
        db.execute('ROLLBACK')
        raise


def generations(db):
    return db.execute('SELECT generation FROM repo ORDER BY id').fetchall()


def verify():
    baseline = rejected = 0
    with tempfile.TemporaryDirectory() as d:
        for i in range(32):
            source=t.connect(str(Path(d)/f'source{i}.db')); t.setup(source)
            old=t.acquire(source,1)
            clone=t.connect(str(Path(d)/f'copy{i}.db')); source.backup(clone)
            # Show the vulnerability before explicit recovery, without modifying the snapshot.
            clone.execute('SAVEPOINT baseline')
            assert t.renew(clone,1,old) and t.settle(clone,1,old,'pass')
            baseline+=2
            clone.execute('ROLLBACK TO baseline'); clone.execute('RELEASE baseline')
            recover(clone)
            assert generations(clone)==[(2,),(2,)] and generations(source)==[(1,),(1,)]
            assert not t.renew(clone,1,old) and not t.settle(clone,1,old,'pass'); rejected+=2
            assert not t.acquire(clone,1); assert t.tick(clone,1)
            fresh=t.acquire(clone,1); assert fresh and fresh[0]==2 and fresh[1]==2 and fresh[3]!=old[3]
            assert not t.renew(clone,1,old) and not t.settle(clone,1,old,'pass'); rejected+=2
            assert t.settle(clone,1,fresh,'pass')
            assert t.settle(source,1,old,'pass')  # original unaffected; not global exclusion
            clone.close(); source.close()
    # Force an overflow only in an isolated fixture: recovery must roll back all updates.
    db=t.connect(':memory:');t.setup(db);old=t.acquire(db,1)
    db.execute('DROP TRIGGER repo_generation_guard')
    db.execute('UPDATE repo SET generation=9007199254740000 WHERE id=2')
    before=generations(db),t.state(db)
    try:
        recover(db)
        raise AssertionError('overflow accepted')
    except sqlite3.IntegrityError:
        pass
    assert (generations(db),t.state(db))==before
    assert t.settle(db,1,old,'pass')
    db.close()
    assert baseline==64 and rejected==128
    print(dict(unrotated_clone_unsafe_admissions=baseline,restore_rejections=rejected,overflow_atomic_rollback='PASS',original_unaffected='PASS'))


if __name__=='__main__':
    verify()
