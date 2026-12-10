"""Bounded rank proof over the two-worker shutdown model, not runtime liveness."""
from test_tracked_drain_repeated import EVENTS, counts, explore, step


def rank(state):
    draining, expired, running, cleaned, requested, acked = state
    assert draining
    return (int(not expired) + running.bit_count() + 2 - cleaned.bit_count()
            + (running & ~requested).bit_count()
            + ((running | requested) & ~acked).bit_count())


def main():
    paths, _ = explore()
    states = [s for s in paths if s[0]]
    edges = progress = stutters = complete = incomplete = 0
    for state in states:
        before = rank(state)
        done = counts(state) == (0, 0, 0)
        complete += done
        incomplete += not done
        successors = [step(state, event)[0] for event in EVENTS]
        if not done:
            assert any(rank(s) < before for s in successors), state
            # A repeated drain can stutter forever: no unconditional liveness.
            assert step(state, 'drain')[0] == state
        for nxt in successors:
            assert nxt[0]
            assert rank(nxt) <= before, (state, nxt)
            if nxt != state:
                assert rank(nxt) < before, (state, nxt)
                progress += 1
            else:
                stutters += 1
            if done:
                assert counts(nxt) == (0, 0, 0), (state, nxt)
            edges += 1
    assert incomplete and complete and progress and stutters
    print(dict(draining_states=len(states), transitions=edges,
               state_changing=progress, stuttering=stutters,
               quiescent=complete, nonquiescent=incomplete,
               max_rank=max(map(rank, states))))


if __name__ == '__main__':
    main()
