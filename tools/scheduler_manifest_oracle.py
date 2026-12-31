"""Independent encoding oracle; not Rust execution or a cryptographic proof."""
import hashlib
import itertools
import struct

def u(n):
    return struct.pack('>Q', n)

def field(s):
    b = s.encode()
    return u(len(b)) + b

def seq(xs):
    return u(len(xs)) + b''.join(field(x) for x in sorted(xs))

def row(c):
    i, repo, rid, pr, base, head, deps, paths, backends = c
    return b''.join([field(i),field(repo),u(rid),u(pr),field(base),field(head),seq(deps),seq(paths),seq(backends)])

def batch(cs):
    return hashlib.sha256(b'atto-scheduler-batch-v1\0'+u(len(cs))+b''.join(row(c) for c in sorted(cs))).digest()

def manifest(cs,i):
    return hashlib.sha256(b'atto-scheduler-candidate-v1\0'+batch(cs)+field(i)).hexdigest()

a=('a','atto-lang/atto-source.rs',10,7,'a'*40,'b'*40,[],['src/b','src/a'],['rs','llvm'])
b=('b','atto-lang/atto-source.llvm',11,8,'c'*40,'d'*40,['a'],['src/c'],['llvm'])
base=batch([a,b])
assert base.hex()=='a91509b368a11a38b0258ee03e38d75b9b1d141b01e8b0aa1c5526d781c1b597'
assert manifest([a,b],'a')=='58af26b73470d1d857067d97712ff32cba3923eccbb7a2d89f17e25f9ffee54e'
assert manifest([a,b],'b')=='b50227bcbf8c1b36b5a9ac956d08e50ff8a69deaadb3c0a68077aecdf8d29949'
cases=0
for order in itertools.permutations([a,b]):
    for paths in itertools.permutations(a[7]):
        for backs in itertools.permutations(a[8]):
            x=list(a);x[7]=list(paths);x[8]=list(backs)
            assert batch([tuple(x) if c[0]=='a' else c for c in order])==base
            cases+=1
variants=['aa','atto-lang/other',12,99,'e'*40,'f'*40,['b'],['src/z'],['wasm']]
for mask in range(1,512):
    x=tuple(v if mask>>i&1 else a[i] for i,v in enumerate(variants))
    assert batch([x,b])!=base
print(dict(permutation_checks=cases,identity_mutation_masks=511,golden_vectors=3))
