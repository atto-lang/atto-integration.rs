"""Compositional proof of drain progress for arbitrary finite worker counts.

Checks the local invariant and additive rank obligations of an abstract model.
The global expiry flag is shared; expiration applies the local rule to every
worker simultaneously. This is not a proof of the scheduler implementation.
"""
from itertools import product
from test_tracked_drain_n import step


def valid(e, w):
    r, c, q, a = w
    return not (a and (not q or not c or r)) and not (e and r)


def rank(w):
    r, c, q, a = w
    return r + (1-c) + (r and not q) + ((r or q) and not a)


def quiet(w):
    r, c, q, a = w
    return not r and c and q == a


def local(e, w, event):
    r, c, q, a = w
    if event == 'request' and r and not e and not q:
        q = 1
    elif event == 'cleanup':
        c = 1
    elif event == 'ack' and q and c and not a:
        a, r = 1, 0
    elif event == 'expire':
        q, r = q | r, 0
    return (r, c, q, a)


def main():
    events = ('drain', 'expire', 'request', 'cleanup', 'ack')
    domain = [(e, w) for e in (0, 1) for w in product((0, 1), repeat=4)
              if valid(e, w)]
    checks = changes = stutters = 0
    for e, w in domain:
        assert (rank(w) == 0) == bool(quiet(w))
        for ev in events:
            ep = e or ev == 'expire'
            v = local(e, w, ev)
            # Check against the existing one-worker projection, including
            # invariant states not necessarily reachable from initial state.
            actual = step(1, (True, bool(e), *w), (ev, 0))
            assert actual == (True, bool(ep), *v), (e, w, ev, actual, v)
            assert valid(ep, v)
            assert rank(v) <= rank(w)
            if v != w:
                assert rank(v) < rank(w)
                changes += 1
            else:
                stutters += 1
            if quiet(w):
                assert quiet(v)
            if ev == 'expire':
                assert v[2] == (w[2] | w[0])
            checks += 1
        v = local(e, w, 'expire')
        v = local(True, v, 'cleanup')
        v = local(True, v, 'ack')
        assert quiet(v)
    # Negative controls: independently exhibit invalid ACK, lost debt, and
    # omission of cleanup from the local rank.
    assert not valid(False, (0, 0, 1, 1))
    assert local(False, (1, 0, 0, 0), 'expire') != (0, 0, 0, 0)
    w = (0, 0, 1, 0)
    v = local(True, w, 'cleanup')
    assert rank(w) - (1-w[1]) == rank(v) - (1-v[1])
    print(dict(local_states=len(domain), local_transitions=checks,
               strict_local_decreases=changes, local_stutters=stutters,
               negative_witnesses=3))


if __name__ == '__main__':
    main()
