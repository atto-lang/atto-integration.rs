"""Exhaustive finite N-worker progress model, not implementation refinement."""
from collections import deque


def step(n, state, event):
    d, e, r, c, q, a = state
    op, i = event
    bit = 1 << i
    if op == 'drain':
        d = True
    elif op == 'expire':
        e = True
    elif op == 'request' and r & bit and not e and not q & bit:
        q |= bit
    elif op == 'cleanup':
        c |= bit
    elif op == 'ack' and q & c & bit and not a & bit:
        a |= bit
        r &= ~bit
    if d and e:
        q |= r
        r = 0
    return d, e, r, c, q, a


def debt(n, s):
    _, _, r, c, q, a = s
    return r.bit_count(), n-c.bit_count(), (q & ~a).bit_count()


def rank(n, s):
    _, e, r, c, q, a = s
    return (int(not e) + r.bit_count() + n-c.bit_count()
            + (r & ~q).bit_count() + ((r | q) & ~a).bit_count())


def verify(n):
    events = [('drain', 0), ('expire', 0)] + [
        (op, i) for i in range(n) for op in ('request', 'cleanup', 'ack')]
    initial = (False, False, (1 << n)-1, 0, 0, 0)
    seen = {initial}
    todo = deque([initial])
    edges = drain_edges = changes = stutters = drained = unfair = 0
    while todo:
        s = todo.popleft()
        d, e, r, c, q, a = s
        assert not (a & ~c or a & ~q or a & r)
        assert not (d and e and r)
        successors = [step(n, s, ev) for ev in events]
        edges += len(events)
        if d:
            done = not any(debt(n, s))
            drained += done
            if not done:
                assert any(rank(n, t) < rank(n, s) for t in successors)
                # An unfair scheduler can choose the drain self-loop forever.
                assert successors[0] == s
                unfair += 1
            for t in successors:
                drain_edges += 1
                if t == s:
                    stutters += 1
                else:
                    assert rank(n, t) < rank(n, s), (n, s, t)
                    changes += 1
                if done:
                    assert not any(debt(n, t))
            # Explicit progress schedule proves conditional completion.
            t = step(n, s, ('expire', 0))
            for op in ('cleanup', 'ack'):
                for i in range(n):
                    t = step(n, t, (op, i))
            assert not any(debt(n, t)), (n, s, t)
        for t in successors:
            if t not in seen:
                seen.add(t)
                todo.append(t)
    assert changes and stutters and unfair and drained
    return dict(workers=n, states=len(seen), edges=edges, drain_edges=drain_edges,
                rank_decreases=changes, stutters=stutters, quiescent_states=drained,
                unfair_self_loops=unfair)


if __name__ == '__main__':
    for n in range(1, 6):
        print(verify(n))
