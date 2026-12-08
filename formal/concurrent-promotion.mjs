// Bounded executable protocol model, not a proof of the production implementation.
function checkPromotionModel(mode="safe"){
 const maxEpoch=4;
 const initial={head:0,epoch:0,trains:[{phase:0,base:-1,fence:-1,evidence:false,published:-1},{phase:0,base:-1,fence:-1,evidence:false,published:-1}]};
 const key=s=>JSON.stringify(s);
 const visited=new Set([key(initial)]), queue=[initial], parents=new Map();
 let transitions=0,promotions=0,rollbacks=0;
 function trace(s,action){const out=[action];let k=key(s);while(parents.has(k)){const p=parents.get(k);out.push(p.action);k=p.from;}return out.reverse();}
 for(let pos=0;pos<queue.length;pos++){
  const s=queue[pos]; const next=[];
  function add(action,mutate,valid=true){const t=JSON.parse(key(s));mutate(t);next.push({action,t,valid});}
  if(s.epoch<maxEpoch)for(let h=0;h<3;h++)if(h!==s.head)add(`external:${h}`,t=>{t.head=h;t.epoch++;});
  for(let i=0;i<2;i++){
   const a=s.trains[i],candidate=i+1;
   if((a.phase===0||a.phase===5)&&s.head!==candidate)add(`start:${i}`,t=>{t.trains[i]={phase:1,base:s.head,fence:s.epoch,evidence:false,published:-1};});
   if(a.phase===1)add(`qualify:${i}`,t=>{t.trains[i].phase=2;t.trains[i].evidence=true;});
   if(a.phase===2&&a.evidence)add(`approve:${i}`,t=>{t.trains[i].phase=3;});
   if((a.phase===2||a.phase===3)&&a.evidence)add(`revoke:${i}`,t=>{t.trains[i].evidence=false;});
   if((a.phase===2||a.phase===3)&&!a.evidence)add(`refresh:${i}`,t=>{t.trains[i].phase=1;});
   const cas=s.head===a.base&&s.epoch===a.fence;
   if(s.epoch<maxEpoch&&(a.phase===3||(mode==="no-approval"&&a.phase===2))&&(a.evidence||mode==="no-evidence")&&s.head===a.base&&(s.epoch===a.fence||mode==="no-fence")){
    promotions++;add(`promote:${i}`,t=>{t.head=candidate;t.epoch++;t.trains[i].phase=4;t.trains[i].published=t.epoch;},a.phase===3&&a.evidence&&cas);
   }
   if(s.epoch<maxEpoch&&a.phase===4&&s.head===candidate&&(s.epoch===a.published||mode==="rollback-no-fence")){
    rollbacks++;add(`rollback:${i}`,t=>{t.head=a.base;t.epoch++;t.trains[i].phase=5;},s.epoch===a.published);
   }
  }
  for(const {action,t,valid} of next){
   transitions++;
   if(!valid||t.epoch<s.epoch||t.epoch>maxEpoch||t.head<0||t.head>2)return {mode,pass:false,states:visited.size,transitions,trace:trace(s,action)};
   const k=key(t);if(!visited.has(k)){visited.add(k);queue.push(t);parents.set(k,{from:key(s),action});}
  }
 }
 return {mode,pass:true,states:visited.size,transitions,promotions,rollbacks};
}
const results=["safe","no-approval","no-evidence","no-fence","rollback-no-fence"].map(checkPromotionModel);
console.log(JSON.stringify(results,null,2));
if(!results[0].pass||results.slice(1).some(x=>x.pass))process.exitCode=1;
