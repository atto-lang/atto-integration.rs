import {isolateBatch} from './batch-isolation.mjs';
const assert=(v,m)=>{if(!v)throw Error(m)};
let graphs=0,scenarios=0,queries=0;
for(let n=1;n<=5;n++){
 const edges=n*(n-1)/2;
 for(let mask=0;mask<2**edges;mask++){
  let bit=0;const cs=Array.from({length:n},(_,i)=>({id:String(i),depends_on:Array.from({length:i},(_,j)=>j).filter(()=>((mask>>bit++)&1)===1).map(String)}));graphs++;
  for(let fault=0;fault<2**n;fault++){
   const obs=[];let result;
   for(let k=0;k<32;k++){
    result=isolateBatch(cs,obs);assert(result.promotion_allowed===false,"promotion authorized");if(!result.next)break;
    const s=new Set(result.next);assert(result.next.every(id=>cs[Number(id)].depends_on.every(d=>s.has(d))),"dependency omitted");assert(!obs.some(o=>JSON.stringify(o.ids)===JSON.stringify(result.next)),"duplicate query");
    obs.push({ids:result.next,status:result.next.some(id=>fault&(1<<Number(id)))?"FAIL":"PASS"});queries++;
   }
   assert(!result.next,"nontermination");assert((result.status==="FULL_GROUP_PASS_RECORDED")===(fault===0),"wrong full-group status");scenarios++;
  }
 }
}
const c=[{id:"a",depends_on:[]},{id:"b",depends_on:["a"]}];
const controls=[isolateBatch(c,[{ids:["a","b"],status:"NOT_EXECUTED"}]).status==="UNRESOLVED_INFRASTRUCTURE",isolateBatch(c,[{ids:["a","b"],status:"PENDING"}]).next===null,isolateBatch(c,[{ids:["b"],status:"PASS"}]).status==="BLOCKED",isolateBatch(c,[{ids:["a","b"],status:"PASS"},{ids:["a","b"],status:"FAIL"}]).status==="BLOCKED",isolateBatch(c,[{ids:["a","b"],status:"FAIL"}],1).status==="BUDGET_EXHAUSTED",isolateBatch([{id:"b",depends_on:["a"]},{id:"a",depends_on:[]}],[]).status==="BLOCKED",isolateBatch([{id:"a",depends_on:[]},{id:"b",depends_on:[]}],[{ids:["a","b"],status:"FAIL"},{ids:["a"],status:"PASS"},{ids:["b"],status:"PASS"}]).status==="ISOLATION_COMPLETE"];assert(controls.every(Boolean),"control failed");console.log(JSON.stringify({graphs,scenarios,queries,controls:controls.length}));
