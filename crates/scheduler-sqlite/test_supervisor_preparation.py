"""Exercise supervisor preparation SQL with the existing local scheduler fixture."""
from itertools import product
from test_cancellation_protocol import connect, setup, execute
from test_expiry_quarantine import install, acquire, SQL

Q = "SELECT EXISTS(SELECT 1 FROM pending_cancellation WHERE train_id=?1 AND owner=?2 AND fence=?3 AND generation=?4 AND manifest=?5 AND nonce=?6)"
E = "SELECT count(*)=2 FROM sqlite_schema WHERE type='trigger' AND name IN ('cancel_quarantine','quarantine_stale_release')"

def prepare(db, token):
    db.execute('BEGIN IMMEDIATE')
    try:
        if not db.execute(E).fetchone()[0]:
            db.execute('ROLLBACK')
            return False
        db.execute(SQL['reap'])
        db.execute(SQL['request_cancellation'], token)
        pending = bool(db.execute(Q, token).fetchone()[0])
        db.execute('COMMIT')
        return pending
    except BaseException:
        db.execute('ROLLBACK')
        raise

def main():
    count = 0
    for reason, wrong in product(('live','expired','invalidated','settled','cancelled'), range(7)):
        db = connect()
        token = setup(db)
        install(db)
        if reason == 'expired':
            db.execute('UPDATE clock SET now=2')
        if reason == 'invalidated':
            db.execute('UPDATE repo SET generation=2 WHERE id=1')
        if reason == 'settled':
            assert execute(db, 'settle', (*token,'pass'))
        if reason == 'cancelled':
            assert execute(db, 'cancel', token)
        arg = list(token)
        if wrong:
            i = wrong-1
            v = arg[i]
            arg[i] = b'z'*len(v) if isinstance(v,bytes) else 'other' if isinstance(v,str) else v+1
        ok = reason in ('live','expired','invalidated') and not wrong
        assert prepare(db,arg) == ok, (reason,wrong)
        expected = reason in ('expired','invalidated') or ok
        assert bool(db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0]) == expected
        if expected:
            assert acquire(db,2) is None
            assert execute(db,'ack_cancellation',token)
            assert acquire(db,2) is not None
        db.close()
        count += 1
    print(dict(preparation_cases=count,result='PASS'))

if __name__ == '__main__':
    main()
