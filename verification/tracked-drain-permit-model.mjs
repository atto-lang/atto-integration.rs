// Independent finite-state reference for the permit-to-spawn gap.
// Run: node verification/tracked-drain-permit-model.mjs
// Abstract model only: does not execute Rust, SQLite, or OS process supervision.
// Assumptions: trusted direct-child launcher; cleanup confirmed only after exit
// or a definite no-spawn decision; no descendants or restored snapshots.
import assert from 'node:assert/strict';

const initial = { drain: false, workers: Array.from({length:2}, () => ({ running:true, phase:0, pending:false })) };
// phase 0 unclaimed; 1 authorized; 2 child alive; 3 exit/no-spawn established;
// 4 cleanup confirmed. Phase 1 may still spawn after drain commits.
function transitions(s) {
  const out = [];
  if (!s.drain) out.push(['drain', {...s, drain:true}]);
  for (let i=0; i<s.workers.length; i++) {
    const w=s.workers[i];
    const step=(name, patch)=>out.push([name+':'+i,{...s,workers:s.workers.map((x,j)=>i===j?{...x,...patch}:x)}]);
    if (!s.drain && w.running && w.phase===0 && !w.pending) step('authorize',{phase:1});
    if (w.phase===1) { step('spawn',{phase:2}); step('definite-no-spawn',{phase:3}); }
    if (w.phase===2) step('exit',{phase:3});
    if (w.phase===3) step('cleanup',{phase:4});
    if (w.running && !w.pending) step('request',{pending:true});
    if (w.running) {
      step('expire-and-reap',{running:false,pending:true});
      // The legacy release path can leave an outstanding registered claim.
      step('legacy-release',{running:false});
    }
    if (w.pending && (w.phase===0 || w.phase===4)) step('ack',{pending:false,running:false});
    if (w.running && !w.pending && (w.phase===0 || w.phase===4)) step('settle',{running:false});
  }
  return out;
}
function counts(s) {
  return [s.workers.filter(w=>w.running).length,
    s.workers.filter(w=>w.phase>=1&&w.phase<=3).length,
    s.workers.filter(w=>w.pending).length];
}
const key = s=>JSON.stringify(s);
const seen=new Set([key(initial)]), todo=[[initial,[]]];
const witnesses={};
let edges=0,drained=0,quiescent=0;
for(let j=0;j<todo.length;j++){
  const [s,path]=todo[j], [r,w,c]=counts(s);
  if(s.drain){
    drained++;
    const q=r===0&&w===0&&c===0;
    const physical=s.workers.some(x=>x.phase===2);
    const unresolved=s.workers.some(x=>x.phase>=1&&x.phase<=3);
    if(q){
      quiescent++;
      assert(!physical&&!unresolved&&!s.workers.some(x=>x.pending));
      assert(!transitions(s).some(([n])=>n.startsWith('spawn:')||n.startsWith('authorize:')));
    }
    if(r===0&&!q&&!witnesses.leaseOnly) witnesses.leaseOnly=path;
    if(r===0&&c===0&&w>0&&!witnesses.omitWorker) witnesses.omitWorker=path;
    if(r===0&&w===0&&c>0&&!witnesses.omitCancellation) witnesses.omitCancellation=path;
    if(r>0&&w===0&&c===0&&!witnesses.omitRunning) witnesses.omitRunning=path;
    if(s.workers.some(x=>x.phase===1)&&transitions(s).some(([n])=>n.startsWith('spawn:'))&&!witnesses.lateSpawn) witnesses.lateSpawn=path;
  }
  for(const [name,next] of transitions(s)){
    edges++;
    if(s.drain) assert(!name.startsWith('authorize:'));
    const k=key(next);if(!seen.has(k)){seen.add(k);todo.push([next,[...path,name]]);}
  }
}
for(const n of ['leaseOnly','omitWorker','omitCancellation','omitRunning','lateSpawn']) assert(witnesses[n],n);
console.log(JSON.stringify({states:seen.size,edges,drained,quiescent,witnesses},null,2));

// Strict ranking for the drained subgraph. This excludes stuttering and
// assumes external spawn resolution, child exit and trusted cleanup can occur.
// No wall-clock bound or unconditional real-process liveness is claimed.
function rank(s) {
  return s.workers.reduce((sum,w) => sum
    + (w.running ? (w.pending ? 2 : 3) : (w.pending ? 1 : 0))
    + (w.phase >= 1 && w.phase <= 3 ? 4-w.phase : 0), 0);
}
let rankedEdges=0, maxRank=0, deadlocks=0;
const mutantDeadlocks={exit:0,cleanup:0,launchResolution:0};
for (const [s] of todo) {
  if (!s.drain) continue;
  const r=rank(s);
  maxRank=Math.max(maxRank,r);
  const q=counts(s).every(x=>x===0);
  const next=transitions(s);
  assert((r===0)===q);
  assert((next.length===0)===q);
  if (!q && next.length===0) deadlocks++;
  for (const [,t] of next) {
    assert(t.drain);
    assert(rank(t)<r);
    rankedEdges++;
  }
  if (!q) {
    if (!next.some(([n])=>!n.startsWith('exit:'))) mutantDeadlocks.exit++;
    if (!next.some(([n])=>!n.startsWith('cleanup:'))) mutantDeadlocks.cleanup++;
    if (!next.some(([n])=>!n.startsWith('spawn:')&&!n.startsWith('definite-no-spawn:'))) mutantDeadlocks.launchResolution++;
  }
}
assert(deadlocks===0);
assert(Object.values(mutantDeadlocks).every(x=>x>0));
console.log(JSON.stringify({rankedEdges,maxRank,deadlocks,mutantDeadlocks},null,2));
