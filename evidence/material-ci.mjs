// Read-only evidence classifier; no network, no promotion authority.
import {readFileSync} from 'node:fs';
function classify(run,pages,policy){
 const bad=(status,reason)=>({status,reason,authorized_promotion:false});
 const sha=x=>typeof x==="string"&&/^[0-9a-f]{40}$/.test(x);
 const positive=x=>Number.isSafeInteger(x)&&x>0;
 if(!policy||!sha(policy.head)||!positive(policy.workflow_id)||!positive(policy.run_id)||!["pull_request","push","workflow_dispatch"].includes(policy.event)||typeof policy.repository!=="string"||!Array.isArray(policy.jobs)||!policy.jobs.length||new Set(policy.jobs.map(j=>j.name)).size!==policy.jobs.length||policy.jobs.some(j=>!j.name||!Array.isArray(j.steps)||!j.steps.length||new Set(j.steps).size!==j.steps.length||j.steps.some(s=>typeof s!=="string"||!s.trim())))return bad("BLOCKED","INVALID_POLICY");
 if(!run||run.id!==policy.run_id||run.workflow_id!==policy.workflow_id||run.repository?.full_name!==policy.repository||run.head_sha!==policy.head||run.event!==policy.event||!positive(run.run_attempt))return bad("STALE_EVIDENCE","RUN_IDENTITY");
 if(run.status!=="completed")return bad("PENDING","RUN_INCOMPLETE");
 if(!Array.isArray(pages)||!pages.length)return bad("UNKNOWN","MISSING_PAGES");
 const total=pages[0]?.total_count;
 if(!Number.isSafeInteger(total)||total<0||pages.some((p,i)=>!p||p.page!==i+1||p.total_count!==total||!Array.isArray(p.jobs)||p.jobs.length!==Math.min(100,Math.max(0,total-i*100)))||pages.length!==Math.max(1,Math.ceil(total/100)))return bad("UNKNOWN","INCOMPLETE_JOB_PAGINATION");
 const jobs=pages.flatMap(p=>p.jobs);
 if(jobs.length!==total||new Set(jobs.map(j=>j.id)).size!==total)return bad("UNKNOWN","DUPLICATE_OR_MISSING_JOBS");
 if(jobs.some(j=>!positive(j.id)||j.run_id!==run.id||j.run_attempt!==run.run_attempt||j.head_sha!==policy.head))return bad("STALE_EVIDENCE","JOB_IDENTITY");
 if(!jobs.length)return bad("NOT_EXECUTED","ZERO_JOBS");
 let executed=0;
 for(const required of policy.jobs){
  const matching=jobs.filter(j=>j.name===required.name);
  if(matching.length!==1)return bad("NOT_EXECUTED","REQUIRED_JOB_MISSING_OR_AMBIGUOUS");
  const job=matching[0];
  if(!Array.isArray(job.steps)||!job.steps.length)return bad("NOT_EXECUTED","ZERO_STEPS");
  if(job.steps.some(s=>!positive(s.number))||new Set(job.steps.map(s=>s.number)).size!==job.steps.length)return bad("UNKNOWN","AMBIGUOUS_STEP_NUMBERS");
  for(const name of required.steps){
   const matches=job.steps.filter(s=>s.name===name);
   if(matches.length!==1||matches[0].status!=="completed"||!["success","failure"].includes(matches[0].conclusion)||!matches[0].started_at||!matches[0].completed_at)return bad("NOT_EXECUTED","MATERIAL_STEP_MISSING_OR_NOT_EXECUTED");
   if(matches[0].conclusion!=="success")return bad("FAIL","MATERIAL_STEP_FAILED");
   executed++;
  }
  if(job.status!=="completed"||job.conclusion!=="success")return bad("FAIL","REQUIRED_JOB_NOT_GREEN");
 }
 if(run.conclusion!=="success"||jobs.some(j=>j.status!=="completed"||!["success","skipped"].includes(j.conclusion)))return bad("FAIL","WORKFLOW_NOT_GREEN");
 return {status:"PASS",material_steps:executed,run_id:run.id,run_attempt:run.run_attempt,head:policy.head,workflow_id:policy.workflow_id,repository:policy.repository,authorized_promotion:false};
}
export {classify};
if(process.argv[2]==='--verify'){
 const input=JSON.parse(readFileSync(process.argv[3],'utf8'));
 const report=classify(input.run,input.pages,input.policy);
 console.log(JSON.stringify(report,null,2));
 if(report.status!=='PASS')process.exitCode=2;
}
