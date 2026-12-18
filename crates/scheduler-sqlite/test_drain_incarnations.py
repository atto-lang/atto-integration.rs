"""Exact SQL drain checks across three incarnations of one train; no physical exit proof."""
from itertools import product
from test_worker_registry import initialize
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_tracked_drain import poll

OPS = ('register_worker', 'authorize_worker_launch', 'confirm_worker_cleanup',
       'request_cancellation', 'ack_cancellation', 'cancel')
TABLES = ('train', 'worker_claim', 'worker_launch_intent', 'worker_cleanup',
          'cancel_request', 'cancel_ack', 'receipt')


def snapshot(db):
    return tuple(tuple(db.execute('SELECT * FROM '+table+' ORDER BY 1,2')) for table in TABLES)


def stale_checks(db, current, previous):
    before = snapshot(db)
    checks = 0
    for old in previous:
        for token in product(*(tuple(dict.fromkeys((a,b))) for a,b in zip(old,current))):
            if token == current:
                continue
            for op in OPS:
                assert not execute(db,op,token),(op,token)
                checks += 1
    assert snapshot(db) == before
    return checks


def scenario(modes, invalidate):
    db = connect()
    try:
        token = initialize(db)
        db.executescript(SQL['worker_launch_gate'])
        previous = []
        for index, mode in enumerate(modes[:2]):
            assert execute(db,'register_worker',token)
            assert execute(db,'authorize_worker_launch',token)
            if mode == 'requested':
                assert execute(db,'request_cancellation',token)
                assert execute(db,'confirm_worker_cleanup',token)
                assert execute(db,'ack_cancellation',token)
            else:
                assert execute(db,'cancel',token)
                assert execute(db,'confirm_worker_cleanup',token)
            previous.append(token)
            if invalidate:
                db.execute('UPDATE repo SET generation=generation+1 WHERE id=1')
            db.execute('UPDATE clock SET now=(SELECT ready FROM train WHERE id=1)')
            token = (1,'w',*db.execute(SQL['acquire'],(1,'w',2)).fetchone())
            assert token[2] == index+2
        db.execute(SQL['drain'])
        assert poll(db) == (1,0,0)
        checks = stale_checks(db,token,previous)
        assert execute(db,'register_worker',token)
        assert not execute(db,'authorize_worker_launch',token)
        assert poll(db) == (1,1,0)
        checks += stale_checks(db,token,previous)
        if modes[2] == 'requested':
            assert execute(db,'request_cancellation',token)
            assert not execute(db,'ack_cancellation',token)
            assert poll(db) == (1,1,1)
        else:
            assert execute(db,'cancel',token)
            assert poll(db) == (0,1,0)
        checks += stale_checks(db,token,previous)
        assert execute(db,'confirm_worker_cleanup',token)
        if modes[2] == 'requested':
            assert execute(db,'ack_cancellation',token)
        assert poll(db) == (0,0,0)
        checks += stale_checks(db,token,previous)
        assert db.execute('SELECT state FROM train WHERE id=1').fetchone()[0] == 'exhausted'
        assert db.execute(SQL['acquire'],(2,'w',2)).fetchone() is None
        assert db.execute('SELECT count(*) FROM receipt').fetchone()[0] == 0
        assert not db.execute('PRAGMA foreign_key_check').fetchall()
        return checks
    finally:
        db.close()


if __name__ == '__main__':
    histories = list(product(product(('legacy','requested'),repeat=3),(False,True)))
    print(dict(histories=len(histories),stale_operation_rejections=sum(scenario(*h) for h in histories)))
