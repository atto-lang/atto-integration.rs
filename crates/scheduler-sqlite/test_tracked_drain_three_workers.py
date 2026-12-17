"""Bounded abstract shutdown verification; not a concrete SQL refinement proof."""
from collections import deque

N = 3
ALL = (1 << N) - 1
INITIAL = (False, False, ALL, 0, 0, 0)
EVENTS = [('drain', 0), ('expire', 0)] + [(op, 1 << i) for i in range(N) for op in ('request', 'cleanup', 'ack')]


def step(s, event, mutant=None):
    drain, expired, running, cleaned, requested, acked = s
    op, bit = event
    if op == 'drain':
        drain = True
    elif op == 'expire':
        expired = True
    elif op == 'request' and running & bit and not expired:
        requested |= bit
    elif op == 'cleanup':
        cleaned |= bit
    elif op == 'ack' and requested & bit and (cleaned & bit or mutant == 'early_ack'):
        acked |= bit
        running &= ~bit
    if drain and expired:
        if mutant != 'drop_debt':
            requested |= running
        running = 0
    return drain, expired, running, cleaned, requested, acked


def check(s, nxt, mutant):
    d, e, r, c, q, a = nxt
    assert not (a & ~c or a & ~q or a & r), 'ack ownership'
    assert not (s[0] and not d or s[1] and not e), 'monotonic flags'
    assert not (s[3] & ~c or s[4] & ~q or s[5] & ~a), 'monotonic debt'
    assert not (d and e and r), 'expired running'
    if d and e:
        assert (q | a) == ALL, 'lost cancellation debt'
    if d:
        counts = [r.bit_count(), N-c.bit_count(), (q & ~a).bit_count()]
        observed = not any(v for i, v in enumerate(counts) if mutant != ('omit_running','omit_worker','omit_cancel')[i])
        expected = r == 0 and c == ALL and q == a
        assert observed == expected, 'false quiescence'
        finish = nxt
        for ev in [('expire', 0)] + [('cleanup', 1 << i) for i in range(N)] + [('ack', 1 << i) for i in range(N)]:
            finish = step(finish, ev, mutant)
        assert finish[2] == 0 and finish[3] == ALL and finish[4] == finish[5], 'conditional completion'


def explore(mutant=None):
    seen = {INITIAL}
    queue = deque([INITIAL])
    edges = 0
    while queue:
        state = queue.popleft()
        for event in EVENTS:
            nxt = step(state, event, mutant)
            check(state, nxt, mutant)
            edges += 1
            if nxt not in seen:
                seen.add(nxt)
                queue.append(nxt)
    return len(seen), edges


if __name__ == '__main__':
    print('baseline', explore())
    for mutant in ('early_ack', 'drop_debt', 'omit_running', 'omit_worker', 'omit_cancel'):
        try:
            result = explore(mutant)
        except AssertionError as exc:
            assert mutant != 'omit_worker', (mutant, exc)
            print('detected', mutant, str(exc))
        else:
            assert mutant == 'omit_worker', (mutant, result)
            print('survived', mutant, result)
    # Independent status contract: no claim all triples are reachable in SQL.
    from itertools import product
    for omit in range(3):
        witnesses = [v for v in product(range(N+1), repeat=3)
                     if (not any(v)) != (not any(n for i, n in enumerate(v) if i != omit))]
        assert len(witnesses) == N
        print('status contract omission', omit, 'witnesses', len(witnesses))
