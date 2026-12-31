"""WAL snapshot and serialized writer regression; not external cleanup proof."""
import sqlite3
from pathlib import Path
from tempfile import TemporaryDirectory
from test_cancellation_protocol import connect, execute
from test_expiry_quarantine import SQL
from test_worker_registry import initialize
from test_tracked_drain_reopen import apply, check, snapshot
from test_tracked_drain_repeated import EVENTS, INITIAL, explore, step


def main():
    paths, _ = explore()
    probes = {}
    for state, prefix in paths.items():
        for event in EVENTS:
            nxt, accepted = step(state, event)
            probes.setdefault((event, nxt != state, accepted), (state, prefix, nxt))
    assert {k[0] for k in probes} == set(EVENTS)
    seed = connect()
    token = initialize(seed)
    seed.executescript(SQL['worker_launch_gate'])
    other = (3, 'w', *seed.execute(SQL['acquire'], (3, 'w', 2)).fetchone())
    tokens = (token, other)
    for t in tokens:
        assert execute(seed, 'register_worker', t)
        assert execute(seed, 'authorize_worker_launch', t)
    snapshots = locks = stale_writes = commits = rollbacks = 0
    with TemporaryDirectory() as directory:
        for index, ((event, _, _), (state, prefix, nxt)) in enumerate(probes.items()):
            for commit in (False, True):
                path = str(Path(directory) / f'{index}-{commit}.db')
                writer = connect(path)
                seed.backup(writer)
                writer.execute('BEGIN IMMEDIATE')
                current = INITIAL
                for e in prefix:
                    current = apply(writer, tokens, current, e)
                assert current == state
                writer.execute('COMMIT')
                before = snapshot(writer)
                reader = connect(path)
                contender = connect(path)
                reader.execute('BEGIN')
                assert snapshot(reader) == before
                snapshots += 1
                writer.execute('BEGIN IMMEDIATE')
                assert apply(writer, tokens, state, event) == nxt
                after = snapshot(writer)
                assert snapshot(reader) == before
                assert snapshot(contender) == before
                snapshots += 2
                try:
                    contender.execute('BEGIN IMMEDIATE')
                except sqlite3.OperationalError as exc:
                    assert exc.sqlite_errorcode == sqlite3.SQLITE_BUSY, exc
                    locks += 1
                else:
                    raise AssertionError('second writer admitted')
                writer.execute('COMMIT' if commit else 'ROLLBACK')
                assert snapshot(reader) == before
                assert snapshot(contender) == (after if commit else before)
                snapshots += 2
                if commit and after != before:
                    try:
                        reader.execute('UPDATE clock SET now=now')
                    except sqlite3.OperationalError as exc:
                        assert exc.sqlite_errorcode == sqlite3.SQLITE_BUSY_SNAPSHOT, exc
                        stale_writes += 1
                    else:
                        raise AssertionError('stale reader upgraded to writer')
                reader.execute('ROLLBACK')
                assert snapshot(reader) == (after if commit else before)
                snapshots += 1
                check(contender, tokens, nxt if commit else state)
                assert contender.execute('PRAGMA integrity_check').fetchone() == ('ok',)
                commits += int(commit)
                rollbacks += int(not commit)
                reader.close(); contender.close(); writer.close()
    seed.close()
    assert stale_writes > 0
    print(dict(event_classes=len(probes), transactions=commits+rollbacks,
               snapshot_comparisons=snapshots, writer_denials=locks,
               stale_snapshot_write_denials=stale_writes, commits=commits, rollbacks=rollbacks))


if __name__ == '__main__':
    main()
