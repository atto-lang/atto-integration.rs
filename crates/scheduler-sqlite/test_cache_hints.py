"""Advisory cache SQL regression; isolated fixture, not native Rust qualification."""
import re
import sqlite3
from pathlib import Path

source = (Path(__file__).parent / 'src/lib.rs').read_text()
def constant(name):
    return re.search(r'const ' + name + r': &str = "([^"]*)";', source).group(1)

SCHEMA = constant('CACHE_HINT_SCHEMA')
STORE = constant('STORE_CACHE_HINT')
LOOKUP = constant('LOOKUP_CACHE_HINT')

def verify():
    d = sqlite3.connect(':memory:', isolation_level=None)
    d.execute('PRAGMA foreign_keys=ON')
    d.executescript('CREATE TABLE repo(id INTEGER PRIMARY KEY,generation INTEGER);'
                    'CREATE TABLE train(id INTEGER PRIMARY KEY,repo INTEGER REFERENCES repo(id),manifest BLOB UNIQUE,owner TEXT,fence INTEGER,lease_gen INTEGER,lease_nonce BLOB,state TEXT,deadline INTEGER);'
                    'CREATE TABLE clock(now INTEGER);INSERT INTO clock VALUES(0);INSERT INTO repo VALUES(1,1),(2,1);')
    d.execute("INSERT INTO train VALUES(1,1,?,'w',1,1,?,'running',2)", (b'a'*32,b'n'*32))
    d.execute("INSERT INTO train VALUES(2,2,?,'w',1,1,?,'running',2)", (b'b'*32,b'm'*32))
    d.executescript(SCHEMA)
    actual = (1,'w',1,1,b'a'*32,b'n'*32,b'k'*32)
    accepted = 0
    for mask in range(1 << 12):
        d.execute('SAVEPOINT x')
        args = list(actual)
        for i, v in enumerate([2,'other',2,2,b'b'*32,b'm'*32,b'z'*32]):
            if mask >> i & 1:
                args[i] = v
        if mask >> 7 & 1:
            d.execute('UPDATE repo SET generation=2 WHERE id=1')
        if mask >> 8 & 1:
            d.execute('UPDATE clock SET now=2')
        if mask >> 9 & 1:
            d.execute("UPDATE train SET state='queued' WHERE id=1")
        if mask >> 10 & 1:
            d.execute('UPDATE train SET lease_nonce=? WHERE id=1', (b'q'*32,))
        if mask >> 11 & 1:
            d.execute('UPDATE train SET fence=3 WHERE id=1')
        # Both complete lease identities are valid; partial substitutions are not.
        expected = ((mask & ~(1 << 6)) == 0 or (mask & (1+2+4+8+16+32+256)) == 49)
        result = d.execute(STORE, args).rowcount == 1
        assert result == expected, (mask, result)
        assert bool(d.execute(LOOKUP, args).fetchone()[0]) == expected
        if result:
            assert d.execute(STORE, args).rowcount == 0
            d.execute('UPDATE repo SET generation=3 WHERE id=?', (args[0],))
            assert not d.execute(LOOKUP, args).fetchone()[0]
            assert d.execute(STORE, args).rowcount == 0
            accepted += 1
        d.execute('ROLLBACK TO x')
        d.execute('RELEASE x')
    assert d.execute(STORE, actual).rowcount == 1
    for sql in ['DELETE FROM scheduler_cache_hint',
                'UPDATE scheduler_cache_hint SET generation=2',
                'INSERT OR REPLACE INTO scheduler_cache_hint SELECT * FROM scheduler_cache_hint']:
        try:
            d.execute(sql)
            raise AssertionError(sql)
        except sqlite3.IntegrityError:
            pass
    new = list(actual)
    new[2], new[5] = 2, b'p'*32
    d.execute('UPDATE train SET fence=2,lease_nonce=? WHERE id=1', (new[5],))
    assert d.execute(LOOKUP, new).fetchone()[0]
    assert not d.execute(LOOKUP, actual).fetchone()[0]
    d.execute('UPDATE repo SET generation=2 WHERE id=1')
    d.execute('UPDATE train SET lease_gen=2 WHERE id=1')
    new[3] = 2
    assert not d.execute(LOOKUP, new).fetchone()[0]
    assert d.execute(STORE, new).rowcount == 1
    assert d.execute('SELECT count(*) FROM scheduler_cache_hint').fetchone()[0] == 2
    d.close()
    assert accepted == 34
    print(dict(cases=4096, accepted=accepted, rejected=4096-accepted,
               lookup_checks=4096, append_only_controls=3,
               same_generation_reuse=True, invalidation=True))

if __name__ == '__main__':
    verify()
