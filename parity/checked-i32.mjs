// Proposed checked-i32 parity oracle; not a compiler or authenticated CI collector.
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
function corpus(){
 const min=-2147483648n,max=2147483647n;
 const values=[min,min+1n,-65536n,-1n,0n,1n,2n,65535n,max-1n,max];
 const result=[];
 for(const op of ["add","sub","mul","div","rem"])for(const a of values)for(const b of values){
  let expected;
  if((op==="div"||op==="rem")&&b===0n)expected={kind:"trap",code:"DIVIDE_BY_ZERO"};
  else if(op==="div"&&a===min&&b===-1n)expected={kind:"trap",code:"OVERFLOW"};
  else {
   const v=op==="add"?a+b:op==="sub"?a-b:op==="mul"?a*b:op==="div"?a/b:a%b;
   expected=v<min||v>max?{kind:"trap",code:"OVERFLOW"}:{kind:"value",value:String(v)};
  }
  result.push({id:`i32/${op}/${a}/${b}`,operation:op,left:String(a),right:String(b),expected});
 }
 return result;
}
function evaluate(cases,receipt,head,tree,corpusDigest){
 const backends=["java","rs","llvm","wasm","net","cranelift","forge","js","wasmtime"];
 const validSha=x=>typeof x==="string"&&/^[0-9a-f]{40}$/.test(x);
 if(!backends.includes(receipt.backend)||!validSha(head)||!validSha(tree)||receipt.head!==head||receipt.tree!==tree||receipt.corpus_sha256!==corpusDigest||!(/^[0-9a-f]{64}$/.test(corpusDigest))||receipt.scope!=="compiled_guest"||!Array.isArray(receipt.cases))return false;
 if(receipt.cases.length!==cases.length)return false;
 const expected=new Map(cases.map(c=>[c.id,c.expected])),seen=new Set();
 for(const c of receipt.cases){
  if(!c||!expected.has(c.id)||seen.has(c.id)||c.executed!==true)return false;
  seen.add(c.id); const e=expected.get(c.id),a=c.observed;
  if(!a||a.kind!==e.kind||(e.kind==="value"?a.value!==e.value:a.code!==e.code))return false;
 }
 return seen.size===cases.length;
}
const cases=corpus();
const digest=createHash('sha256').update(JSON.stringify(cases)).digest('hex');
if(process.argv[2]==='--emit'){console.log(JSON.stringify({schema_version:1,corpus_sha256:digest,cases},null,2));}
else if(process.argv[2]==='--verify'){
 const receipt=JSON.parse(readFileSync(process.argv[3],'utf8'));
 const pass=evaluate(cases,receipt,process.argv[4],process.argv[5],digest);
 console.log(JSON.stringify({structural_and_behavior_match:pass,authenticated_execution:false,backend:receipt.backend}));
 if(!pass)process.exitCode=1;
}else{
 const h='a'.repeat(40),t='b'.repeat(40);
 const fixture=b=>({backend:b,head:h,tree:t,corpus_sha256:digest,scope:'compiled_guest',cases:cases.map(c=>({id:c.id,executed:true,observed:{...c.expected}}))});
 const bs=["java","rs","llvm","wasm","net","cranelift","forge","js","wasmtime"];
 const mutations=[r=>r.head='d'.repeat(40),r=>r.tree='e'.repeat(40),r=>r.corpus_sha256='f'.repeat(64),r=>r.scope='host_only',r=>r.cases.pop(),r=>r.cases[1]=r.cases[0],r=>r.cases[0].executed=false,r=>r.cases[0].observed={kind:'value',value:'999'},r=>r.backend='unknown'];
 const positive=bs.filter(b=>evaluate(cases,fixture(b),h,t,digest)).length;
 const rejected=mutations.filter(m=>{const r=fixture('rs');m(r);return !evaluate(cases,r,h,t,digest)}).length;
 console.log(JSON.stringify({cases:cases.length,synthetic_receipts:positive,rejected_mutations:rejected,real_compiler_runs:0}));
 if(positive!==9||rejected!==mutations.length)process.exitCode=1;
}
