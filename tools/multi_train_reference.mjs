// Source-free SQLite reference: local scheduling only, never remote promotion.
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
const MAX=Number.MAX_SAFE_INTEGER;
function open(path){const db=new DatabaseSync(path);db.exec('PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL');return db;}
function init(db){db.exec(`PRAGMA journal_mode=WAL;
CREATE TABLE clock(id INTEGER PRIMARY KEY CHECK(id=1), now INTEGER NOT NULL CHECK(now BETWEEN 0 AND 9007199254740991)) STRICT;
INSERT INTO clock VALUES(1,0);
CREATE TABLE train(id INTEGER PRIMARY KEY, repo INTEGER NOT NULL CHECK(repo>0), fence INTEGER NOT NULL CHECK(fence BETWEEN 0 AND 9007199254740991), owner TEXT, deadline INTEGER CHECK(deadline BETWEEN 0 AND 9007199254740991), state TEXT NOT NULL CHECK(state IN ('queued','running','done')), CHECK((state='running' AND owner IS NOT NULL AND length(owner)>0 AND deadline IS NOT NULL AND fence>0) OR (state IN ('queued','done') AND owner IS NULL AND deadline IS NULL))) STRICT;
CREATE TABLE dep(child INTEGER NOT NULL REFERENCES train(id), parent INTEGER NOT NULL REFERENCES train(id), CHECK(child<>parent), PRIMARY KEY(child,parent)) STRICT;
INSERT INTO train VALUES(1,1,0,NULL,NULL,'queued'),(2,1,0,NULL,NULL,'queued'),(3,2,0,NULL,NULL,'queued');
INSERT INTO dep VALUES(3,1);`);}
function tick(db,n){assert(Number.isSafeInteger(n)&&n>=0);return db.prepare('UPDATE clock SET now=? WHERE id=1 AND now<=?').run(n,n).changes===1;}
function acquire(db,id,owner,ttl){assert(typeof owner==='string'&&owner.length>0&&Number.isSafeInteger(ttl)&&ttl>0);return db.prepare(`UPDATE train AS t SET fence=fence+1,owner=?,deadline=(SELECT now FROM clock)+?,state='running' WHERE id=? AND fence<? AND (SELECT now FROM clock)<=?-? AND (state='queued' OR (state='running' AND deadline<=(SELECT now FROM clock))) AND NOT EXISTS(SELECT 1 FROM dep JOIN train p ON p.id=dep.parent WHERE dep.child=t.id AND p.state<>'done') AND NOT EXISTS(SELECT 1 FROM train r WHERE r.repo=t.repo AND r.id<>t.id AND r.state='running' AND r.deadline>(SELECT now FROM clock)) RETURNING fence`).get(owner,ttl,id,MAX,MAX,ttl)?.fence??null;}
function complete(db,id,owner,fence){return db.prepare(`UPDATE train SET state='done',owner=NULL,deadline=NULL WHERE id=? AND state='running' AND owner=? AND fence=? AND deadline>(SELECT now FROM clock)`).run(id,owner,fence).changes===1;}
const rows=db=>db.prepare('SELECT * FROM train ORDER BY id').all().map(x=>({...x}));
const [mode,path,id,owner]=process.argv.slice(2);
if(mode==='race'){const db=open(path);console.log(acquire(db,Number(id),owner,2)??'lost');db.close();}
else {const dir=mkdtempSync(join(tmpdir(),'atto-multi-'));let db;try{
const file=join(dir,'queue.db'),self=fileURLToPath(import.meta.url);db=open(file);init(db);
const race=()=>Promise.all(Array.from({length:8},(_,i)=>new Promise((resolve,reject)=>{const p=spawn(process.execPath,[self,'race',file,String(i%2+1),`worker${i}`]);let out='';p.stdout.on('data',s=>out+=s);p.on('error',reject);p.on('close',c=>c===0?resolve(out.trim()):reject(Error(`worker ${i}: ${c}`)));})));
const first=await race();assert.equal(first.filter(x=>x!=='lost').length,1);const old=rows(db).find(x=>x.state==='running');assert.equal(acquire(db,3,'C',2),null);assert(tick(db,2));assert(!complete(db,old.id,old.owner,old.fence));
const second=await race();assert.equal(second.filter(x=>x!=='lost').length,1);assert.equal(rows(db).filter(x=>x.state==='running'&&x.deadline>2).length,1);
assert(tick(db,4));const a=acquire(db,1,'A',2);assert(a);assert(complete(db,1,'A',a));assert(acquire(db,2,'B',2));assert(acquire(db,3,'C',2));assert.equal(rows(db).filter(x=>x.state==='running'&&x.deadline>4).length,2);db.close();db=undefined;
db=open(':memory:');init(db);const actions=['tick','a1','a2','a3','c1','c2','c3'];let histories=0,operations=0,depMutant=0,repoMutant=0;
function check(xs){db.exec('SAVEPOINT h');let now=0;const model=[1,2,3].map(id=>({id,repo:id===3?2:1,fence:0,owner:null,deadline:null,state:'queued'}));for(const x of xs){if(x==='tick'){now++;assert(tick(db,now));}else{const id=Number(x[1]),t=model[id-1],o=`w${id}`;if(x[0]==='a'){const available=t.state==='queued'||(t.state==='running'&&t.deadline<=now);const dep=id!==3||model[0].state==='done';const free=!model.some(r=>r.id!==id&&r.repo===t.repo&&r.state==='running'&&r.deadline>now);const ok=available&&dep&&free;if(available&&free&&!dep)depMutant++;if(available&&dep&&!free)repoMutant++;const result=acquire(db,id,o,1);if(ok){t.fence++;t.owner=o;t.deadline=now+1;t.state='running';}assert.equal(result,ok?t.fence:null);}else{const ok=t.state==='running'&&t.deadline>now;assert.equal(complete(db,id,o,t.fence),ok);if(ok){t.owner=null;t.deadline=null;t.state='done';}}}assert.deepEqual(rows(db),model);const active=model.filter(r=>r.state==='running'&&r.deadline>now);assert.equal(new Set(active.map(r=>r.repo)).size,active.length);assert(active.every(r=>r.id!==3||model[0].state==='done'));operations++;}db.exec('ROLLBACK TO h; RELEASE h');histories++;}
function walk(xs,n){if(!n)return check(xs);for(const a of actions)walk([...xs,a],n-1);}for(let n=0;n<=5;n++)walk([],n);assert.equal(histories,19608);assert(depMutant>0&&repoMutant>0);console.log(JSON.stringify({histories,operations,oracleDisagreements:0,dependencyOmissionAdmissions:depMutant,repositoryExclusionOmissionAdmissions:repoMutant,races:2,workersPerRace:8,winnersPerRace:1,crossRepoConcurrency:'PASS',promotionAuthorized:false}));
}finally{if(db)db.close();rmSync(dir,{recursive:true,force:true});}}
