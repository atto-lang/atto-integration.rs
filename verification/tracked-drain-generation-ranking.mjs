// Abstract one-incarnation-per-repository drain model. No OS/SQLite/Rust refinement claim.
// Drain and stale reaping are atomic; clock/generation stutters are allowed.
// U unclaimed, C claimed, A authorized, L live, E exit/no-spawn, F cleaned.
import assert from 'node:assert/strict';
const init={d:false,s:false,r:true,c:false,p:'U',permit:false};
const debt=w=>['C','A','L','E'].includes(w.p);
const done=w=>!w.r&&!w.c&&!debt(w);
const rank=w=>(w.r?(w.c?2:3):w.c?1:0)+(w.r&&!w.c&&!w.s&&w.p==='U'?5:0)+({C:4,A:3,L:2,E:1}[w.p]??0);
const key=w=>JSON.stringify(w);
function next(w,mutant=''){
  const out=[];
  function add(n,patch){
    const v={...w,...patch};
    if(v.d&&v.s&&v.r&&mutant!=='omit-reap'){v.r=false;v.c=true;}
    out.push([n,v]);
  }
  add('tick',{});
  add('invalidate',{s:true});
  add('drain',{d:true});
  if(w.r&&!w.c&&(!w.s||mutant==='stale-register')&&w.p==='U')add('register',{p:'C'});
  if((!w.d||mutant==='late-authorize')&&w.r&&!w.c&&!w.s&&w.p==='C')add('authorize',{p:'A',permit:true});
  if(w.d&&debt(w)&&(!w.permit||mutant==='abandon-permitted'))add('abandon',{p:'F'});
  if(w.p==='C'||w.p==='A')add('no-spawn',{p:'E'});
  if(w.p==='A')add('spawn',{p:'L'});
  if(w.p==='L')add('exit',{p:'E'});
  if(w.p==='E')add('cleanup',{p:'F'});
  if(w.r&&!w.c&&!w.s)add('request',{c:true});
  if(w.r&&!w.s)add('legacy-release',{r:false});
  if(w.c&&!debt(w))add('ack',{r:false,c:false});
  if(w.r&&!w.c&&!w.s&&!debt(w))add('settle',{r:false});
  return out;
}
const states=[init],seen=new Set([key(init)]);
let edges=0,drained=0,progress=0,stutters=0,zero=0,stale=0,late=0,abandon=0;
const controls={staleRegister:0,lateAuthorize:0,omitReap:0,abandonPermitted:0};
for(let i=0;i<states.length;i++){
  const w=states[i];
  assert(!w.d||!w.s||!w.r);
  if(w.d){drained++;assert((rank(w)===0)===done(w));}
  for(const [n,v] of next(w)){
    edges++;
    assert(!w.permit||v.permit); // launch intent is append-only
    assert(!['A','L'].includes(v.p)||v.permit);
    if(!seen.has(key(v))){seen.add(key(v));states.push(v);}
    if(n==='abandon'){assert(w.d&&debt(w)&&!w.permit&&v.p==='F'&&w.r===v.r&&w.c===v.c);abandon++;}
    if(w.d){
      assert(v.d);
      assert(rank(v)<=rank(w));
      assert(!done(w)||done(v));
      assert(n!=='authorize');
      if(rank(v)<rank(w))progress++;else stutters++;
      if(done(w))zero++;
      if(n==='register')late++;
    }
    if(w.s){assert(!['register','authorize','request','legacy-release','settle'].includes(n));stale++;}
  }
  if(w.d&&!done(w))assert(next(w).some(([,v])=>rank(v)<rank(w)));
  if(w.s&&next(w,'stale-register').some(([n])=>n==='register'))controls.staleRegister++;
  if(w.d&&next(w,'late-authorize').some(([n])=>n==='authorize'))controls.lateAuthorize++;
  if(next(w,'omit-reap').some(([,v])=>v.d&&v.s&&v.r))controls.omitReap++;
  if(w.permit&&next(w,'abandon-permitted').some(([n])=>n==='abandon'))controls.abandonPermitted++;
}
assert(Object.values(controls).every(n=>n>0));
assert(late>0&&stale>0&&stutters>0&&abandon>0);
const local=states.filter(w=>w.d);
let pairs=0,localEdges=0,globalExpiry=0,terminalPairs=0;
for(const a of local)for(const b of local){
  pairs++;
  const total=rank(a)+rank(b);
  assert((total===0)===(done(a)&&done(b)));
  if(total===0)terminalPairs++;
  for(const [w,other] of [[a,b],[b,a]])for(const [,v] of next(w)){
    assert(rank(v)+rank(other)<=total);localEdges++;
  }
  const av=next(a).find(([n])=>n==='invalidate')[1];
  const bv=next(b).find(([n])=>n==='invalidate')[1];
  assert(rank(av)+rank(bv)<=total);globalExpiry++;
}
console.log(JSON.stringify({states:states.length,edges,drained,progress,stutters,zero,stale,late,abandon,controls,pairs,localEdges,globalExpiry,terminalPairs}));
