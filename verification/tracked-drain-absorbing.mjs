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
