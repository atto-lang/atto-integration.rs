from collections import deque
# Each distinct repository has one lease epoch. Flags: running, claim,
# launch intent, cleanup, cancellation request, acknowledgement, stale.
ZERO=(0,)*7

def change(w, **kw):
    a=list(w)
    for k,v in kw.items(): a[int(k[1:])]=v
    return tuple(a)

def transitions(w,draining):
    r,c,l,x,q,a,s=w
    if not draining and w==ZERO: yield 'acquire',(1,0,0,0,0,0,0)
    if r and not s and not c and not q: yield 'register',change(w,i1=1)
    if r and not s and c and not x and not q and not l and not draining: yield 'authorize',change(w,i2=1)
    if c and not x: yield 'cleanup',change(w,i3=1)
    if r and not s and not q: yield 'request',change(w,i4=1)
    if r and not s: yield 'expire',change(w,i6=1)
    if r and s: yield 'reap',change(w,i0=0,i4=1)
    if q and not a and not(c and not x): yield 'ack',change(w,i0=0,i5=1)
    if r and not s and not q and not(c and not x): yield 'settle',change(w,i0=0,i6=1)
    # Legacy release is only safe after external cleanup; a durable claim
    # may still await journal confirmation. Model the SQL transition only.
    if r and not s: yield 'legacy_release',change(w,i0=0,i6=1)

def debt(ws):
    return (sum(w[0] for w in ws),sum(w[1] and not w[3] for w in ws),sum(w[4] and not w[5] for w in ws))

def edges(state):
    d,ws=state
    if not d: yield 'drain',(True,ws)
    for i,w in enumerate(ws):
        for action,n in transitions(w,d):
            yield action,(d,ws[:i]+(n,)+ws[i+1:])

def finish_drain(ws):
    # Conditional progress witness, not a fairness or OS cleanup guarantee.
    # Assume expiry, reaping, actual worker cleanup and ack can be performed.
    steps=0
    for i,w in enumerate(ws):
        for action in ('expire','reap','cleanup','ack'):
            nxt=dict(transitions(w,True)).get(action)
            if nxt is not None:
                w=nxt
                steps+=1
        ws=ws[:i]+(w,)+ws[i+1:]
    assert not any(debt(ws)),ws
    return steps

def main():
    start=(False,(ZERO,)*3); seen={start}; todo=deque([start]); count=0; qcount=0; witness=[None]*3; draining_states=0; max_finish_steps=0
    while todo:
        state=todo.popleft(); d,ws=state; counts=debt(ws); quiet=d and not any(counts)
        if quiet: qcount+=1
        if d:
            draining_states+=1
            max_finish_steps=max(max_finish_steps,finish_drain(ws))
            for i in range(3):
                if counts[i] and all(not counts[j] for j in range(3) if j!=i): witness[i]=witness[i] or counts
        for action,n in edges(state):
            count+=1
            if d: assert n[0] and action not in ('acquire','authorize')
            if quiet: assert n[0] and not any(debt(n[1])),(state,action,n)
            for w in n[1]:
                r,c,l,x,q,a,s=w
                assert not l or c
                assert not x or c
                assert not a or (q and (not c or x))
            if n not in seen: seen.add(n);todo.append(n)
    assert all(witness),witness
    assert max_finish_steps <= 12
    print(dict(states=len(seen),transitions=count,quiescent_states=qcount,omission_controls=witness,draining_states=draining_states,max_finish_steps=max_finish_steps))
if __name__=='__main__': main()
