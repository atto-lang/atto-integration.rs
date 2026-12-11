// Standalone finite-state reference; not SQLite/runtime refinement or CI proof.
// Run: node formal/tracked-drain-three-worker.mjs
function verifyDrain() {
  // Finite reference: no retries/replacements, atomic expiry, valid lease token.
  const R=1,C=2,L=4,X=8,Q=16,A=32;
  const debt=w=>[!!(w&R),!!(w&C)&&!(w&X),!!(w&Q)&&!(w&A)];
  const counts=ws=>ws.reduce((v,w)=>debt(w).map((x,i)=>v[i]+Number(x)),[0,0,0]);
  const zero=a=>a.every(x=>x===0);
  const actions=["register","launch","cleanup","request","expire","ack","settle","legacy-release"];
  function apply(w,a,d) {
    const [r,p,q]=debt(w);
    switch(a){
      case "register":return r&&!(w&C)&&!q?w|C:w;
      case "launch":return r&&p&&!q&&!(w&L)&&!d?w|L:w;
      case "cleanup":return p?w|X:w;
      case "request":return r&&!(w&Q)?w|Q:w;
      case "expire":return r?(w|Q)&~R:w;
      case "ack":return q&&!p?(w|A)&~R:w;
      case "settle":return r&&!p&&!(w&Q)?w&~R:w;
      // Compatibility API trusts external cleanup; may leave registry debt.
      case "legacy-release":return r?w&~R:w;
      default:throw Error(a);
    }
  }
  const workers=3,queue=[[false,Array(workers).fill(R)]],seen=new Set();
  const key=(d,w)=>`${+d}:${w.join(",")}`;
  seen.add(key(...queue[0]));
  let transitions=0,unchanged=0,quiescent=0,legacyFalseZeros=0,postQuiescent=0;
  const omitted=[0,0,0];
  const check=(v,msg)=>{if(!v)throw Error(msg);};
  for(let j=0;j<queue.length;j++){
    const [d,ws]=queue[j],c=counts(ws),complete=d&&zero(c);
    if(complete)quiescent++;
    if(d&&c[0]===0&&(c[1]||c[2]))legacyFalseZeros++;
    if(d&&!complete)for(let i=0;i<3;i++)if(c.every((n,k)=>k===i||n===0))omitted[i]++;
    for(const w of ws){
      check(!(w&L)||(w&C),"launch without registration");
      check(!(w&A)||((w&Q)&&!((w&C)&&!(w&X))),"ack without request/cleanup");
      check(!(w&X)||(w&C),"cleanup without registration");
    }
    const candidates=[[true,ws,"drain",-1]];
    for(let i=0;i<workers;i++)for(const action of actions){
      const next=ws.slice();next[i]=apply(ws[i],action,d);
      candidates.push([d,next,action,i]);
    }
    for(const [nd,nw,action,i] of candidates){
      transitions++;
      const nc=counts(nw);
      if(key(nd,nw)===key(d,ws))unchanged++;
      check(!d||nd,"drain reversed");
      if(d&&action==="launch")check(nw[i]===ws[i],"launch after drain");
      if(complete){postQuiescent++;check(nd&&zero(nc),"debt reappeared after quiescence");}
      const k=key(nd,nw);
      if(!seen.has(k)){seen.add(k);queue.push([nd,nw]);}
    }
  }
  check(omitted.every(x=>x>0),"missing omission counterexample");
  check(legacyFalseZeros>0,"missing legacy counterexample");
  return {workers,reachable_states:seen.size,transitions,unchanged_or_denied:unchanged,quiescent_states:quiescent,legacy_false_zero_states:legacyFalseZeros,omitting_one_counter_false_zero_states:omitted,post_quiescent_transitions:postQuiescent};
}
console.log(JSON.stringify(verifyDrain(), null, 2));
