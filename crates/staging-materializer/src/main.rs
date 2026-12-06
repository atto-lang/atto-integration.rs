//! Local Git materializer. Creates local refs only; never pushes or changes remote refs.
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},env,error::Error,ffi::OsStr,fs,path::{Path,PathBuf},process::{Command,Output}};
#[derive(Debug,Deserialize,Serialize)]struct Manifest{manifest_sha256:String,body:Body}
#[derive(Debug,Deserialize,Serialize)]struct Body{schema_version:u32,source_snapshot_collected_at:String,strategy:String,dry_run:bool,batches:Vec<Batch>,blocked:Vec<Blocked>}
#[derive(Debug,Deserialize,Serialize)]struct Batch{index:usize,repository:String,base_sha:String,candidates:Vec<Candidate>}
#[derive(Debug,Deserialize,Serialize)]struct Candidate{repository:String,pull_request:u64,title:String,url:String,base_ref:String,base_sha:String,head_ref:String,head_sha:String,changed_paths:Vec<String>,depends_on:Vec<Dependency>,approved_reviewers:Vec<String>,required_workflows:Vec<String>}
#[derive(Debug,Deserialize,Serialize,PartialEq,Eq,PartialOrd,Ord)]struct Dependency{repository:String,pull_request:u64}
#[derive(Debug,Deserialize,Serialize)]struct Blocked{repository:String,pull_request:u64,reasons:Vec<String>}
#[derive(Debug,Serialize)]struct Receipt{schema_version:u32,manifest_sha256:String,repository:String,batch_index:usize,base_sha:String,candidate_ref:String,candidate_commit_sha:String,candidate_tree_sha:String,source_prs:Vec<SourcePr>,local_only:bool,pushed:bool}
#[derive(Debug,Serialize)]struct SourcePr{repository:String,number:u64,head_sha:String,merge_commit_sha:String}
fn err(s:impl Into<String>)->Box<dyn Error>{s.into().into()}
fn git<I,S>(repo:&Path,args:I)->Result<Output,Box<dyn Error>>where I:IntoIterator<Item=S>,S:AsRef<OsStr>{let o=Command::new("git").arg("-C").arg(repo).args(args).output()?;if !o.status.success(){return Err(err(format!("git failed ({}): {}",o.status,String::from_utf8_lossy(&o.stderr).trim())));}Ok(o)}
fn txt<I,S>(repo:&Path,args:I)->Result<String,Box<dyn Error>>where I:IntoIterator<Item=S>,S:AsRef<OsStr>{Ok(String::from_utf8(git(repo,args)?.stdout)?.trim().to_owned())}
fn valid_sha(s:&str)->bool{(s.len()==40||s.len()==64)&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn digest(m:&Manifest)->Result<(),Box<dyn Error>>{let d=format!("{:x}",Sha256::digest(serde_json::to_vec(&m.body)?));if d!=m.manifest_sha256{return Err(err("manifest digest mismatch"));}Ok(())}
fn batch_for(m:&Manifest,index:usize)->Result<&Batch,Box<dyn Error>>{
 if m.body.schema_version!=1||!m.body.dry_run{return Err(err("unsupported or non-dry-run manifest"));}
 digest(m)?;
 let b=m.body.batches.iter().find(|b|b.index==index).ok_or_else(||err("batch index not found"))?;
 if b.candidates.is_empty()||b.candidates.len()>15||!valid_sha(&b.base_sha){return Err(err("invalid batch size or base SHA"));}
 let mut ids=BTreeSet::new();let mut paths=BTreeSet::new();
 for c in &b.candidates{
  if c.repository!=b.repository||c.base_sha!=b.base_sha||!valid_sha(&c.head_sha)||c.pull_request==0||!ids.insert(c.pull_request){return Err(err("candidate repository/base/SHA/identity invariant failed"));}
  for p in &c.changed_paths{if !paths.insert(p){return Err(err(format!("overlapping path: {p}")));}}
 }
 for (i,c) in b.candidates.iter().enumerate(){for d in &c.depends_on{if d.repository==b.repository{if let Some(j)=b.candidates.iter().position(|x|x.pull_request==d.pull_request){if j>=i{return Err(err("dependency order is invalid"));}}}}}
 Ok(b)
}
fn validate_dependency_order(m:&Manifest,repository:&str,through:usize)->Result<(),Box<dyn Error>>{
 let mut positions=BTreeMap::<(String,u64),(usize,usize)>::new();
 for batch in &m.body.batches{for (position,c) in batch.candidates.iter().enumerate(){
  if positions.insert((c.repository.clone(),c.pull_request),(batch.index,position)).is_some(){return Err(err("manifest repeats a PR across batches"));}
 }}
 for batch in m.body.batches.iter().filter(|b|b.repository==repository&&b.index<=through){
  for (position,c) in batch.candidates.iter().enumerate(){for dep in &c.depends_on{
   let dependency=positions.get(&(dep.repository.clone(),dep.pull_request)).ok_or_else(||err(format!("dependency absent from manifest: {}#{}",dep.repository,dep.pull_request)))?;
   if *dependency>=(batch.index,position){return Err(err(format!("dependency is not ordered before {}#{}",c.repository,c.pull_request)));}
  }}
 }
 Ok(())
}
fn norm(s:&str)->String{let mut x=s.trim().to_owned();for p in ["https://github.com/","http://github.com/","git@github.com:","ssh://git@github.com/"]{if let Some(r)=x.strip_prefix(p){x=r.to_owned();break;}}if let Some(r)=x.strip_suffix(".git"){x=r.to_owned();}x.trim_end_matches('/').to_ascii_lowercase()}
fn ensure_clean(repo:&Path)->Result<(),Box<dyn Error>>{if !txt(repo,["status","--porcelain","--untracked-files=all"])?.is_empty(){return Err(err("working tree is dirty"));}Ok(())}
fn ancestor(repo:&Path,base:&str,head:&str)->Result<(),Box<dyn Error>>{let s=Command::new("git").arg("-C").arg(repo).args(["merge-base","--is-ancestor",base,head]).status()?;if !s.success(){return Err(err(format!("PR head {head} is not descended from base {base}")));}Ok(())}
fn fetch_pr(repo:&Path,n:u64,digest:&str)->Result<String,Box<dyn Error>>{let r=format!("refs/atto-integration/fetched/{digest}/pr-{n}");let spec=format!("refs/pull/{n}/head:{r}");git(repo,["fetch","--no-tags","origin",spec.as_str()])?;Ok(r)}
fn worktree(repo:&Path,base:&str,digest:&str,index:usize)->Result<PathBuf,Box<dyn Error>>{let root=env::temp_dir().join("atto-integration");fs::create_dir_all(&root)?;let p=root.join(format!("{}-{}-{index}",&digest[..16],std::process::id()));if p.exists(){return Err(err("temporary worktree path already exists"));}git(repo,["worktree","add","--detach",p.to_str().ok_or("invalid worktree path")?,base])?;Ok(p)}
fn merge_one(w:&Path,c:&Candidate,r:&str,d:&str)->Result<String,Box<dyn Error>>{
 let before=txt(w,["rev-parse","HEAD"])?;
 let message=format!("Integrate {}#{}: {}\n\nAtto-Source-Repository: {}\nAtto-Source-PR: #{}\nAtto-Source-Head: {}\nAtto-Integration-Manifest: {}\n",c.repository,c.pull_request,c.title,c.repository,c.pull_request,c.head_sha,d);
 let out=Command::new("git").arg("-C").arg(w).args(["merge","--no-commit","--no-ff","--no-edit",r]).output()?;
 if !out.status.success(){let conflict=Command::new("git").arg("-C").arg(w).args(["diff","--name-only","--diff-filter=U"]).output()?;let names=String::from_utf8_lossy(&conflict.stdout).trim().to_owned();let _=Command::new("git").arg("-C").arg(w).args(["merge","--abort"]).status();return Err(err(format!("conflict integrating {}#{}: {}",c.repository,c.pull_request,if names.is_empty(){"unreported"}else{&names})));}
 let after=txt(w,["rev-parse","HEAD"])?;if after==before{return Ok(before);}
 git(w,["-c","user.name=Atto Integration Train","-c","user.email=atto-integration@users.noreply.github.com","commit","--no-edit","-m",message.as_str()])?;
 txt(w,["rev-parse","HEAD"])
}
fn materialize(repo:&Path,m:&Manifest,index:usize)->Result<Receipt,Box<dyn Error>>{
 let b=batch_for(m,index)?;validate_dependency_order(m,&b.repository,index)?;ensure_clean(repo)?;
 let origin=txt(repo,["remote","get-url","origin"])?;
 if norm(&origin)!=norm(&b.repository){return Err(err(format!("origin {} does not match {}",origin,b.repository)));}
 let head=txt(repo,["rev-parse","HEAD"])?;if head!=b.base_sha{return Err(err("checkout HEAD differs from manifest base SHA"));}
 // Materialize cumulatively through the requested batch for this repository so later batches
 // include earlier non-overlapping changes and dependency stacks.
 let batches=m.body.batches.iter().filter(|x|x.repository==b.repository&&x.index<=index).collect::<Vec<_>>();
 let mut all_candidates=Vec::new();
 let mut refs=Vec::new();
 for batch in &batches{
  if batch.base_sha!=b.base_sha{return Err(err("repository batches do not share one base SHA"));}
  for c in &batch.candidates{
   if c.repository!=b.repository||c.base_sha!=b.base_sha{return Err(err("candidate does not match repository/base"));}
   if all_candidates.iter().any(|x:&Candidate|x.pull_request==c.pull_request){return Err(err("duplicate PR across batches"));}
   let r=fetch_pr(repo,c.pull_request,&m.manifest_sha256)?;
   let h=txt(repo,["rev-parse",format!("{r}^{{commit}}").as_str()])?;
   if h!=c.head_sha{return Err(err(format!("PR #{} fetched head differs from manifest",c.pull_request)));}
   ancestor(repo,&b.base_sha,&h)?;
   all_candidates.push(c);
   refs.push(r);
  }
 }
 let w=worktree(repo,&b.base_sha,&m.manifest_sha256,index)?;
 let result=(||->Result<(String,String,Vec<SourcePr>),Box<dyn Error>>{
  let mut sources=Vec::new();let mut cursor=0usize;
  for batch in &batches{
   for c in &batch.candidates{
    let msha=merge_one(&w,c,&refs[cursor],&m.manifest_sha256)?;
    sources.push(SourcePr{repository:c.repository.clone(),number:c.pull_request,head_sha:c.head_sha.clone(),merge_commit_sha:msha});cursor+=1;
   }
  }
  Ok((txt(&w,["rev-parse","HEAD"])?,txt(&w,["rev-parse","HEAD^{tree}"])?,sources))
 })();
 let(commit,tree,sources)=match result{Ok(x)=>x,Err(e)=>{let _=Command::new("git").arg("-C").arg(repo).args(["worktree","remove","--force",w.to_str().unwrap_or_default()]).status();return Err(e);}};
 let r=format!("refs/atto-integration/candidates/{}/batch-{index}",m.manifest_sha256);
 let zero=if b.base_sha.len()==64{"0000000000000000000000000000000000000000000000000000000000000000"}else{"0000000000000000000000000000000000000000"};
 let out=Command::new("git").arg("-C").arg(repo).args(["update-ref",r.as_str(),commit.as_str(),zero]).output()?;
 if !out.status.success(){return Err(err(format!("candidate ref creation failed: {}",String::from_utf8_lossy(&out.stderr).trim())));}
 git(repo,["worktree","remove","--force",w.to_str().ok_or("invalid worktree path")?])?;
 Ok(Receipt{schema_version:1,manifest_sha256:m.manifest_sha256.clone(),repository:b.repository.clone(),batch_index:index,base_sha:b.base_sha.clone(),candidate_ref:r,candidate_commit_sha:commit,candidate_tree_sha:tree,source_prs:sources,local_only:true,pushed:false})
}
fn main()->Result<(),Box<dyn Error>>{let a=env::args().skip(1).collect::<Vec<_>>();if a.len()!=3{return Err(err("usage: atto-staging-materialize <repo-dir> <manifest.json> <batch-index>"));}let repo=Path::new(&a[0]).canonicalize()?;let m:Manifest=serde_json::from_slice(&fs::read(&a[1])?)?;let index=a[2].parse::<usize>()?;let r=materialize(&repo,&m,index)?;println!("{}",serde_json::to_string_pretty(&r)?);Ok(())}
#[cfg(test)]mod tests{use super::*;#[test]fn accepts_full_sha(){assert!(valid_sha(&"a".repeat(40)));assert!(valid_sha(&"a".repeat(64)));}#[test]fn rejects_short_sha(){assert!(!valid_sha("abc"));}#[test]fn normalizes_https(){assert_eq!(norm("https://github.com/atto-lang/atto-source.rs.git"),"atto-lang/atto-source.rs");}#[test]fn normalizes_ssh(){assert_eq!(norm("git@github.com:atto-lang/atto-source.rs.git"),"atto-lang/atto-source.rs");}}
