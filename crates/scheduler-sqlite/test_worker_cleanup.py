"""POSIX owned-child cleanup fixture; not a production supervisor or remote attestation."""
import fcntl
import selectors
import subprocess
import sys
import tempfile
from pathlib import Path

from test_cancellation_protocol import connect, setup, execute
from test_expiry_quarantine import install, acquire


def child(path):
    # The worker deliberately retains an exclusive resource while acknowledging STOP.
    with open(path, 'a+b') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        print('READY', flush=True)
        assert sys.stdin.readline().strip() == 'STOP'
        print('STOPPING', flush=True)
        assert sys.stdin.readline().strip() == 'FINISH'


def message(proc, expected):
    with selectors.DefaultSelector() as sel:
        sel.register(proc.stdout, selectors.EVENT_READ)
        assert sel.select(timeout=5), 'worker handshake timed out'
        assert proc.stdout.readline().strip() == expected


def signal_child(proc, message_text):
    proc.stdin.write(message_text + '\n')
    proc.stdin.flush()


def acknowledge_after_exit(db, token, proc, path):
    # Only this parent's owned child and a cooperating local lock are covered.
    # No arbitrary PID lookup, descendant supervision, or authentication.
    if proc.poll() is None:
        return False
    with open(path, 'a+b') as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return False
        return execute(db, 'ack_cancellation', token)


def scenario(reason, forced):
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory)
        lock_path = path / 'resource.lock'
        db_path = str(path / 'scheduler.db')
        db = connect(db_path)
        token = setup(db)
        install(db)
        proc = subprocess.Popen([sys.executable, __file__, '--worker', str(lock_path)],
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        try:
            message(proc, 'READY')
            if reason == 'request':
                assert execute(db, 'request_cancellation', token)
            elif reason == 'expiry':
                db.execute('UPDATE clock SET now=2')
            else:
                db.execute('UPDATE repo SET generation=2 WHERE id=1')
            assert acquire(db, 2) is None
            assert db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0] == 1
            signal_child(proc, 'STOP')
            message(proc, 'STOPPING')
            assert not acknowledge_after_exit(db, token, proc, lock_path)
            with open(lock_path, 'a+b') as probe:
                try:
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    pass
                else:
                    raise AssertionError('worker lock released before cleanup')
            # Reopen database while the worker still owns its resource.
            db.close()
            db = connect(db_path)
            assert acquire(db, 2) is None
            if forced:
                proc.kill()  # only the fixture's own subprocess
            else:
                signal_child(proc, 'FINISH')
            code = proc.wait(timeout=5)
            assert (code < 0) if forced else (code == 0)
            # Even after worker exit, another holder of the cooperating lock
            # must prevent the acknowledgement until the resource is free.
            with open(lock_path, 'a+b') as holder:
                fcntl.flock(holder, fcntl.LOCK_EX)
                assert not acknowledge_after_exit(db, token, proc, lock_path)
                assert acquire(db, 2) is None
            assert acknowledge_after_exit(db, token, proc, lock_path)
            assert not acknowledge_after_exit(db, token, proc, lock_path)
            assert db.execute('SELECT count(*) FROM pending_cancellation').fetchone()[0] == 0
            assert acquire(db, 2) is not None
            assert not execute(db, 'settle', (*token, 'pass'))
            assert db.execute('SELECT count(*) FROM receipt').fetchone()[0] == 0
            assert not db.execute('PRAGMA foreign_key_check').fetchall()
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)
            proc.stdin.close()
            proc.stdout.close()
            db.close()


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == '--worker':
        child(sys.argv[2])
    else:
        for reason in ('request', 'expiry', 'invalidate'):
            for forced in (False, True):
                for _ in range(2):
                    scenario(reason, forced)
        print(dict(owned_children=12, graceful_exits=6, forced_exits=6,
                   premature_ack_rejections=12, retained_lock_rejections=12,
                   replacement_denials=36, exact_acknowledgements=12,
                   replay_rejections=12, stale_settlement_rejections=12,
                   receipt_count=0, result='PASS'))
