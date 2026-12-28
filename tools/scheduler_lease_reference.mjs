// Source-free SQLite scheduler reference. Completion is local, never remote promotion.
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
const MAX = Number.MAX_SAFE_INTEGER;
function open(path) {
  const db = new DatabaseSync(path);
  db.exec('PRAGMA busy_timeout=5000; PRAGMA synchronous=FULL;');
  return db;
}
function init(db) {
  db.exec(`PRAGMA journal_mode=WAL;
  CREATE TABLE clock(id INTEGER PRIMARY KEY CHECK(id=1), now INTEGER NOT NULL CHECK(now>=0 AND now<=9007199254740991)) STRICT;
  INSERT INTO clock VALUES(1,0);
  CREATE TABLE train(id INTEGER PRIMARY KEY CHECK(id>0), fence INTEGER NOT NULL CHECK(fence>=0 AND fence<=9007199254740991), owner TEXT, deadline INTEGER CHECK(deadline>=0 AND deadline<=9007199254740991), state TEXT NOT NULL CHECK(state IN ('queued','running','done')), CHECK((state='running' AND owner IS NOT NULL AND length(owner)>0 AND deadline IS NOT NULL AND fence>0) OR (state IN ('queued','done') AND owner IS NULL AND deadline IS NULL))) STRICT;
  INSERT INTO train VALUES(1,0,NULL,NULL,'queued');`);
}
const clock = db => db.prepare('SELECT now FROM clock WHERE id=1').get().now;
const row = db => db.prepare('SELECT fence,owner,deadline,state FROM train WHERE id=1').get();
function tick(db,n) {
  assert(Number.isSafeInteger(n)&&n>=0);
  return db.prepare('UPDATE clock SET now=? WHERE id=1 AND now<=?').run(n,n).changes===1;
}
function acquire(db,owner,ttl) {
  assert(typeof owner==='string'&&owner.length>0&&Number.isSafeInteger(ttl)&&ttl>0);
  return db.prepare(`UPDATE train SET fence=fence+1,owner=?,deadline=(SELECT now FROM clock)+?,state='running' WHERE id=1 AND fence<? AND (SELECT now FROM clock)<=?-? AND (state='queued' OR (state='running' AND deadline<=(SELECT now FROM clock))) RETURNING fence`).get(owner,ttl,MAX,MAX,ttl)?.fence??null;
}
function renew(db,owner,fence,ttl) {
  assert(Number.isSafeInteger(ttl)&&ttl>0&&Number.isSafeInteger(fence)&&fence>0);
  return db.prepare(`UPDATE train SET deadline=(SELECT now FROM clock)+? WHERE id=1 AND state='running' AND owner=? AND fence=? AND deadline>(SELECT now FROM clock) AND (SELECT now FROM clock)<=?-? AND (SELECT now FROM clock)+?>deadline`).run(ttl,owner,fence,MAX,ttl,ttl).changes===1;
}
function complete(db,owner,fence) {
  return db.prepare(`UPDATE train SET state='done',owner=NULL,deadline=NULL WHERE id=1 AND state='running' AND owner=? AND fence=? AND deadline>(SELECT now FROM clock)`).run(owner,fence).changes===1;
}
const [mode,path] = process.argv.slice(2);
if(mode==='race') {
  const db=open(path); console.log(acquire(db,process.argv[4],2)??'lost'); db.close();
} else if(mode==='crash') {
  const db=open(path); db.exec('BEGIN IMMEDIATE'); assert(acquire(db,'crash',2)); process.kill(process.pid,'SIGKILL');
} else {
  const dir=mkdtempSync(join(tmpdir(),'atto-train-')); let db;
  try {
    const file=join(dir,'queue.db'); const self=fileURLToPath(import.meta.url);
    db=open(file);init(db);
    assert.equal(spawnSync(process.execPath,[self,'crash',file]).signal,'SIGKILL');
    db.close();db=open(file);assert.equal(row(db).state,'queued');assert.equal(row(db).fence,0);
    const race=()=>Promise.all(Array.from({length:8},(_,i)=>new Promise((resolve,reject)=>{
      const p=spawn(process.execPath,[self,'race',file,`worker${i}`]);let out='';p.stdout.on('data',s=>out+=s);p.on('error',reject);p.on('close',c=>c===0?resolve(out.trim()):reject(new Error(`worker ${i}: ${c}`)));
    })));
    const first=await race();assert.equal(first.filter(x=>x==='1').length,1);assert.equal(first.filter(x=>x==='lost').length,7);
    const old=row(db);assert(tick(db,2));assert(!renew(db,old.owner,1,2));assert(!complete(db,old.owner,1));assert(!tick(db,1));
    const second=await race();assert.equal(second.filter(x=>x==='2').length,1);assert.equal(second.filter(x=>x==='lost').length,7);
    const current=row(db);assert(!complete(db,old.owner,1));assert(renew(db,current.owner,2,3));assert(tick(db,4));assert(complete(db,current.owner,2));assert.equal(acquire(db,'another',2),null);
    db.close();db=undefined;
    db=open(':memory:');init(db);
    const actions=['tick','acquireA','acquireB','renewA1','renewA2','completeA1','completeA2','completeB1','completeB2'];
    let histories=0,operations=0,mutants=0;
    function check(xs) {
      db.exec('SAVEPOINT h');let now=0,fence=0,owner=null,deadline=null,state='queued';
      for(const x of xs) {
        if(x==='tick'){now++;assert(tick(db,now));}
        else if(x.startsWith('acquire')){const a=x.at(-1);const ok=state==='queued'||(state==='running'&&now>=deadline);if(ok){fence++;owner=a;deadline=now+1;state='running';}assert.equal(acquire(db,a,1),ok?fence:null);}
        else {const a=x.at(-2),f=Number(x.at(-1));const active=state==='running'&&owner===a&&fence===f;const ok=active&&now<deadline;if(x.startsWith('renew')){const extended=ok&&now+2>deadline;assert.equal(renew(db,a,f,2),extended);if(extended)deadline=now+2;}else{if(active&&!ok)mutants++;assert.equal(complete(db,a,f),ok);if(ok){state='done';owner=null;deadline=null;}}}
        assert.deepEqual({...row(db)},{fence,owner,deadline,state});assert.equal(clock(db),now);operations++;
      }
      db.exec('ROLLBACK TO h; RELEASE h');histories++;
    }
    function walk(xs,n){if(!n)return check(xs);for(const x of actions)walk([...xs,x],n-1);}
    for(let n=0;n<=5;n++)walk([],n);
    assert.equal(histories,66430);assert(mutants>0);
    console.log(JSON.stringify({histories,operations,oracleDisagreements:0,expiredCompletionMutant:mutants,processRaces:2,writersPerRace:8,winnersPerRace:1,crashRollback:'PASS',promotionAuthorized:false}));
  } finally {if(db)db.close();rmSync(dir,{recursive:true,force:true});}
}
