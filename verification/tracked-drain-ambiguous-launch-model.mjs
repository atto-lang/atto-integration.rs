// Abstract launch journal and conservative recovery. No OS process proof.
// Every transition is interleaved with drain, cancellation and observations.
import assert from 'node:assert/strict';
const start={drain:false,claim:false,permit:false,phase:'none',clean:false,pending:false,acked:false};
function transitions(s){
 const out=[];
 const add=(name,p)=>out.push([name,{...s,...p}]);
 if(!s.drain)add('drain',{drain:true});
 if(!s.claim&&!s.pending&&!s.acked)add('register',{claim:true});
 if(s.claim&&!s.clean&&!s.permit&&!s.drain&&!s.pending&&!s.acked)add('permit',{permit:true,phase:'unknown'});
 if(s.permit&&s.phase==='unknown'){
   add('spawn-success',{phase:'live'});
   add('spawn-error',{phase:'ambiguous'});
 }
 if(s.phase==='live')add('exit',{phase:'exited'});
 // External reconciliation is abstract trusted evidence, not merely an error.
 if(s.phase==='ambiguous')add('trusted-no-spawn-evidence',{phase:'reconciled'});
 if(s.claim&&!s.clean&&s.drain&&!s.permit)add('abandon-unpermitted',{clean:true});
 if(s.claim&&!s.clean&&['exited','reconciled'].includes(s.phase))add('trusted-cleanup',{clean:true});
 if(!s.pending&&!s.acked)add('request',{pending:true});
 if(s.pending&&(!s.claim||s.clean))add('ack',{pending:false,acked:true});
 return out;
}
const key=s=>JSON.stringify(s);
const todo=[[start,[]]],seen=new Set([key(start)]);
let edges=0,ambiguous=0,abandon=0,negative=0;
let mutantWitness;
for(let i=0;i<todo.length;i++){
 const [s,path]=todo[i];
 assert(!(s.clean&&['unknown','live','ambiguous'].includes(s.phase)));
 assert(!(s.acked&&s.claim&&!s.clean));
 if(s.phase==='ambiguous'){
   ambiguous++;
   assert(s.permit&&!s.clean&&!s.acked);
   assert(!transitions(s).some(([n])=>n==='abandon-unpermitted'||n==='ack'));
   // Mutant treating failed spawn as cleanup: leaves unknown physical outcome.
   if(s.drain){negative++;mutantWitness??=path;}
 }
 for(const [n,t] of transitions(s)){
   edges++;
   if(s.drain)assert(n!=='permit');
   if(n==='abandon-unpermitted'){abandon++;assert(!s.permit&&s.drain);}
   if(n==='spawn-error')assert(t.permit&&t.claim&&!t.clean);
   if(!seen.has(key(t))){seen.add(key(t));todo.push([t,[...path,n]]);}
 }
}
assert(ambiguous>0&&abandon>0&&negative>0);
console.log(JSON.stringify({states:seen.size,edges,ambiguous,abandon,negative,mutantWitness},null,2));
