import {classify} from './material-ci.mjs';
const h="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",p={"repository":"atto-lang/example","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","workflow_id":21,"run_id":12,"event":"pull_request","jobs":[{"name":"compiler","steps":["Compile guest","Execute guest"]}]};
const fixture=()=>({run:{id:12,workflow_id:21,run_attempt:2,head_sha:h,repository:{full_name:p.repository},event:p.event,status:"completed",conclusion:"success"},pages:[{page:1,total_count:1,jobs:[{id:30,run_id:12,run_attempt:2,head_sha:h,name:"compiler",status:"completed",conclusion:"success",steps:["Set up job","Compile guest","Execute guest"].map((name,i)=>({name,number:i+1,status:"completed",conclusion:"success",started_at:"2026-12-07T00:00:00Z",completed_at:"2026-12-07T00:00:01Z"}))}]}]});
const checks=[["positive",()=>{},"PASS"],
["pending",x=>x.run.status="queued","PENDING"],
["wrong-head",x=>x.run.head_sha="b".repeat(40),"STALE_EVIDENCE"],
["wrong-repo",x=>x.run.repository.full_name="other/repo","STALE_EVIDENCE"],
["wrong-workflow",x=>x.run.workflow_id=99,"STALE_EVIDENCE"],
["wrong-run",x=>x.run.id=44,"STALE_EVIDENCE"],
["old-attempt",x=>x.pages[0].jobs[0].run_attempt=1,"STALE_EVIDENCE"],
["truncated",x=>x.pages[0].total_count=2,"UNKNOWN"],
["zero-jobs",x=>{x.pages[0].jobs=[];x.pages[0].total_count=0},"NOT_EXECUTED"],
["zero-steps",x=>x.pages[0].jobs[0].steps=[],"NOT_EXECUTED"],
["setup-only",x=>x.pages[0].jobs[0].steps.splice(1),"NOT_EXECUTED"],
["skipped-test",x=>x.pages[0].jobs[0].steps[2].conclusion="skipped","NOT_EXECUTED"],
["failed-test",x=>x.pages[0].jobs[0].steps[2].conclusion="failure","FAIL"],
["duplicate-step",x=>x.pages[0].jobs[0].steps[2].number=2,"UNKNOWN"],
["duplicate-name",x=>x.pages[0].jobs[0].steps[0].name="Execute guest","NOT_EXECUTED"],
["missing-timestamp",x=>delete x.pages[0].jobs[0].steps[2].started_at,"NOT_EXECUTED"],
["run-failure",x=>x.run.conclusion="failure","FAIL"],
["job-failure",x=>x.pages[0].jobs[0].conclusion="failure","FAIL"]];
const results=checks.map(([name,mutate,want])=>{const x=fixture();mutate(x);const got=classify(x.run,x.pages,p).status;return {name,want,got,pass:want===got}});
console.log(JSON.stringify(results,null,2));if(results.some(x=>!x.pass))process.exitCode=1;
