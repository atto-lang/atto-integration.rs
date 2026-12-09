//! Candidate local scheduler adapter. No authenticated CI or remote promotion API.
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Result, TransactionBehavior};
use std::{collections::{BTreeMap, BTreeSet}, path::Path, time::Duration};

const SCHEMA: &str = include_str!("sql/schema.sql");
const SEAL: &str = include_str!("sql/seal.sql");
const REAP: &str = include_str!("sql/reap.sql");
const RESTORE: &str = include_str!("sql/restore.sql");
const ACQUIRE: &str = include_str!("sql/acquire.sql");
const RENEW: &str = include_str!("sql/renew.sql");
const SETTLE: &str = include_str!("sql/settle.sql");
const CLOCK_MAX: i64 = 9_007_199_254_740_000;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: i64,
    pub repository: i64,
    /// Supplied digest; authenticated canonical manifest construction is external.
    pub manifest: [u8; 32],
    pub parents: Vec<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease { pub train: i64, pub owner: String, pub fence: i64, pub generation: i64, pub manifest: Vec<u8>, pub nonce: Vec<u8> }
#[derive(Debug, Clone, Copy)]
pub enum FixtureVerdict { Pass, TestFail, Infrastructure }
impl FixtureVerdict { fn as_str(self) -> &'static str { match self { Self::Pass=>"pass", Self::TestFail=>"test_fail", Self::Infrastructure=>"infra" } } }

pub struct Scheduler { db: Connection }
impl Scheduler {
    pub fn create(path: impl AsRef<Path>, batch: &[Candidate]) -> Result<Self> {
        validate(batch)?;
        let mut db = Connection::open(path)?;
        configure(&db)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA)?;
        let repos: BTreeSet<_> = batch.iter().map(|t| t.repository).collect();
        for repo in repos { tx.execute("INSERT INTO repo VALUES(?1,1)", [repo])?; }
        for t in batch { tx.execute("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?1,?2,?3,'queued',0,0,0)", params![t.id,t.repository,&t.manifest[..]])?; }
        for t in batch { for parent in &t.parents { tx.execute("INSERT INTO dep VALUES(?1,?2)", params![t.id,parent])?; } }
        tx.execute_batch(SEAL)?;
        tx.pragma_update(None, "user_version", 2)?;
        tx.commit()?;
        Ok(Self { db })
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        configure(&db)?;
        let version: i64 = db.pragma_query_value(None,"user_version",|r|r.get(0))?;
        if version != 2 { return Err(rusqlite::Error::InvalidQuery); }
        Ok(Self { db })
    }
    /// Explicit recovery of a quarantined restored copy. Not automatic clone detection.
    /// The operator must prevent other clients from opening the copy before this succeeds.
    /// Historical local completion is not fresh qualification or remote publication.
    pub fn open_restored(path: impl AsRef<Path>) -> Result<Self> {
        let mut scheduler = Self::open(path)?;
        let tx = scheduler.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(RESTORE, [])?;
        tx.execute(REAP, [])?;
        tx.commit()?;
        Ok(scheduler)
    }
    pub fn tick(&self, now: i64) -> Result<bool> {
        if !(0..=CLOCK_MAX).contains(&now) { return Err(rusqlite::Error::InvalidQuery); }
        if now != CLOCK_MAX {
            return Ok(self.db.execute("UPDATE clock SET now=?1 WHERE id=1 AND now<=?1", [now])? == 1);
        }
        // The horizon is terminal: reclaim expired leases in the same transaction
        // as the final clock advance, preserving retry and failure classifications.
        let tx = self.db.unchecked_transaction()?;
        let advanced = tx.execute("UPDATE clock SET now=?1 WHERE id=1 AND now<=?1", [now])? == 1;
        if advanced {
            tx.execute(REAP, [])?;
        }
        tx.commit()?;
        Ok(advanced)
    }
    /// A terminal local clock is an operational stop, not a compiler verdict.
    /// Callers must not rewind the clock or treat queued work as qualified.
    pub fn clock_exhausted(&self) -> Result<bool> {
        self.db.query_row("SELECT now FROM clock WHERE id=1", [], |row| {
            Ok(row.get::<_, i64>(0)? == CLOCK_MAX)
        })
    }
    pub fn invalidate(&self, repo: i64) -> Result<bool> {
        Ok(self.db.execute("UPDATE repo SET generation=generation+1 WHERE id=?1 AND generation<9007199254740000", [repo])? == 1)
    }
    pub fn acquire(&mut self, train: i64, owner: &str, ttl: i64) -> Result<Option<Lease>> {
        if owner.is_empty() || !(1..=1000).contains(&ttl) { return Err(rusqlite::Error::InvalidQuery); }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(REAP, [])?;
        let lease = tx.query_row(ACQUIRE, params![train,owner,ttl], |r| Ok(Lease { train, owner: owner.into(), fence:r.get(0)?, generation:r.get(1)?, manifest:r.get(2)?, nonce:r.get(3)? })).optional()?;
        tx.commit()?;
        Ok(lease)
    }
    pub fn renew(&self, lease: &Lease, ttl: i64) -> Result<bool> {
        if !(1..=1000).contains(&ttl) { return Err(rusqlite::Error::InvalidQuery); }
        Ok(self.db.execute(RENEW,params![lease.train,lease.owner,lease.fence,lease.generation,lease.manifest,lease.nonce,ttl])? == 1)
    }
    /// Fixture verdicts only; not an authorization interface. SQL trigger settles atomically.
    pub fn settle_fixture(&self, lease: &Lease, kind: FixtureVerdict) -> Result<()> {
        self.db.execute(SETTLE,params![lease.train,lease.owner,lease.fence,lease.generation,lease.manifest,lease.nonce,kind.as_str()])?;
        Ok(())
    }
}
fn configure(db:&Connection)->Result<()> {
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None,"foreign_keys","ON")?;
    db.pragma_update(None,"journal_mode","WAL")?;
    db.pragma_update(None,"synchronous","FULL")?;
    Ok(())
}
fn validate(batch:&[Candidate])->Result<()> {
    if batch.is_empty() || batch.len()>15 { return Err(rusqlite::Error::InvalidQuery); }
    let ids:BTreeSet<_>=batch.iter().map(|x|x.id).collect();
    let digests:BTreeSet<_>=batch.iter().map(|x|x.manifest).collect();
    if ids.len()!=batch.len() || digests.len()!=batch.len() {return Err(rusqlite::Error::InvalidQuery);}
    let mut remaining=BTreeMap::new();
    for t in batch {
        let parents:BTreeSet<_>=t.parents.iter().copied().collect();
        if t.id<=0 || t.repository<=0 || t.manifest==[0;32] || parents.len()!=t.parents.len() || parents.contains(&t.id) || !parents.is_subset(&ids) {return Err(rusqlite::Error::InvalidQuery);}
        remaining.insert(t.id,parents);
    }
    while !remaining.is_empty() {
        let ready:BTreeSet<_>=remaining.iter().filter_map(|(id,ps)|ps.is_empty().then_some(*id)).collect();
        if ready.is_empty() {return Err(rusqlite::Error::InvalidQuery);}
        remaining.retain(|id,ps|{ps.retain(|p|!ready.contains(p));!ready.contains(id)});
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_databases_reject_foreign_leases() {
        let batch = [Candidate { id: 1, repository: 1, manifest: [1;32], parents: vec![] }];
        let mut a = Scheduler::create(":memory:", &batch).unwrap();
        let mut b = Scheduler::create(":memory:", &batch).unwrap();
        let x = a.acquire(1, "worker", 2).unwrap().unwrap();
        let y = b.acquire(1, "worker", 2).unwrap().unwrap();
        assert_eq!(x.fence, y.fence);
        assert_ne!(x.nonce, y.nonce);
        assert!(!b.renew(&x, 3).unwrap());
        assert!(b.settle_fixture(&x, FixtureVerdict::Pass).is_err());
        assert!(b.renew(&y, 3).unwrap());
        b.settle_fixture(&y, FixtureVerdict::Pass).unwrap();
    }
    #[test]
    fn terminal_clock_reaps_expired_leases_and_reports_stop() {
        let mut s = Scheduler::create(":memory:", &[Candidate {
            id: 1, repository: 1, manifest: [1; 32], parents: vec![],
        }]).unwrap();
        assert!(!s.clock_exhausted().unwrap());
        assert!(s.tick(CLOCK_MAX - 1).unwrap());
        let lease = s.acquire(1, "worker", 1).unwrap().unwrap();
        assert!(s.tick(CLOCK_MAX).unwrap());
        assert!(s.clock_exhausted().unwrap());
        let state: String = s.db.query_row("SELECT state FROM train WHERE id=1", [], |row| row.get(0)).unwrap();
        assert_eq!(state, "queued");
        assert!(s.settle_fixture(&lease, FixtureVerdict::Pass).is_err());
        assert!(s.acquire(1, "worker", 1).unwrap().is_none());
        assert!(!s.tick(CLOCK_MAX - 1).unwrap());
        assert!(s.tick(CLOCK_MAX + 1).is_err());
    }
    #[test] fn stale_and_replay_rejected() {
        let mut s=Scheduler::create(":memory:",&[Candidate{id:1,repository:1,manifest:[1;32],parents:vec![]}]).unwrap();
        let old=s.acquire(1,"worker",2).unwrap().unwrap();
        assert!(s.invalidate(1).unwrap());
        assert!(s.settle_fixture(&old,FixtureVerdict::Pass).is_err());
        assert!(s.acquire(1,"worker",2).unwrap().is_none());
        assert!(s.tick(1).unwrap());
        let new=s.acquire(1,"worker",2).unwrap().unwrap();
        assert_ne!(old.fence,new.fence);
        s.settle_fixture(&new,FixtureVerdict::Pass).unwrap();
        assert!(s.settle_fixture(&new,FixtureVerdict::Pass).is_err());
    }
}
