"""Abrupt writer exit around tracked-drain commits; not physical worker cleanup proof."""
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_worker_registry import initialize
from test_tracked_drain_reopen import apply, check, snapshot
from test_tracked_drain_repeated import EVENTS, INITIAL, explore, step

EXIT = 79


def identities(db):
    return tuple(db.execute('SELECT train_id,owner,fence,generation,manifest,nonce '
                            'FROM worker_claim ORDER BY train_id'))


def child(path, state_json, event, commit):
    db = connect(path)
    tokens = identities(db)
    db.execute('BEGIN IMMEDIATE')
    apply(db, tokens, tuple(json.loads(state_json)), event)
    if commit == 'commit':
        db.execute('COMMIT')
    # Deliberately bypass Python and SQLite connection finalization.
    os._exit(EXIT)


def main():
    paths, _ = explore()
    probes = {}
    # One shortest witness per (event, state-change, acceptance) class.
    for state, prefix in paths.items():
        for event in EVENTS:
            nxt, accepted = step(state, event)
            key = (event, nxt != state, accepted)
            probes.setdefault(key, (state, prefix, nxt))
    assert {key[0] for key in probes} == set(EVENTS)
    assert all(any(k[0] == event and k[1] for k in probes) and
               any(k[0] == event and not k[1] for k in probes) for event in EVENTS)
    seed = connect()
    token = initialize(seed)
    seed.executescript(SQL['worker_launch_gate'])
    other = (3, 'w', *seed.execute(SQL['acquire'], (3, 'w', 2)).fetchone())
    tokens = (token, other)
    for t in tokens:
        assert execute(seed, 'register_worker', t)
        assert execute(seed, 'authorize_worker_launch', t)
    assert identities(seed) == tokens
    counts = {'rollback': 0, 'commit': 0}
    with TemporaryDirectory() as directory:
        for index, ((event, _, _), (state, prefix, nxt)) in enumerate(probes.items()):
            for mode in counts:
                path = str(Path(directory) / f'{index}-{mode}.db')
                db = connect(path)
                seed.backup(db)
                db.execute('BEGIN IMMEDIATE')
                current = INITIAL
                for e in prefix:
                    current = apply(db, tokens, current, e)
                assert current == state
                db.execute('COMMIT')
                before = snapshot(db)
                db.execute('BEGIN IMMEDIATE')
                assert apply(db, tokens, state, event) == nxt
                after = snapshot(db)
                db.execute('ROLLBACK')
                assert snapshot(db) == before
                db.close()
                result = subprocess.run([sys.executable, __file__, '--child', path,
                                         json.dumps(state), event, mode], timeout=10)
                assert result.returncode == EXIT, (event, mode, result.returncode)
                db = connect(path)
                check(db, tokens, nxt if mode == 'commit' else state)
                assert snapshot(db) == (after if mode == 'commit' else before), (event, mode)
                assert db.execute('PRAGMA integrity_check').fetchone() == ('ok',)
                db.close()
                counts[mode] += 1
    seed.close()
    print(dict(event_classes=len(probes), abrupt_exits=sum(counts.values()),
               rollback=counts['rollback'], commit=counts['commit']))


if __name__ == '__main__':
    if len(sys.argv) == 6 and sys.argv[1] == '--child':
        child(*sys.argv[2:])
    else:
        main()
