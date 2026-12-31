"""Crash durability of prelaunch ownership; does not prove process cleanup."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from test_worker_registry import initialize, replacement
from test_cancellation_protocol import connect, execute


def token_from_db(db):
    return db.execute('SELECT id,owner,fence,lease_gen,manifest,lease_nonce FROM train WHERE id=1').fetchone()


def child(path, phase):
    db = connect(path)
    token = token_from_db(db)
    db.execute('BEGIN IMMEDIATE')
    if phase in ('claim-before-commit', 'claim-after-commit'):
        assert execute(db,'register_worker',token)
    else:
        assert execute(db,'confirm_worker_cleanup',token)
        assert execute(db,'ack_cancellation',token)
    if phase.endswith('after-commit'):
        db.execute('COMMIT')
    os._exit(79)


def main():
    phases = ('claim-before-commit','claim-after-commit','cleanup-before-commit','cleanup-after-commit')
    count = 0
    for phase in phases:
        for _ in range(3):
            with tempfile.TemporaryDirectory() as directory:
                path = str(Path(directory)/'queue.db')
                db=connect(path); token=initialize(db)
                if phase.startswith('cleanup'):
                    assert execute(db,'register_worker',token)
                    assert execute(db,'request_cancellation',token)
                db.close()
                p=subprocess.run([sys.executable,__file__,'--child',path,phase],timeout=5)
                assert p.returncode==79,(phase,p.returncode)
                db=connect(path)
                counts=tuple(db.execute('SELECT count(*) FROM '+table).fetchone()[0] for table in ('worker_claim','worker_cleanup','pending_worker','pending_cancellation','receipt'))
                expected={'claim-before-commit':(0,0,0,0,0),'claim-after-commit':(1,0,1,0,0),'cleanup-before-commit':(1,0,1,1,0),'cleanup-after-commit':(1,1,0,0,0)}[phase]
                assert counts==expected,(phase,counts)
                assert replacement(db,2)==(phase=='cleanup-after-commit')
                # Model an external trusted determination that no worker was launched.
                # No process exit is inferred from the transaction writer's crash.
                if phase=='claim-after-commit':
                    assert execute(db,'cancel',token)
                    assert not replacement(db,2)
                    assert execute(db,'confirm_worker_cleanup',token)
                    assert replacement(db,2)
                assert not db.execute('PRAGMA foreign_key_check').fetchall()
                db.close();count+=1
    print(dict(crash_cases=count, phases=len(phases), result='PASS'))

if __name__=='__main__':
    if len(sys.argv)==4 and sys.argv[1]=='--child':
        child(sys.argv[2],sys.argv[3])
    else:
        main()
