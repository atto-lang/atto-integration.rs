"""Real SQLite writer contention census; not a physical cleanup attestation."""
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


def observe(db):
    return db.execute(SQL['tracked_drain_status']).fetchone()


def apply(db, event, token):
    name = 'confirm_worker_cleanup' if event == 'cleanup' else 'ack_cancellation'
    try:
        return db.execute(SQL[name], token).rowcount == 1
    except sqlite3.IntegrityError:
        return False


def transition(state, event, i):
    clean, ack = map(list, state)
    if event == 'cleanup':
        ok = not clean[i]
        clean[i] |= ok
    else:
        ok = clean[i] and not ack[i]
        ack[i] |= ok
    return (tuple(clean), tuple(ack)), ok


def counts(state):
    clean, ack = state
    return (2 - sum(ack), 2 - sum(clean), 2 - sum(ack))


def setup(db, initial):
    for name in ('schema', 'cancellation_protocol', 'worker_registry'):
        db.executescript(SQL[name])
    db.executemany('INSERT INTO repo VALUES(?,1)', [(1,), (2,), (3,)])
    db.executemany("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?,?,?,'queued',0,0,0)",
                   [(i, i, bytes([i])*32) for i in (1, 2, 3)])
    tokens = [(i, 'w', *db.execute(SQL['acquire'], (i, 'w', 20)).fetchone()) for i in (1, 2)]
    for i, token in enumerate(tokens):
        assert db.execute(SQL['register_worker'], token).rowcount == 1
        assert db.execute(SQL['request_cancellation'], token).rowcount == 1
        if initial[i]:
            assert apply(db, 'cleanup', token)
    db.execute(SQL['drain'])
    return tokens


def main():
    histories = busy = rejected = rollbacks = 0
    actions = tuple(product(EVENTS, range(2)))
    for initial, first, second, commit in product(product((False, True), repeat=2), actions, actions, (False, True)):
        with tempfile.TemporaryDirectory() as directory:
            path = str(Path(directory) / 'drain.db')
            a = connect(path)
            tokens = setup(a, initial)
            b = connect(path)
            state = (initial, (False, False))
            assert observe(a) == observe(b) == counts(state)
            a.execute('BEGIN IMMEDIATE')
            event, i = first
            changed, ok = transition(state, event, i)
            assert apply(a, event, tokens[i]) == ok
            rejected += int(not ok)
            assert observe(a) == counts(changed)
            assert observe(b) == counts(state)
            event, i = second
            try:
                apply(b, event, tokens[i])
            except sqlite3.OperationalError as error:
                assert error.sqlite_errorcode == sqlite3.SQLITE_BUSY, error
                busy += 1
            else:
                raise AssertionError('competing writer entered held transaction')
            assert not b.in_transaction
            assert observe(b) == counts(state)
            a.execute('COMMIT' if commit else 'ROLLBACK')
            if commit:
                state = changed
            else:
                rollbacks += 1
            assert observe(a) == observe(b) == counts(state)
            state, ok = transition(state, event, i)
            assert apply(b, event, tokens[i]) == ok
            rejected += int(not ok)
            assert observe(a) == observe(b) == counts(state)
            for i, token in enumerate(tokens):
                for event in EVENTS:
                    state, ok = transition(state, event, i)
                    assert apply(b, event, token) == ok
            assert observe(a) == observe(b) == (0, 0, 0)
            assert b.execute(SQL['acquire'], (3, 'w', 20)).fetchone() is None
            assert not b.execute('PRAGMA foreign_key_check').fetchall()
            b.close()
            a.close()
            histories += 1
    assert (histories, busy, rollbacks) == (128, 128, 64)
    print(dict(histories=histories, busy=busy, rollbacks=rollbacks,
               rejected_settlements=rejected, sqlite=sqlite3.sqlite_version))


if __name__ == '__main__':
    main()
