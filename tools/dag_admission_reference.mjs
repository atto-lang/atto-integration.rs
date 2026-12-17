// Source-free bounded SQLite reference; no remote promotion authority.
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { createHash } from 'node:crypto';
const db = new DatabaseSync(':memory:');
db.exec(`PRAGMA foreign_keys=ON;
CREATE TABLE train(id INTEGER PRIMARY KEY CHECK(id>0), repo INTEGER NOT NULL CHECK(repo>0), head TEXT NOT NULL CHECK(length(head)=40 AND head NOT GLOB '*[^0-9a-f]*' AND head<>printf('%040d',0)), manifest TEXT NOT NULL UNIQUE CHECK(length(manifest)=64), state TEXT NOT NULL CHECK(state IN ('queued','running','done','failed','blocked')), sealed INTEGER NOT NULL CHECK(sealed IN (0,1))) STRICT;
CREATE TABLE dep(child INTEGER NOT NULL REFERENCES train(id), parent INTEGER NOT NULL REFERENCES train(id), CHECK(child<>parent), PRIMARY KEY(child,parent)) STRICT;
CREATE TRIGGER immutable_train BEFORE UPDATE OF id,repo,head,manifest ON train BEGIN SELECT RAISE(ABORT,'immutable manifest'); END;
CREATE TRIGGER no_train_delete BEFORE DELETE ON train BEGIN SELECT RAISE(ABORT,'immutable train'); END;
CREATE TRIGGER no_train_replace BEFORE INSERT ON train WHEN EXISTS(SELECT 1 FROM train WHERE id=NEW.id OR manifest=NEW.manifest) BEGIN SELECT RAISE(ABORT,'duplicate train'); END;
CREATE TRIGGER no_unseal BEFORE UPDATE OF sealed ON train WHEN OLD.sealed=1 OR NEW.sealed<>1 BEGIN SELECT RAISE(ABORT,'sealed manifest'); END;
CREATE TRIGGER no_dep_insert BEFORE INSERT ON dep WHEN NOT EXISTS(SELECT 1 FROM train WHERE id=NEW.child AND sealed=0) BEGIN SELECT RAISE(ABORT,'sealed dependencies'); END;
CREATE TRIGGER no_dep_update BEFORE UPDATE ON dep BEGIN SELECT RAISE(ABORT,'immutable dependency'); END;
CREATE TRIGGER no_dep_delete BEFORE DELETE ON dep BEGIN SELECT RAISE(ABORT,'immutable dependency'); END;`);
const cycle = db.prepare(`WITH RECURSIVE reach(a,b) AS (SELECT child,parent FROM dep UNION SELECT r.a,d.parent FROM reach r JOIN dep d ON d.child=r.b) SELECT 1 FROM reach WHERE a=b LIMIT 1`);
const insertTrain=db.prepare("INSERT INTO train VALUES(?,?,?,?,'queued',0)");
const insertDep=db.prepare('INSERT INTO dep VALUES(?,?)');
function admit(batch){
  assert(batch.length>0&&batch.length<=15);
  const ids=new Set();
  for(const t of batch){assert(Number.isSafeInteger(t.id)&&t.id>0&&Number.isSafeInteger(t.repo)&&t.repo>0&&!ids.has(t.id));ids.add(t.id);assert(/^[0-9a-f]{40}$/.test(t.head)&&!/^0+$/.test(t.head));assert(Array.isArray(t.parents)&&new Set(t.parents).size===t.parents.length&&t.parents.every(p=>Number.isSafeInteger(p)&&p>0&&p!==t.id));}
  db.exec('SAVEPOINT admission');
  try{
    for(const t of batch){const canonical=JSON.stringify([t.id,t.repo,t.head,[...t.parents].sort((a,b)=>a-b)]);insertTrain.run(t.id,t.repo,t.head,createHash('sha256').update(canonical).digest('hex'));}
    for(const t of batch)for(const p of t.parents)insertDep.run(t.id,p);
    if(cycle.get())throw Error('cyclic graph');
    if(db.prepare("SELECT 1 FROM dep JOIN train c ON c.id=dep.child JOIN train p ON p.id=dep.parent WHERE c.sealed=0 AND p.state IN ('failed','blocked') LIMIT 1").get())throw Error('failed prerequisite');
    db.exec('UPDATE train SET sealed=1 WHERE sealed=0');
    db.exec('RELEASE admission');return true;
  }catch(e){db.exec('ROLLBACK TO admission; RELEASE admission');throw e;}
}
function start(id){return db.prepare("UPDATE train AS t SET state='running' WHERE id=? AND sealed=1 AND state='queued' AND NOT EXISTS(SELECT 1 FROM dep JOIN train p ON p.id=dep.parent WHERE dep.child=t.id AND p.state<>'done')").run(id).changes===1;}
function done(id){return db.prepare("UPDATE train SET state='done' WHERE id=? AND state='running'").run(id).changes===1;}
function fail(id){db.exec('SAVEPOINT failure');try{if(!db.prepare("UPDATE train SET state='failed' WHERE id=? AND state='running'").run(id).changes){db.exec('RELEASE failure');return false;}db.prepare("WITH RECURSIVE affected(id) AS (SELECT child FROM dep WHERE parent=? UNION SELECT d.child FROM dep d JOIN affected a ON d.parent=a.id) UPDATE train SET state='blocked' WHERE state='queued' AND id IN (SELECT id FROM affected)").run(id);db.exec('RELEASE failure');return true;}catch(e){db.exec('ROLLBACK TO failure; RELEASE failure');throw e;}}
const make=(id,parents=[])=>({id,repo:id%2+1,head:id.toString(16).padStart(40,'0'),parents});
const states=()=>db.prepare('SELECT id,state FROM train ORDER BY id').all().map(x=>x.state);
// All labeled directed graphs on four vertices (no self edges).
const edges=[];for(let a=1;a<=4;a++)for(let b=1;b<=4;b++)if(a!==b)edges.push([a,b]);
function topo(batch){const remaining=new Set(batch.map(t=>t.id)),order=[];while(remaining.size){const ready=batch.filter(t=>remaining.has(t.id)&&t.parents.every(p=>!remaining.has(p)));if(!ready.length)return null;for(const t of ready){remaining.delete(t.id);order.push(t.id);}}return order;}
function descendants(batch,id){const seen=new Set([id]);let changed=true;while(changed){changed=false;for(const t of batch)if(!seen.has(t.id)&&t.parents.some(p=>seen.has(p))){seen.add(t.id);changed=true;}}seen.delete(id);return seen;}
function ancestors(batch,id){const seen=new Set();function walk(n){for(const p of batch[n-1].parents)if(!seen.has(p)){seen.add(p);walk(p);}}walk(id);return seen;}
let graphs=0,accepted=0,rejected=0,failureCases=0,blocked=0,missingCycleMutant=0,directOnlyMutant=0;
for(let mask=0;mask<1<<edges.length;mask++){
  const batch=[1,2,3,4].map(id=>make(id,edges.filter(([a],i)=>a===id&&(mask&(1<<i))).map(([,b])=>b)));const order=topo(batch);
  db.exec('SAVEPOINT graph');let actual=true;try{admit(batch);}catch{actual=false;}assert.equal(actual,!!order,`graph ${mask}`);graphs++;
  if(!actual){rejected++;missingCycleMutant++;assert.equal(states().length,0);}else{accepted++;for(const id of order){db.exec('SAVEPOINT scenario');const before=ancestors(batch,id);for(const p of order)if(before.has(p)){assert(start(p));assert(done(p));}assert(start(id));assert(fail(id));assert(!fail(id));const affected=descendants(batch,id);const expected=batch.map(t=>t.id===id?'failed':before.has(t.id)?'done':affected.has(t.id)?'blocked':'queued');assert.deepEqual(states(),expected);for(const n of affected){assert(!start(n));blocked++;if(!batch[n-1].parents.includes(id))directOnlyMutant++;}failureCases++;db.exec('ROLLBACK TO scenario; RELEASE scenario');}}
  db.exec('ROLLBACK TO graph; RELEASE graph');
}
// Atomic rollback of a batch with unknown dependency; immutable identity controls.
assert.throws(()=>admit([make(1),make(2,[99])]));assert.equal(states().length,0);
assert.throws(()=>admit([make(1),make(1)]));assert.equal(states().length,0);
assert(admit([make(1),make(2,[1])]));assert(!start(2));assert.throws(()=>admit([make(3,[1,1])]));assert.deepEqual(states(),['queued','queued']);
for(const sql of ["UPDATE train SET head='a' WHERE id=1",'DELETE FROM train WHERE id=2','INSERT OR REPLACE INTO train SELECT * FROM train WHERE id=1','UPDATE dep SET parent=2','DELETE FROM dep','INSERT INTO dep VALUES(1,2)','UPDATE train SET sealed=0 WHERE id=1'])assert.throws(()=>db.exec(sql));
assert(start(1));assert(fail(1));assert.throws(()=>admit([make(3,[2])]));assert.deepEqual(states(),['failed','blocked']);
assert.equal(graphs,4096);assert.equal(accepted,543);assert.equal(rejected,3553);assert.equal(failureCases,2172);assert(directOnlyMutant>0);
console.log(JSON.stringify({graphs,accepted,rejected,failureCases,blocked,oracleDisagreements:0,missingCycleMutant,directOnlyMutant,atomicRollback:'PASS',immutableControls:7,promotionAuthorized:false}));db.close();
