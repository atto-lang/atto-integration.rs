// Exhaustive compositional drain model including legacy split registration.
// Model only: no Rust/SQLite or process execution. Each worker represents an
// independent repository with one acquired lease; no new acquisitions after
// drain, no clock stuttering, no descendants or untrusted cleanup assertions.
import assert from 'node:assert/strict';
// U=unclaimed, C=claimed only, A=authorized, L=live, E=exit/no-spawn, F=clean.
const initial={r:true,c:false,p:'U'};
const debt=w=>['C','A','L','E'].includes(w.p);
const potential=w=>w.r&&!w.c&&w.p==='U'?5:0;
const rank=w=>(w.r?(w.c?2:3):w.c?1:0)+potential(w)+({C:4,A:3,L:2,E:1}[w.p]??0);
const terminal=w=>!w.r&&!w.c&&!debt(w);
function step(w,drain){
  const out=[];
  const add=(name,patch)=>out.push([name,{...w,...patch}]);
  // Legacy register_worker SQL has no drain-marker predicate. Authorization does.
  if(w.r&&!w.c&&w.p==='U')add('register',{p:'C'});
  if(!drain&&w.r&&!w.c&&w.p==='C')add('authorize',{p:'A'});
  if(w.p==='C'||w.p==='A')add('no-spawn',{p:'E'});
  if(w.p==='A')add('spawn',{p:'L'});
  if(w.p==='L')add('exit',{p:'E'});
  if(w.p==='E')add('cleanup',{p:'F'});
  if(w.r&&!w.c)add('request',{c:true});
  if(w.r){add('reap',{r:false,c:true});add('legacy-release',{r:false});}
  if(w.c&&!debt(w))add('ack',{r:false,c:false});
  if(w.r&&!w.c&&!debt(w))add('settle',{r:false});
  return out;
}
const key=w=>JSON.stringify(w);
const local=[initial],seen=new Set([key(initial)]);
for(let i=0;i<local.length;i++)for(const [,v] of step(local[i],false)){
  if(!seen.has(key(v))){seen.add(key(v));local.push(v);}
}
let edges=0,lateClaims=0,oldRankFailures=0;
const oldRank=w=>(w.r?(w.c?2:3):w.c?1:0)+({C:4,A:3,L:2,E:1}[w.p]??0);
for(const w of local){
  assert((rank(w)===0)===terminal(w));
  const next=step(w,true);
  assert((next.length===0)===terminal(w));
  for(const [n,v] of next){
    assert(seen.has(key(v)));
    assert(rank(v)<rank(w),[w,n,v]);
    assert(n!=='authorize');
    if(n==='register')lateClaims++;
    if(oldRank(v)>=oldRank(w))oldRankFailures++;
    edges++;
  }
}
assert(lateClaims>0&&oldRankFailures>0);
// Sum of nonnegative local ranks is zero iff all workers are quiescent.
// An interleaving changes exactly one component by a strictly negative delta.
// Thus the single-component exhaustive check lifts to arbitrary finite N
// under the independent-repository assumptions. Also enumerate multisets
// of up to five components as a check on the compositional argument.
const census=[];
for(let n=1;n<=5;n++){
  let states=0,transitions=0,maxRank=0,terminalStates=0;
  function visit(start,left,rs,allTerminal,enabled){
    if(left===0){
      states++;transitions+=enabled;maxRank=Math.max(maxRank,rs);
      assert((rs===0)===allTerminal);
      assert((enabled===0)===allTerminal);
      terminalStates+=Number(allTerminal);
      return;
    }
    for(let j=start;j<local.length;j++){
      const w=local[j];
      visit(j,left-1,rs+rank(w),allTerminal&&terminal(w),enabled+step(w,true).length);
    }
  }
  visit(0,n,0,true,0);
  census.push({n,states,transitions,maxRank,terminalStates});
}
console.log(JSON.stringify({localStates:local.length,localEdges:edges,lateClaims,oldRankFailures,census},null,2));
