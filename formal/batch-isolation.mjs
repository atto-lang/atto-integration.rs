// Read-only dependency-closed failure isolation, not a promotion gate.
function isolateBatch(candidates, observations, budget=31){
 const blocked=reason=>({status:"BLOCKED",reason,next:null,promotion_allowed:false});
 if(!Array.isArray(candidates)||!candidates.length||candidates.length>15||!Number.isSafeInteger(budget)||budget<1||!Array.isArray(observations)||observations.length>budget)return blocked("INVALID_INPUT");
 const ids=new Set(), deps=new Map();
 for(const c of candidates){
  if(!c||typeof c.id!=="string"||!c.id||ids.has(c.id)||!Array.isArray(c.depends_on)||new Set(c.depends_on).size!==c.depends_on.length||c.depends_on.some(d=>!ids.has(d)))return blocked("INVALID_DEPENDENCY_ORDER");
  ids.add(c.id);deps.set(c.id,c.depends_on);
 }
 const order=candidates.map(c=>c.id);
 const key=x=>JSON.stringify(x);
 function closed(set){const s=new Set(set);return order.filter(id=>s.has(id)).length===set.length&&set.every(id=>deps.get(id)?.every(d=>s.has(d)))&&key(order.filter(id=>s.has(id)))===key(set);}
 const known=new Map();
 for(const r of observations){
  if(!r||!Array.isArray(r.ids)||!r.ids.length||!closed(r.ids)||!["PASS","FAIL","NOT_EXECUTED","PENDING","UNKNOWN"].includes(r.status)||known.has(key(r.ids)))return blocked("INVALID_OBSERVATION");
  known.set(key(r.ids),r.status);
 }
 function closure(xs){const set=new Set(xs);for(let i=order.length-1;i>=0;i--)if(set.has(order[i]))for(const d of deps.get(order[i]))set.add(d);return order.filter(id=>set.has(id));}
 const queue=[order],visited=new Set(),leaves=[],passed=[],unresolved=[];
 while(queue.length){
  const group=queue.shift(),k=key(group);if(visited.has(k))continue;visited.add(k);
  const state=known.get(k);
  if(!state)return {status:observations.length>=budget?"BUDGET_EXHAUSTED":"TEST_REQUIRED",next:observations.length>=budget?null:group,passed,failed_groups:leaves,unresolved,promotion_allowed:false};
  if(state==="PASS"){passed.push(group);continue;}
  if(state!=="FAIL"){unresolved.push({ids:group,status:state});continue;}
  const middle=Math.floor(group.length/2);
  const children=[closure(group.slice(0,middle)),closure(group.slice(middle))].filter(c=>c.length&&c.length<group.length);
  // If the only strict subset passes, the original failure may involve a dependency interaction.
  leaves.push(group);
  for(const child of children)queue.push(child);
 }
 const full=known.get(key(order));
 return {status:full==="PASS"?"FULL_GROUP_PASS_RECORDED":unresolved.length?"UNRESOLVED_INFRASTRUCTURE":"ISOLATION_COMPLETE",next:null,passed,failed_groups:leaves,unresolved,promotion_allowed:false};
}
export {isolateBatch};
