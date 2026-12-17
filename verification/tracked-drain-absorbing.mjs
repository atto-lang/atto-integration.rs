// Standalone bounded abstract model, not Rust/SQL refinement or OS exit proof.
// Run: node verification/tracked-drain-absorbing.mjs
// All eight local bit patterns are admitted conservatively; identity and historical
// ledger details are abstracted. Drain is already installed and cannot be removed.
function verifyTrackedDrain() {
  // Conservative abstract post-drain relation: three independent repository slots.
  // R=logical lease, W=registered worker debt, C=cancellation debt.
  const R=1,W=2,C=4,mask=7,slots=3;
  const events=["acquire","renew","register","authorizeLaunch","requestCancel","reapStale","release","cleanup","ack","staleIdentity"];
  function step(s,e) {
    switch(e) {
      case "acquire": case "renew": case "authorizeLaunch": case "staleIdentity": return s;
      case "register": return (s&R)&&!(s&(W|C)) ? s|W : s;
      case "requestCancel": return s&R ? s|C : s;
      case "reapStale": return s&R ? (s&~R)|C : s;
      case "release": return s&~R;
      case "cleanup": return s&~W;
      case "ack": return (s&C)&&!(s&W) ? s&~(R|C) : s;
      default: throw Error("unknown event");
    }
  }
  const check=(condition,message)=>{if(!condition)throw Error(message)};
  let transitions=0,zeroTransitions=0,legacyFalse=0,omission=[0,0,0];
  for(let state=0;state<(1<<(slots*3));state++){
    const counts=[0,0,0];
    for(let k=0;k<slots;k++)for(let b=0;b<3;b++)counts[b]+=(state>>(k*3+b))&1;
    const quiet=counts.every(x=>x===0);
    check(quiet===(state===0),"count equivalence");
    if(!counts[0]&&!quiet)legacyFalse++;
    for(let b=0;b<3;b++)if(!quiet&&counts.every((x,i)=>i===b||!x))omission[b]++;
    for(let k=0;k<slots;k++)for(const event of events){
      const shift=k*3,old=(state>>shift)&mask,next=step(old,event);
      const after=(state&~(mask<<shift))|(next<<shift);
      transitions++;
      if(quiet){zeroTransitions++;check(after===0,"quiescence not absorbing")}
      check((after&~(mask<<shift))===(state&~(mask<<shift)),"unrelated slot changed");
      if(event==="acquire"||event==="renew"||event==="authorizeLaunch"||event==="staleIdentity")check(after===state,"blocked event mutated state");
      if(event==="reapStale"&&(old&R))check(!(next&R)&&(next&C),"reap lost debt");
      if(event==="ack"&&(old&W))check(next===old,"ack before worker cleanup");
    }
  }
  check(legacyFalse>0&&omission.every(x=>x>0),"negative control missing");
  return {states:1<<(slots*3),transitions,zeroTransitions,legacyFalse,omission};
}
console.log(JSON.stringify(verifyTrackedDrain()));

// Independent graph census; existential progress, not fairness or guaranteed worker exit.
function verifyDrainProgressAndMutations(){
 const events=["acquire","renew","register","authorizeLaunch","requestCancel","reapStale","release","cleanup","ack","staleIdentity"];
 const step=(s,e,m="")=>{
  switch(e){
   case "acquire":return m==="acquire-after-drain"?s|1:s;
   case "renew":case "authorizeLaunch":case "staleIdentity":return s;
   case "register":return (s&1)&&!(s&6)?s|2:s;
   case "requestCancel":return s&1?s|4:s;
   case "reapStale":return s&1?(s&~1)|(m==="lost-reap-debt"?0:4):s;
   case "release":return m==="stuck-release"?s:s&~1;
   case "cleanup":return m==="stuck-cleanup"?s:s&~2;
   case "ack":return m==="stuck-ack"?s:(s&4)&&(!(s&2)||m==="premature-ack")?s&~5:s;
   default:throw Error("unknown event");
  }
 };
 const require=(b,msg)=>{if(!b)throw Error(msg)};
 function audit(m=""){
  const n=512,reverse=Array.from({length:n},()=>[]);let edges=0;
  for(let s=0;s<n;s++)for(let k=0;k<3;k++)for(const e of events){
   const shift=k*3,a=(s>>shift)&7,b=step(a,e,m),t=(s&~(7<<shift))|(b<<shift);
   require(s!==0||t===0,"zero not absorbing");
   if(e==="reapStale"&&(a&1))require(!(b&1)&&(b&4),"lost reap debt");
   if(e==="ack"&&(a&2))require(b===a,"early acknowledgement");
   if(e==="release")require(b===(a&~1),"release failed to settle logical debt");
   reverse[t].push(s);edges++;
  }
  const distance=Array(n).fill(-1),queue=[0];distance[0]=0;
  for(let i=0;i<queue.length;i++)for(const pred of reverse[queue[i]])if(distance[pred]<0){distance[pred]=distance[queue[i]]+1;queue.push(pred)}
  require(queue.length===n,"no abstract cleanup path");
  require(Math.max(...distance)<=9,"cleanup path exceeds bound");
  return {states:n,edges,reachable:queue.length,maxShortestPath:Math.max(...distance)};
 }
 const baseline=audit(),mutants={};
 for(const m of ["acquire-after-drain","lost-reap-debt","premature-ack","stuck-release","stuck-cleanup","stuck-ack"]){
  try{audit(m)}catch(e){mutants[m]=String(e.message)}
  require(Object.hasOwn(mutants,m),"undetected mutation "+m);
 }
 return {baseline,mutants};
}
console.log(JSON.stringify(verifyDrainProgressAndMutations()));
