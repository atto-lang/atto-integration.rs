"""Bounded stale WAL reader upgrade check using actual scheduler SQL."""
from itertools import product
from pathlib import Path
import sqlite3
import tempfile

SQL = {p.stem: p.read_text() for p in (Path(__file__).parent / 'src/sql').glob('*.sql')}
EVENTS = ('cleanup', 'ack')


def connect(path):
    db = sqlite3.connect(path, isolation_level=None, timeout=0)
    db.execute('PRAGMA foreign_keys=ON')
    assert db.execute('PRAGMA journal_mode=WAL').fetchone()[0] == 'wal'
    return db


def apply(db, event, token):
    name = 'confirm_worker_cleanup' if event == 'cleanup' else 'ack_cancellation'
    try:
        return db.execute(SQL[name], token).rowcount == 1
    except sqlite3.IntegrityError:
        return False


def advance(state, event, i):
    clean, ack = map(list, state)
    ok = not clean[i] if event == 'cleanup' else clean[i] and not ack[i]
    if ok:
        (clean if event == 'cleanup' else ack)[i] = True
    return (tuple(clean), tuple(ack)), ok


def counts(state):
    clean, ack = state
    return (2 - sum(ack), 2 - sum(clean), 2 - sum(ack))


def observe(db):
    return db.execute(SQL['tracked_drain_status']).fetchone()


def setup(db, initial):
    for name in ('schema', 'cancellation_protocol', 'worker_registry'):
        db.executescript(SQL[name])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,), (3,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",
                   [(i, i, bytes([i])*32) for i in (1, 2, 3)])
    tokens = [(i, 'w', *db.execute(SQL['acquire'], (i, 'w', 20)).fetchone()) for i in (1, 2)]
    for i, token in enumerate(tokens):
        assert apply_registration(db, token)
        if initial[i]:
            assert apply(db, 'cleanup', token)
    db.execute(SQL['drain'])
    return tokens


def apply_registration(db, token):
    return (db.execute(SQL['register_worker'], token).rowcount == 1 and
            db.execute(SQL['request_cancellation'], token).rowcount == 1)


def main():
    histories = stale = rollback_controls = rejected_retries = 0
    for initial, first, event, second, commit in product(
            product((False, True), repeat=2), range(2), EVENTS, range(2), (False, True)):
        with tempfile.TemporaryDirectory() as directory:
            path = str(Path(directory) / 'drain.db')
            a = connect(path)
            tokens = setup(a, initial)
            b = connect(path)
            state = (initial, (False, False))
            b.execute('BEGIN')
            assert observe(b) == counts(state)
            a.execute('BEGIN IMMEDIATE')
            first_event = 'ack' if initial[first] else 'cleanup'
            changed, ok = advance(state, first_event, first)
            assert ok and apply(a, first_event, tokens[first])
            a.execute('COMMIT' if commit else 'ROLLBACK')
            assert observe(b) == counts(state)
            if commit:
                assert observe(a) == counts(changed)
                try:
                    apply(b, event, tokens[second])
                except sqlite3.OperationalError as error:
                    assert error.sqlite_errorcode == sqlite3.SQLITE_BUSY_SNAPSHOT, error
                    stale += 1
                else:
                    raise AssertionError('stale reader upgraded to writer')
                assert b.in_transaction and observe(b) == counts(state)
                b.execute('ROLLBACK')
                state = changed
            else:
                assert observe(a) == counts(state)
                # No intervening commit: upgrading the existing snapshot is valid.
                provisional, ok = advance(state, event, second)
                assert apply(b, event, tokens[second]) == ok
                assert observe(b) == counts(provisional)
                b.execute('ROLLBACK')
                rollback_controls += 1
            assert observe(a) == observe(b) == counts(state)
            state, ok = advance(state, event, second)
            assert apply(b, event, tokens[second]) == ok
            rejected_retries += int(not ok)
            assert observe(a) == observe(b) == counts(state)
            for token in tokens:
                apply(b, 'cleanup', token)
                apply(b, 'ack', token)
            assert observe(a) == observe(b) == (0, 0, 0)
            assert b.execute(SQL['acquire'], (3, 'w', 20)).fetchone() is None
            assert not b.execute('PRAGMA foreign_key_check').fetchall()
            b.close()
            a.close()
            histories += 1
    assert (histories, stale, rollback_controls) == (64, 32, 32)
    print(dict(histories=histories, stale_upgrades_denied=stale,
               rollback_controls=rollback_controls, rejected_retries=rejected_retries,
               sqlite=sqlite3.sqlite_version))


if __name__ == '__main__':
    main()
