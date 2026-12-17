// Abstract conditional settlement theorem. Run: node verification/tracked-drain-conditional-settlement.mjs
// Assumes durable drain, finite independent slots, no new debt after lease settlement,
// and each slot eventually receives release, then cleanup, then acknowledgement.
// Arbitrary finite interference is included by closure. No fairness, real exit, SQL refinement,
// authentication, distributed fencing or unconditional termination is claimed.
function verify(){
 const R=1,W=2,C=4;
 const events=["acquire","renew","register","authorizeLaunch","requestCancel","reapStale","release","cleanup","ack","staleIdentity"];
 function step(s,e,m=""){
  switch(e){
   case "acquire":return m==="late-acquire"?s|R:s;
   case "renew":case "authorizeLaunch":case "staleIdentity":return s;
   case "register":return ((s&R)||m==="late-register")&&!(s&(W|C))?s|W:s;
   case "requestCancel":return s&R?s|C:s;
   case "reapStale":return s&R?(s&~R)|C:s;
   case "release":return m==="lost-release"?s:s&~R;
   case "cleanup":return m==="lost-cleanup"?s:s&~W;
   case "ack":return (s&C)&&!(s&W)&&m!=="lost-ack"?s&~(R|C):s;
   default:throw Error("unknown event");
  }
 }
 function require(b,msg){if(!b)throw Error(msg)}
 function audit(m=""){
  let edges=0,phaseChecks=0,settlements=0;
  // Reflexive transitive closure: arbitrary finite interference, not a fixed depth.
  function closure(initial){
   const seen=new Set(initial),q=[...seen];
   for(let i=0;i<q.length;i++)for(const e of events){
    const n=step(q[i],e,m);edges++;
    if(!seen.has(n)){seen.add(n);q.push(n)}
   }
   return q;
  }
  for(let s=0;s<8;s++){
   let states=[s];
   for(const [event,forbidden] of [["release",R],["cleanup",R|W],["ack",R|W|C]]){
    states=closure(states).map(x=>step(x,event,m));settlements+=states.length;
    states=closure(states);
    for(const x of states){phaseChecks++;require(!(x&forbidden),event+" phase invariant violated")}
   }
   require(states.length===1&&states[0]===0,"terminal state not unique");
  }
  // Lift the invariant across independent slots: other slots cannot recreate settled debt.
  let composed=0;
  for(let s=0;s<512;s++){
   let t=s;
   for(let k=0;k<3;k++)for(const e of ["release","cleanup","ack"]){
    const shift=3*k,mask=7<<shift;
    t=(t&~mask)|(step((t>>shift)&7,e,m)<<shift);composed++;
   }
   require(t===0,"composition failed");
  }
  return {initialLocalStates:8,closureEdgeVisits:edges,phaseChecks,guaranteedEventApplications:settlements,globalStates:512,composedSettlements:composed};
 }
 const baseline=audit(),mutants={};
 for(const m of ["late-acquire","late-register","lost-release","lost-cleanup","lost-ack"]){
  try{audit(m)}catch(e){mutants[m]=e.message}
  require(Object.hasOwn(mutants,m),"undetected mutation "+m);
 }
 return {baseline,mutants};
}
console.log(JSON.stringify(verify()));
