// Source-free SQLite reference, NOT an authenticated evidence collector or promotion gate.
// Run with Node >=22.13: node tools/qualification_cache_sqlite.mjs
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const dimensions = ['tree', 'policy', 'check_profile', 'toolchain', 'environment', 'dependencies', 'harness', 'workflow'];
export const schema = `
CREATE TABLE cache_observation (
  repository_id INTEGER NOT NULL CHECK(repository_id > 0),
  run_id INTEGER NOT NULL CHECK(run_id > 0),
  attempt INTEGER NOT NULL CHECK(attempt > 0),
  observation_seq INTEGER NOT NULL CHECK(observation_seq > 0),
  ${dimensions.map(d => `${d} BLOB NOT NULL CHECK(length(${d}) ${d === 'tree' ? 'IN (20,32)' : '= 32'} AND ${d} <> zeroblob(length(${d})))`).join(',\n  ')},
  head BLOB NOT NULL CHECK(length(head) = length(tree) AND head <> zeroblob(length(head))),
  status TEXT NOT NULL CHECK(status IN ('PASS','FAIL','NOT_EXECUTED','PENDING','REVOKED')),
  material_steps INTEGER NOT NULL CHECK(material_steps >= 0),
  complete_roster INTEGER NOT NULL CHECK(complete_roster IN (0,1)),
  negative_controls INTEGER NOT NULL CHECK(negative_controls IN (0,1)),
  CHECK(status <> 'PASS' OR (material_steps > 0 AND complete_roster = 1 AND negative_controls = 1)),
  PRIMARY KEY(repository_id, run_id, observation_seq)
) STRICT;
CREATE TRIGGER cache_no_replace BEFORE INSERT ON cache_observation
WHEN EXISTS (SELECT 1 FROM cache_observation WHERE repository_id=NEW.repository_id AND run_id=NEW.run_id AND observation_seq=NEW.observation_seq)
BEGIN SELECT RAISE(ABORT, 'duplicate observation'); END;
CREATE TRIGGER cache_no_update BEFORE UPDATE ON cache_observation
BEGIN SELECT RAISE(ABORT, 'append only'); END;
CREATE TRIGGER cache_no_delete BEFORE DELETE ON cache_observation
BEGIN SELECT RAISE(ABORT, 'append only'); END;
CREATE VIEW cache_hints AS SELECT a.* FROM cache_observation a
WHERE a.status = 'PASS'
AND NOT EXISTS (SELECT 1 FROM cache_observation b
  WHERE b.repository_id = a.repository_id AND b.run_id = a.run_id
  AND (b.attempt > a.attempt OR b.observation_seq > a.observation_seq
    OR b.head <> a.head OR ${dimensions.map(d => `b.${d} <> a.${d}`).join(' OR ')}
    OR (b.attempt = a.attempt AND b.status IN ('FAIL','NOT_EXECUTED','REVOKED'))));
`;
// The caller must independently authenticate and refresh every returned hint.
// Tree equivalence is not head equality, and this API never authorizes promotion.
export function lookup(db, repositoryId, key) {
  return db.prepare(`SELECT run_id, attempt, head FROM cache_hints WHERE repository_id = ? AND ${dimensions.map(d => `${d} = ?`).join(' AND ')}`).all(repositoryId, ...dimensions.map(d => key[d]));
}
const fields = ['repository_id','run_id','attempt','observation_seq',...dimensions,'head','status','material_steps','complete_roster','negative_controls'];
function append(db, record) {
  db.prepare(`INSERT INTO cache_observation (${fields.join(',')}) VALUES (${fields.map(() => '?').join(',')})`).run(...fields.map(f => record[f]));
}
const key = Object.fromEntries(dimensions.map((d,i) => [d,Buffer.alloc(d === 'tree' ? 20 : 32,i+1)]));
const base = {repository_id:1,run_id:1,attempt:1,observation_seq:1,...key,head:Buffer.alloc(20,42),status:'PASS',material_steps:1,complete_roster:1,negative_controls:1};
const directory = mkdtempSync(join(tmpdir(),'atto-cache-'));
const path = join(directory,'cache.sqlite');
let db;
try {
  db = new DatabaseSync(path);
  db.exec('PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;');
  db.exec(schema);
  append(db,base);
  assert.equal(lookup(db,1,key).length,1);
  for (const d of dimensions) assert.equal(lookup(db,1,{...key,[d]:Buffer.alloc(key[d].length,99)}).length,0);
  assert.equal(lookup(db,2,key).length,0);
  for (const patch of [{material_steps:0},{complete_roster:0},{negative_controls:0},{attempt:0},{tree:Buffer.alloc(20)},{policy:'not a digest'}]) {
    assert.throws(()=>append(db,{...base,run_id:2,...patch}));
  }
  assert.throws(()=>append(db,base));
  assert.throws(()=>db.exec('INSERT OR REPLACE INTO cache_observation SELECT * FROM cache_observation'));
  append(db,{...base,run_id:3});
  append(db,{...base,run_id:3,observation_seq:2,head:Buffer.alloc(20,43)});
  assert.equal(db.prepare('SELECT count(*) AS n FROM cache_hints WHERE run_id=3').get().n,0);
  assert.throws(()=>db.exec('UPDATE cache_observation SET status=\'REVOKED\''));
  assert.throws(()=>db.exec('DELETE FROM cache_observation'));
  db.exec('BEGIN IMMEDIATE');
  append(db,{...base,run_id:2});
  db.exec('ROLLBACK');
  db.close();
  db = new DatabaseSync(path);
  assert.equal(lookup(db,1,key).length,1);
  // Exhaustively test three ordered observations, two attempts and five statuses.
  const variants = [1,2].flatMap(attempt=>['PASS','FAIL','NOT_EXECUTED','PENDING','REVOKED'].map(status=>({attempt,status})));
  let histories=0, accepted=0, mutant=0;
  db.exec('BEGIN IMMEDIATE');
  for (const x of variants) for (const y of variants) for (const z of variants) {
    const run_id=100+histories;
    const events=[x,y,z];
    // Insert out of order to ensure arrival order is not evidence chronology.
    for (const i of [2,0,1]) append(db,{...base,...events[i],run_id,observation_seq:i+1});
    const expected=z.status==='PASS' && z.attempt===Math.max(...events.map(e=>e.attempt)) && !events.some(e=>e.attempt===z.attempt && ['FAIL','NOT_EXECUTED','REVOKED'].includes(e.status));
    const actual=db.prepare('SELECT count(*) AS n FROM cache_hints WHERE repository_id=1 AND run_id=?').get(run_id).n===1;
    assert.equal(actual,expected,JSON.stringify(events));
    accepted+=Number(actual);
    mutant+=Number(z.status==='PASS'&&!expected);
    histories++;
  }
  db.exec('COMMIT');
  assert.equal(histories,1000);
  assert.ok(mutant>0);
  console.log(JSON.stringify({histories,accepted,rejected:histories-accepted,oracleDisagreements:0,lastObservationOnlyUnsafe:mutant,identityMismatchChecks:9,rollbackAndReopen:'PASS',promotionAuthorized:false}));
} finally {
  if(db) db.close();
  rmSync(directory,{recursive:true,force:true});
}
