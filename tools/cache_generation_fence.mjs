// Source-free executable reference: cache hints only, never merge authorization.
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const schema = `
CREATE TABLE scope(repo INTEGER PRIMARY KEY CHECK(repo>0), generation INTEGER NOT NULL CHECK(generation>0));
CREATE TABLE hint(repo INTEGER NOT NULL REFERENCES scope(repo), generation INTEGER NOT NULL CHECK(generation>0), digest BLOB NOT NULL CHECK(length(digest)=32 AND digest<>zeroblob(32)), PRIMARY KEY(repo,generation,digest)) STRICT;
CREATE TRIGGER scope_no_delete BEFORE DELETE ON scope BEGIN SELECT RAISE(ABORT,'no scope deletion'); END;
CREATE TRIGGER scope_no_replace BEFORE INSERT ON scope WHEN EXISTS(SELECT 1 FROM scope WHERE repo=NEW.repo) BEGIN SELECT RAISE(ABORT,'no scope replacement'); END;
CREATE TRIGGER scope_monotonic BEFORE UPDATE ON scope WHEN NEW.repo<>OLD.repo OR NEW.generation<>OLD.generation+1 BEGIN SELECT RAISE(ABORT,'nonmonotonic generation'); END;
CREATE TRIGGER hint_no_update BEFORE UPDATE ON hint BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER hint_no_delete BEFORE DELETE ON hint BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER hint_current BEFORE INSERT ON hint WHEN NOT EXISTS(SELECT 1 FROM scope WHERE repo=NEW.repo AND generation=NEW.generation) BEGIN SELECT RAISE(ABORT,'stale generation'); END;
CREATE TRIGGER hint_no_replace BEFORE INSERT ON hint WHEN EXISTS(SELECT 1 FROM hint WHERE repo=NEW.repo AND generation=NEW.generation AND digest=NEW.digest) BEGIN SELECT RAISE(ABORT,'duplicate hint'); END;
`;
function open(path) {
  const db = new DatabaseSync(path);
  db.exec('PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;');
  return db;
}
function initialize(db) {
  db.exec('PRAGMA journal_mode=WAL;');
  db.exec(schema);
  db.exec('INSERT INTO scope VALUES(1,1)');
}
const key = Buffer.alloc(32, 7);
const generation = db => db.prepare('SELECT generation FROM scope WHERE repo=1').get().generation;
function advance(db, expected) {
  return db.prepare('UPDATE scope SET generation=generation+1 WHERE repo=1 AND generation=? AND generation<9007199254740991').run(expected).changes===1;
}
function store(db, epoch) {
  // Single atomic statement; never grant a hint based on a stale read.
  return db.prepare('INSERT INTO hint SELECT repo,generation,? FROM scope WHERE repo=1 AND generation=? AND NOT EXISTS(SELECT 1 FROM hint WHERE repo=1 AND generation=? AND digest=?)').run(key,epoch,epoch,key).changes===1;
}
function lookup(db, epoch) {
  return !!db.prepare('SELECT 1 FROM hint JOIN scope USING(repo,generation) WHERE repo=1 AND generation=? AND digest=?').get(epoch,key);
}
const [mode,path,expected] = process.argv.slice(2);
if(mode==='advance-worker') {
  const db=open(path);
  console.log(advance(db,Number(expected))?'won':'lost');
  db.close();
} else if(mode==='crash-worker') {
  const db=open(path);
  db.exec('BEGIN IMMEDIATE');
  assert(advance(db,Number(expected)));
  assert(store(db,Number(expected)+1));
  process.kill(process.pid,'SIGKILL');
} else {
  const dir=mkdtempSync(join(tmpdir(),'atto-fence-'));
  let db;
  try {
    const file=join(dir,'fence.db');
    db=open(file); initialize(db);
    assert(store(db,1)); assert(lookup(db,1));
    const self=fileURLToPath(import.meta.url);
    const crash=spawnSync(process.execPath,[self,'crash-worker',file,'1'],{encoding:'utf8'});
    assert.equal(crash.signal,'SIGKILL');
    db.close(); db=open(file);
    assert.equal(generation(db),1); assert(lookup(db,1)); assert(!lookup(db,2));
    assert.equal(db.prepare('SELECT count(*) n FROM hint').get().n,1);
    const worker=()=>new Promise((resolve,reject)=>{
      const p=spawn(process.execPath,[self,'advance-worker',file,'1']);
      let out='',err='';
      p.stdout.on('data',v=>out+=v);p.stderr.on('data',v=>err+=v);
      p.on('error',reject);p.on('close',code=>code===0?resolve(out.trim()):reject(new Error(err)));
    });
    const winners=await Promise.all(Array.from({length:8},worker));
    assert.equal(winners.filter(x=>x==='won').length,1);
    assert.equal(winners.filter(x=>x==='lost').length,7);
    assert.equal(generation(db),2); assert(!lookup(db,1)); assert(!store(db,1));
    assert(store(db,2)); assert(lookup(db,2));
    for(const sql of ['DELETE FROM scope','INSERT OR REPLACE INTO scope VALUES(1,1)','UPDATE scope SET generation=1','DELETE FROM hint','UPDATE hint SET generation=1','INSERT OR REPLACE INTO hint SELECT * FROM hint WHERE generation=2']) assert.throws(()=>db.exec(sql));
    db.close(); db=undefined;
    // Exhaustively execute ordered histories; oracle keeps only current generation and stored epochs.
    db=open(':memory:'); initialize(db);
    const actions=['advance','store1','store2','store3','read1','read2','read3'];
    let histories=0, operations=0, mutant=0;
    function verify(events) {
      db.exec('SAVEPOINT history');
      let epoch=1; const seen=new Set();
      for(const action of events) {
        if(action==='advance') {assert(advance(db,epoch));epoch++;}
        else {const n=Number(action.at(-1));
          if(action.startsWith('store')) {const expected=n===epoch&&!seen.has(n);assert.equal(store(db,n),expected);if(expected)seen.add(n);}
          else {const expected=n===epoch&&seen.has(n);assert.equal(lookup(db,n),expected);if(seen.has(n)&&!expected)mutant++;}
        }
        assert.equal(generation(db),epoch);operations++;
      }
      db.exec('ROLLBACK TO history; RELEASE history');histories++;
    }
    function walk(xs,n){if(!n)return verify(xs);for(const a of actions)walk([...xs,a],n-1);}
    for(let n=0;n<=5;n++)walk([],n);
    assert.equal(histories,19608);assert(mutant>0);
    console.log(JSON.stringify({histories,operations,oracleDisagreements:0,staleHintMutantAdmissions:mutant,concurrentWriters:8,winners:1,crashRollback:'PASS',appendOnlyControls:6,promotionAuthorized:false}));
  } finally {if(db)db.close();rmSync(dir,{recursive:true,force:true});}
}
