from collections import deque
N=3
ALL=(1<<N)-1
initial=(False,False,ALL,0,0,0)
events=[('drain',0),('expire',0)]+[(op,1<<i) for i in range(N) for op in ('request','cleanup','ack','cancel')]
def step(s,event):
    d,e,r,c,q,a=s
    op,b=event
    if op=='drain': d=True
    elif op=='expire': e=True
    elif op=='request' and r&b and not e: q|=b
    elif op=='cleanup': c|=b
    elif op=='ack' and q&c&b: a|=b; r&=~b
    elif op=='cancel' and r&b and not e: r&=~b
    if d and e: q|=r; r=0
    return d,e,r,c,q,a
seen={initial}; queue=deque([initial]); edges=0; witnesses=set(); worker_only=set()
while queue:
    s=queue.popleft()
    for event in events:
        t=step(s,event); edges+=1
        d,e,r,c,q,a=t
        assert not (a&~c or a&~q or a&r)
        assert not (s[3]&~c or s[4]&~q or s[5]&~a)
        assert not (d and e and r)
        if d:
            counts=(r.bit_count(),N-c.bit_count(),(q&~a).bit_count())
            expected=(r==0 and c==ALL and q==a)
            assert (counts==(0,0,0))==expected
            for i in range(3):
                if (not any(n for j,n in enumerate(counts) if j!=i)) != expected: witnesses.add(i)
            if r==0 and c!=ALL and q==a: worker_only.add(t)
            finish=t
            for ev in [('expire',0)]+[('cleanup',1<<i) for i in range(N)]+[('ack',1<<i) for i in range(N)]: finish=step(finish,ev)
            assert finish[2]==0 and finish[3]==ALL and finish[4]==finish[5]
        if t not in seen: seen.add(t); queue.append(t)
assert witnesses=={0,1,2}
print(dict(states=len(seen),transitions=edges,worker_only_states=len(worker_only),omissions_detected=len(witnesses)))
