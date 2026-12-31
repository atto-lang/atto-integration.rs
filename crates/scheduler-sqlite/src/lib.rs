//! Candidate local scheduler adapter. No authenticated CI or remote promotion API.
pub mod supervisor;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Result, TransactionBehavior};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};

/// One serialized snapshot of tracked local drain obligations. Counts can overlap.
/// Zero debt is not proof of external exit, resource cleanup or restored-copy safety.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedDrainStatus {
    pub running_leases: i64,
    pub pending_workers: i64,
    pub pending_cancellations: i64,
}
impl TrackedDrainStatus {
    pub fn locally_quiescent(&self) -> bool {
        self.running_leases == 0 && self.pending_workers == 0 && self.pending_cancellations == 0
    }
}

const SCHEMA: &str = include_str!("sql/schema.sql");
const SEAL: &str = include_str!("sql/seal.sql");
const REAP: &str = include_str!("sql/reap.sql");
const RESTORE: &str = include_str!("sql/restore.sql");
const ACQUIRE: &str = include_str!("sql/acquire.sql");
const RENEW: &str = include_str!("sql/renew.sql");
const SETTLE: &str = include_str!("sql/settle.sql");
const CLOCK_MAX: i64 = 9_007_199_254_740_000;
const SCHEMA_VERSION: i64 = 3;
const CACHE_HINT_SCHEMA: &str = "CREATE TABLE scheduler_cache_hint(repo INTEGER NOT NULL REFERENCES repo(id), generation INTEGER NOT NULL CHECK(generation>0), manifest BLOB NOT NULL REFERENCES train(manifest) CHECK(length(manifest)=32 AND manifest<>zeroblob(32)), digest BLOB NOT NULL CHECK(length(digest)=32 AND digest<>zeroblob(32)), PRIMARY KEY(repo,generation,manifest,digest)) STRICT;
CREATE TRIGGER scheduler_hint_insert_guard BEFORE INSERT ON scheduler_cache_hint WHEN NOT EXISTS(SELECT 1 FROM repo r JOIN train t ON t.repo=r.id WHERE r.id=NEW.repo AND r.generation=NEW.generation AND t.manifest=NEW.manifest) OR EXISTS(SELECT 1 FROM scheduler_cache_hint h WHERE h.repo=NEW.repo AND h.generation=NEW.generation AND h.manifest=NEW.manifest AND h.digest=NEW.digest) BEGIN SELECT RAISE(ABORT,'stale or duplicate hint'); END;
CREATE TRIGGER scheduler_hint_no_update BEFORE UPDATE ON scheduler_cache_hint BEGIN SELECT RAISE(ABORT,'append only'); END;
CREATE TRIGGER scheduler_hint_no_delete BEFORE DELETE ON scheduler_cache_hint BEGIN SELECT RAISE(ABORT,'append only'); END;";
const STORE_CACHE_HINT: &str = "INSERT INTO scheduler_cache_hint SELECT r.id,r.generation,t.manifest,?7 FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c WHERE t.id=?1 AND t.owner=?2 AND t.fence=?3 AND t.lease_gen=?4 AND t.manifest=?5 AND t.lease_nonce=?6 AND t.state='running' AND t.deadline>c.now AND r.generation=t.lease_gen AND NOT EXISTS(SELECT 1 FROM scheduler_cache_hint h WHERE h.repo=r.id AND h.generation=r.generation AND h.manifest=t.manifest AND h.digest=?7);";
const LOOKUP_CACHE_HINT: &str = "SELECT EXISTS(SELECT 1 FROM train t JOIN repo r ON r.id=t.repo CROSS JOIN clock c JOIN scheduler_cache_hint h ON h.repo=r.id AND h.generation=r.generation AND h.manifest=t.manifest WHERE t.id=?1 AND t.owner=?2 AND t.fence=?3 AND t.lease_gen=?4 AND t.manifest=?5 AND t.lease_nonce=?6 AND t.state='running' AND t.deadline>c.now AND r.generation=t.lease_gen AND h.digest=?7);";
const RECOVER_UNREACHABLE: &str = "UPDATE train SET state=CASE WHEN attempts=3 THEN 'exhausted' ELSE 'queued' END, ready=(SELECT now FROM clock)+(1 << (attempts-1)), owner=NULL, deadline=NULL, lease_gen=NULL, lease_nonce=NULL WHERE state='running' AND (deadline<1 OR deadline>9007199254740000);";
const DEADLINE_GUARDS: &str = "CREATE TRIGGER deadline_insert_guard BEFORE INSERT ON train WHEN NEW.deadline IS NOT NULL AND (NEW.deadline<1 OR NEW.deadline>9007199254740000) BEGIN SELECT RAISE(ABORT,'unreachable deadline'); END;
CREATE TRIGGER deadline_update_guard BEFORE UPDATE OF deadline ON train WHEN NEW.deadline IS NOT NULL AND (NEW.deadline<1 OR NEW.deadline>9007199254740000) BEGIN SELECT RAISE(ABORT,'unreachable deadline'); END;";

#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: i64,
    pub repository: i64,
    /// Supplied digest; authenticated canonical manifest construction is external.
    pub manifest: [u8; 32],
    pub parents: Vec<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub train: i64,
    pub owner: String,
    pub fence: i64,
    pub generation: i64,
    pub manifest: Vec<u8>,
    pub nonce: Vec<u8>,
}
#[derive(Debug, Clone, Copy)]
pub enum FixtureVerdict {
    Pass,
    TestFail,
    Infrastructure,
}
impl FixtureVerdict {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::TestFail => "test_fail",
            Self::Infrastructure => "infra",
        }
    }
}

/// Unauthenticated advisory observation supplied by a trusted collector.
/// All IDs, digests and sequencing must be independently verified before use.
#[derive(Debug, Clone)]
pub struct CacheObservation {
    pub repo: i64,
    pub generation: i64,
    pub manifest: [u8; 32],
    pub run_id: i64,
    pub attempt: i64,
    pub seq: i64,
    pub tree: Vec<u8>,
    pub head: Vec<u8>,
    pub policy: [u8; 32],
    pub profile: [u8; 32],
    pub toolchain: [u8; 32],
    pub environment: [u8; 32],
    pub dependencies: [u8; 32],
    pub harness: [u8; 32],
    pub workflow: [u8; 32],
    pub status: ObservationStatus,
    pub material_steps: i64,
    pub complete_roster: bool,
    pub negative_controls: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationStatus {
    Pass,
    Fail,
    NotExecuted,
    Pending,
    Revoked,
}
impl ObservationStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::NotExecuted => "NOT_EXECUTED",
            Self::Pending => "PENDING",
            Self::Revoked => "REVOKED",
        }
    }
}
pub struct Scheduler {
    db: Connection,
}
impl Scheduler {
    pub fn create(path: impl AsRef<Path>, batch: &[Candidate]) -> Result<Self> {
        validate(batch)?;
        let mut db = Connection::open(path)?;
        configure(&db)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA)?;
        let repos: BTreeSet<_> = batch.iter().map(|t| t.repository).collect();
        for repo in repos {
            tx.execute("INSERT INTO repo VALUES(?1,1)", [repo])?;
        }
        for t in batch {
            tx.execute("INSERT INTO train(id,repo,manifest,state,attempts,ready,fence) VALUES(?1,?2,?3,'queued',0,0,0)", params![t.id,t.repository,&t.manifest[..]])?;
        }
        for t in batch {
            for parent in &t.parents {
                tx.execute("INSERT INTO dep VALUES(?1,?2)", params![t.id, parent])?;
            }
        }
        tx.execute_batch(SEAL)?;
        tx.execute_batch(DEADLINE_GUARDS)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        Ok(Self { db })
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        configure(&db)?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(Self { db })
    }
    /// Explicit upgrade of a trusted v2 database. Stop all old clients and
    /// back up the database first. Does not authenticate schema or historical receipts.
    /// Returns the number of unreachable active leases reclaimed without a verdict.
    /// Restored copies still require open_restored before workers access them.
    pub fn migrate_v2(path: impl AsRef<Path>) -> Result<usize> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        configure(&db)?;
        migrate_v2_connection(&mut db)
    }
    /// Explicit recovery of a quarantined restored copy. Not automatic clone detection.
    /// The operator must prevent other clients from opening the copy before this succeeds.
    /// Historical local completion is not fresh qualification or remote publication.
    pub fn open_restored(path: impl AsRef<Path>) -> Result<Self> {
        let mut scheduler = Self::open(path)?;
        let tx = scheduler
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(RESTORE, [])?;
        tx.execute(REAP, [])?;
        tx.commit()?;
        Ok(scheduler)
    }
    pub fn tick(&self, now: i64) -> Result<bool> {
        if !(0..=CLOCK_MAX).contains(&now) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        if now != CLOCK_MAX {
            return Ok(self
                .db
                .execute("UPDATE clock SET now=?1 WHERE id=1 AND now<=?1", [now])?
                == 1);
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
        self.db
            .query_row("SELECT now FROM clock WHERE id=1", [], |row| {
                Ok(row.get::<_, i64>(0)? == CLOCK_MAX)
            })
    }
    pub fn invalidate(&self, repo: i64) -> Result<bool> {
        Ok(self.db.execute(
            "UPDATE repo SET generation=generation+1 WHERE id=?1 AND generation<9007199254740000",
            [repo],
        )? == 1)
    }
    pub fn acquire(&mut self, train: i64, owner: &str, ttl: i64) -> Result<Option<Lease>> {
        if owner.is_empty() || !(1..=1000).contains(&ttl) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(REAP, [])?;
        // Commit reaping and any generated cleanup request even if this repository
        // is quarantined. Attempting the guarded UPDATE would otherwise roll back
        // the entire acquisition transaction on a constraint error.
        let protocol: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='cancel_quarantine')", [], |r| r.get(0))?;
        if protocol {
            let blocked: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pending_cancellation q JOIN train t ON t.repo=q.repo WHERE t.id=?)", [train], |r| r.get(0))?;
            if blocked {
                tx.commit()?;
                return Ok(None);
            }
        }
        let registry: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='worker_replacement_guard')", [], |r| r.get(0))?;
        if registry {
            let blocked: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pending_worker w JOIN train t ON t.repo=w.repo WHERE t.id=?)", [train], |r| r.get(0))?;
            if blocked {
                tx.commit()?;
                return Ok(None);
            }
        }
        let lease = tx
            .query_row(ACQUIRE, params![train, owner, ttl], |r| {
                Ok(Lease {
                    train,
                    owner: owner.into(),
                    fence: r.get(0)?,
                    generation: r.get(1)?,
                    manifest: r.get(2)?,
                    nonce: r.get(3)?,
                })
            })
            .optional()?;
        tx.commit()?;
        Ok(lease)
    }
    pub fn renew(&self, lease: &Lease, ttl: i64) -> Result<bool> {
        if !(1..=1000).contains(&ttl) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(self.db.execute(
            RENEW,
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce,
                ttl
            ],
        )? == 1)
    }
    /// Persistently stop new leases and deadline extensions, then reap expired leases.
    /// This is a one-way local drain; it does not terminate external worker processes.
    /// Returns the number of remaining recorded running leases.
    pub fn begin_drain(&mut self) -> Result<i64> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("sql/drain.sql"))?;
        tx.execute(REAP, [])?;
        let running = tx.query_row(
            "SELECT count(*) FROM train WHERE state='running'",
            [],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(running)
    }
    /// Reports whether the durable local drain guard is installed.
    pub fn is_draining(&self) -> Result<bool> {
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')", [], |r| r.get(0))
    }
    /// Legacy lease-only count; zero can coexist with pending cleanup debt.
    /// Use poll_tracked_drain when all tracking extensions are enabled.
    /// Reap expired/invalidated leases and report remaining recorded active work.
    /// The caller must advance the logical clock and independently confirm worker exit.
    pub fn poll_drain(&mut self) -> Result<i64> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let draining: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='scheduler_drain_guard')", [], |r| r.get(0))?;
        if !draining {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.execute(REAP, [])?;
        let running = tx.query_row(
            "SELECT count(*) FROM train WHERE state='running'",
            [],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(running)
    }
    /// Persist the drain guard and return the complete local debt snapshot in
    /// one immediate transaction. Missing tracking extensions or query errors
    /// roll back a newly installed guard and any reaping.
    /// Does not signal workers or certify external cleanup.
    pub fn begin_tracked_drain(&mut self) -> Result<TrackedDrainStatus> {
        self.tracked_drain_snapshot(true)
    }

    /// Reap and report every tracked local debt in one immediate transaction.
    /// Requires drain, cancellation, expiry quarantine, registry and launch gate.
    /// Missing extensions are an error, never an inferred zero count.
    /// Trusted schema and consistent use of registered launchers are prerequisites.
    pub fn poll_tracked_drain(&mut self) -> Result<TrackedDrainStatus> {
        self.tracked_drain_snapshot(false)
    }

    fn tracked_drain_snapshot(&mut self, begin: bool) -> Result<TrackedDrainStatus> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if begin {
            tx.execute_batch(include_str!("sql/drain.sql"))?;
        }
        let enabled: bool =
            tx.query_row(include_str!("sql/tracked_drain_schema.sql"), [], |r| {
                r.get(0)
            })?;
        if !enabled {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.execute(REAP, [])?;
        let status = tx.query_row(include_str!("sql/tracked_drain_status.sql"), [], |r| {
            Ok(TrackedDrainStatus {
                running_leases: r.get(0)?,
                pending_workers: r.get(1)?,
                pending_cancellations: r.get(2)?,
            })
        })?;
        tx.commit()?;
        Ok(status)
    }
    /// Release an exact active lease only after cancellation is acknowledged and
    /// its worker has stopped using resources. Preserves attempts and retry backoff.
    /// Does not signal the worker, authenticate its acknowledgement, or create a verdict.
    pub fn release_cancelled_lease(&self, lease: &Lease) -> Result<bool> {
        Ok(self.db.execute(
            include_str!("sql/cancel.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1)
    }
    /// Install the optional durable cancellation protocol in an immediate transaction.
    /// Repeated installation errors. Trusted writers and worker cleanup remain external.
    pub fn enable_cancellation_protocol(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("sql/cancellation_protocol.sql"))?;
        tx.commit()?;
        Ok(())
    }
    /// Optional extension: journal still-recorded stale leases before reaping.
    /// Requires the cancellation protocol. Cannot recover identities already reaped.
    /// Installation and initial stale-lease sweep are one transaction.
    pub fn enable_expiry_quarantine(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("sql/expiry_quarantine.sql"))?;
        tx.execute(REAP, [])?;
        tx.commit()?;
        Ok(())
    }
    /// Record an exact live lease cancellation request and quarantine its repository.
    /// New acquisitions, renewal and settlement are fenced by persistent SQL triggers.
    pub fn request_cancellation(&self, lease: &Lease) -> Result<bool> {
        Ok(self.db.execute(
            include_str!("sql/request_cancellation.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1)
    }
    /// Worker poll: an exact outstanding request, even after expiry or invalidation.
    pub fn cancellation_requested(&self, lease: &Lease) -> Result<bool> {
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM pending_cancellation WHERE train_id=?1 AND owner=?2 AND fence=?3 AND generation=?4 AND manifest=?5 AND nonce=?6)",
            params![lease.train,lease.owner,lease.fence,lease.generation,lease.manifest,lease.nonce], |r| r.get(0))
    }
    /// Trusted acknowledgement only after actual worker cleanup. Atomically records
    /// acknowledgement and releases any still-recorded matching lease. No verdict.
    pub fn acknowledge_cancellation(&self, lease: &Lease) -> Result<bool> {
        Ok(self.db.execute(
            include_str!("sql/ack_cancellation.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1)
    }
    /// Install the optional pre-launch registry on a trusted database with both
    /// cancellation extensions enabled. Existing unregistered workers are not covered.
    pub fn enable_worker_registry(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let enabled: bool = tx.query_row("SELECT count(*)=2 FROM sqlite_schema WHERE type='trigger' AND name IN ('cancel_quarantine','quarantine_stale_release')", [], |r| r.get(0))?;
        if !enabled {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.execute_batch(include_str!("sql/worker_registry.sql"))?;
        tx.commit()?;
        Ok(())
    }
    /// Install the optional launch gate on a trusted database with the worker registry.
    /// Existing claims cannot establish whether a worker already launched; enable only
    /// with a quiescent, independently reconciled registry before using gated launchers.
    pub fn enable_worker_launch_gate(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let registry: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='worker_replacement_guard')", [], |r| r.get(0))?;
        if !registry {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let pending: bool =
            tx.query_row("SELECT EXISTS(SELECT 1 FROM pending_worker)", [], |r| {
                r.get(0)
            })?;
        if pending {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.execute_batch(include_str!("sql/worker_launch_gate.sql"))?;
        tx.commit()?;
        Ok(())
    }
    /// Single-use durable authorization for a trusted launcher. Invoke after registration
    /// and immediately before attempting spawn. A successful return is not proof of
    /// spawn; a crash or ambiguous launch must retain the claim until reconciliation.
    /// This cannot atomically couple a SQLite commit to an external process launch.
    pub fn authorize_worker_launch(&self, lease: &Lease) -> Result<bool> {
        Ok(self.db.execute(
            include_str!("sql/authorize_worker_launch.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1)
    }
    /// Reserve an exact active lease BEFORE launching its worker. A successful
    /// registration is single-use; a failed or uncertain launch needs reconciliation.
    pub fn register_worker(&self, lease: &Lease) -> Result<bool> {
        Ok(self.db.execute(
            include_str!("sql/register_worker.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1)
    }
    /// Trusted caller: record confirmed exit and cleanup (or proof no launch occurred).
    /// Must not be used merely because a lease expired or a supervisor disappeared.
    /// Once recorded, never launch another worker using that lease.
    pub fn confirm_worker_cleanup(&self, lease: &Lease) -> Result<bool> {
        Ok(self.db.execute(
            include_str!("sql/confirm_worker_cleanup.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1)
    }
    /// During drain only, retire an exact registered claim that never received
    /// a durable launch permit. Requires a trusted, reconciled launch gate and
    /// exclusive use of gated launchers since installation. Do not use if any
    /// worker may bypass the gate. Authorized or ambiguous launches are denied.
    /// This does not release the lease or acknowledge cancellation.
    pub fn abandon_unpermitted_worker(&mut self, lease: &Lease) -> Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let accepted = tx.execute(
            include_str!("sql/abandon_unpermitted_worker.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce
            ],
        )? == 1;
        tx.commit()?;
        Ok(accepted)
    }
    /// Local durable unresolved claims, not an OS process count.
    pub fn pending_workers(&self) -> Result<i64> {
        self.db
            .query_row("SELECT count(*) FROM pending_worker", [], |r| r.get(0))
    }
    /// Outstanding cleanup acknowledgements; zero is not proof of process exit.
    pub fn pending_cancellations(&self) -> Result<i64> {
        self.db
            .query_row("SELECT count(*) FROM pending_cancellation", [], |r| {
                r.get(0)
            })
    }
    /// Opt-in, one-time installation on a trusted v3 database. Repeated installation
    /// fails; no automatic schema upgrade. Existing clients may invalidate generations.
    pub fn enable_cache_hints(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(CACHE_HINT_SCHEMA)?;
        tx.commit()?;
        Ok(())
    }
    /// Stores a caller-supplied advisory digest against the active lease's
    /// repository generation and sealed manifest. Does not authenticate evidence.
    pub fn store_cache_hint(&self, lease: &Lease, digest: &[u8; 32]) -> Result<bool> {
        if *digest == [0; 32] {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(self.db.execute(
            STORE_CACHE_HINT,
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce,
                &digest[..]
            ],
        )? == 1)
    }
    /// Advisory snapshot only. A true result is neither proof of qualification
    /// nor an authorization to skip CI, settle work, or promote a candidate.
    pub fn has_cache_hint(&self, lease: &Lease, digest: &[u8; 32]) -> Result<bool> {
        if *digest == [0; 32] {
            return Err(rusqlite::Error::InvalidQuery);
        }
        self.db.query_row(
            LOOKUP_CACHE_HINT,
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce,
                &digest[..]
            ],
            |row| row.get(0),
        )
    }
    /// Installs the optional observation ledger atomically; repeated installation errors.
    pub fn enable_observation_ledger(&mut self) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("sql/cache_observation.sql"))?;
        tx.commit()?;
        Ok(())
    }
    /// Record observations even after worker lease expiry, so late revocations
    /// remain effective. Requires the current repository generation and manifest.
    /// Caller authentication and external freshness are not provided by this API.
    pub fn append_observation(&self, o: &CacheObservation) -> Result<()> {
        self.db.execute(
            "INSERT INTO scheduler_observation VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            params![o.repo,o.generation,&o.manifest[..],o.run_id,o.attempt,o.seq,
                &o.tree,&o.head,&o.policy[..],&o.profile[..],&o.toolchain[..],&o.environment[..],
                &o.dependencies[..],&o.harness[..],&o.workflow[..],o.status.as_str(),
                o.material_steps,o.complete_roster,o.negative_controls],
        )?;
        Ok(())
    }
    /// Advisory snapshot, not authorization to skip CI, settle, or promote.
    /// Requires a live lease and complete expected observation identity.
    pub fn has_observation_hint(&self, lease: &Lease, o: &CacheObservation) -> Result<bool> {
        if o.status != ObservationStatus::Pass {
            return Ok(false);
        }
        self.db.query_row(
            include_str!("sql/lookup_observation.sql"),
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce,
                o.repo,
                o.generation,
                &o.manifest[..],
                o.run_id,
                o.attempt,
                o.seq,
                &o.tree,
                &o.head,
                &o.policy[..],
                &o.profile[..],
                &o.toolchain[..],
                &o.environment[..],
                &o.dependencies[..],
                &o.harness[..],
                &o.workflow[..],
                o.material_steps,
                o.complete_roster,
                o.negative_controls
            ],
            |row| row.get(0),
        )
    }
    /// Fixture verdicts only; not an authorization interface. SQL trigger settles atomically.
    pub fn settle_fixture(&self, lease: &Lease, kind: FixtureVerdict) -> Result<()> {
        self.db.execute(
            SETTLE,
            params![
                lease.train,
                lease.owner,
                lease.fence,
                lease.generation,
                lease.manifest,
                lease.nonce,
                kind.as_str()
            ],
        )?;
        Ok(())
    }
}
fn migrate_v2_connection(db: &mut Connection) -> Result<usize> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version != 2 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let reclaimed = tx.execute(RECOVER_UNREACHABLE, [])?;
    tx.execute_batch(DEADLINE_GUARDS)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(reclaimed)
}
fn configure(db: &Connection) -> Result<()> {
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "FULL")?;
    Ok(())
}
fn validate(batch: &[Candidate]) -> Result<()> {
    if batch.is_empty() || batch.len() > 15 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let ids: BTreeSet<_> = batch.iter().map(|x| x.id).collect();
    let digests: BTreeSet<_> = batch.iter().map(|x| x.manifest).collect();
    if ids.len() != batch.len() || digests.len() != batch.len() {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut remaining = BTreeMap::new();
    for t in batch {
        let parents: BTreeSet<_> = t.parents.iter().copied().collect();
        if t.id <= 0
            || t.repository <= 0
            || t.manifest == [0; 32]
            || parents.len() != t.parents.len()
            || parents.contains(&t.id)
            || !parents.is_subset(&ids)
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        remaining.insert(t.id, parents);
    }
    while !remaining.is_empty() {
        let ready: BTreeSet<_> = remaining
            .iter()
            .filter_map(|(id, ps)| ps.is_empty().then_some(*id))
            .collect();
        if ready.is_empty() {
            return Err(rusqlite::Error::InvalidQuery);
        }
        remaining.retain(|id, ps| {
            ps.retain(|p| !ready.contains(p));
            !ready.contains(id)
        });
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_databases_reject_foreign_leases() {
        let batch = [Candidate {
            id: 1,
            repository: 1,
            manifest: [1; 32],
            parents: vec![],
        }];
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
        let mut s = Scheduler::create(
            ":memory:",
            &[Candidate {
                id: 1,
                repository: 1,
                manifest: [1; 32],
                parents: vec![],
            }],
        )
        .unwrap();
        assert!(!s.clock_exhausted().unwrap());
        assert!(s.tick(CLOCK_MAX - 1).unwrap());
        let lease = s.acquire(1, "worker", 1).unwrap().unwrap();
        assert!(s.tick(CLOCK_MAX).unwrap());
        assert!(s.clock_exhausted().unwrap());
        let state: String =
            s.db.query_row("SELECT state FROM train WHERE id=1", [], |row| row.get(0))
                .unwrap();
        assert_eq!(state, "queued");
        assert!(s.settle_fixture(&lease, FixtureVerdict::Pass).is_err());
        assert!(s.acquire(1, "worker", 1).unwrap().is_none());
        assert!(!s.tick(CLOCK_MAX - 1).unwrap());
        assert!(s.tick(CLOCK_MAX + 1).is_err());
    }
    #[test]
    fn v2_deadline_migration_preserves_valid_leases_and_receipts() {
        let batch = [
            Candidate {
                id: 1,
                repository: 1,
                manifest: [1; 32],
                parents: vec![],
            },
            Candidate {
                id: 2,
                repository: 2,
                manifest: [2; 32],
                parents: vec![],
            },
            Candidate {
                id: 3,
                repository: 3,
                manifest: [3; 32],
                parents: vec![],
            },
        ];
        let mut s = Scheduler::create(":memory:", &batch).unwrap();
        let completed = s.acquire(3, "worker", 2).unwrap().unwrap();
        s.settle_fixture(&completed, FixtureVerdict::Pass).unwrap();
        let invalid = s.acquire(1, "worker", 2).unwrap().unwrap();
        let valid = s.acquire(2, "worker", 2).unwrap().unwrap();
        s.db.execute_batch("DROP TRIGGER deadline_insert_guard; DROP TRIGGER deadline_update_guard; PRAGMA user_version=2;").unwrap();
        s.db.execute("UPDATE train SET deadline=?1 WHERE id=1", [CLOCK_MAX + 1])
            .unwrap();
        // Force failure after reaping and after the first trigger is installed.
        s.db.execute_batch(
            "CREATE TRIGGER deadline_update_guard AFTER UPDATE ON train BEGIN SELECT 1; END;",
        )
        .unwrap();
        assert!(migrate_v2_connection(&mut s.db).is_err());
        let deadline: i64 =
            s.db.query_row("SELECT deadline FROM train WHERE id=1", [], |r| r.get(0))
                .unwrap();
        assert_eq!(deadline, CLOCK_MAX + 1);
        let version: i64 =
            s.db.pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
        assert_eq!(version, 2);
        let first_guard: i64 =
            s.db.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name='deadline_insert_guard'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(first_guard, 0);
        s.db.execute_batch("DROP TRIGGER deadline_update_guard;")
            .unwrap();
        assert_eq!(migrate_v2_connection(&mut s.db).unwrap(), 1);
        assert!(migrate_v2_connection(&mut s.db).is_err());
        assert!(s.settle_fixture(&invalid, FixtureVerdict::Pass).is_err());
        assert!(!s.renew(&invalid, 3).unwrap());
        assert!(s
            .db
            .execute("UPDATE train SET deadline=?1 WHERE id=2", [CLOCK_MAX + 1])
            .is_err());
        let count: i64 =
            s.db.query_row("SELECT count(*) FROM receipt", [], |r| r.get(0))
                .unwrap();
        assert_eq!(count, 1);
        s.settle_fixture(&valid, FixtureVerdict::Pass).unwrap();
        let version: i64 =
            s.db.pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
        assert_eq!(version, 3);
    }
    #[test]
    fn cache_hints_share_live_scheduler_generation() {
        let mut s = Scheduler::create(
            ":memory:",
            &[Candidate {
                id: 1,
                repository: 1,
                manifest: [1; 32],
                parents: vec![],
            }],
        )
        .unwrap();
        s.enable_cache_hints().unwrap();
        assert!(s.enable_cache_hints().is_err());
        let old = s.acquire(1, "worker", 2).unwrap().unwrap();
        let digest = [7; 32];
        assert!(s.store_cache_hint(&old, &digest).unwrap());
        assert!(!s.store_cache_hint(&old, &digest).unwrap());
        assert!(s.has_cache_hint(&old, &digest).unwrap());
        assert!(!s.has_cache_hint(&old, &[8; 32]).unwrap());
        assert!(s.store_cache_hint(&old, &[0; 32]).is_err());
        s.settle_fixture(&old, FixtureVerdict::Infrastructure)
            .unwrap();
        assert!(!s.has_cache_hint(&old, &digest).unwrap());
        assert!(s.tick(1).unwrap());
        let retry = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert!(s.has_cache_hint(&retry, &digest).unwrap());
        assert!(!s.store_cache_hint(&old, &digest).unwrap());
        assert!(s.invalidate(1).unwrap());
        assert!(!s.has_cache_hint(&retry, &digest).unwrap());
        assert!(!s.store_cache_hint(&retry, &digest).unwrap());
        assert!(s.acquire(1, "worker", 2).unwrap().is_none());
        assert!(s.tick(3).unwrap());
        let fresh = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert!(!s.has_cache_hint(&fresh, &digest).unwrap());
        assert!(s.store_cache_hint(&fresh, &digest).unwrap());
        assert!(s.has_cache_hint(&fresh, &digest).unwrap());
        let count: i64 =
            s.db.query_row("SELECT count(*) FROM receipt", [], |row| row.get(0))
                .unwrap();
        assert_eq!(count, 1); // only the explicit infrastructure fixture verdict
    }
    #[test]
    fn observation_revocation_hides_pass_without_settlement() {
        let mut s = Scheduler::create(
            ":memory:",
            &[Candidate {
                id: 1,
                repository: 1,
                manifest: [1; 32],
                parents: vec![],
            }],
        )
        .unwrap();
        s.enable_observation_ledger().unwrap();
        assert!(s.enable_observation_ledger().is_err());
        let lease = s.acquire(1, "worker", 2).unwrap().unwrap();
        let pass = CacheObservation {
            repo: 1,
            generation: 1,
            manifest: [1; 32],
            run_id: 10,
            attempt: 1,
            seq: 1,
            tree: vec![2; 20],
            head: vec![3; 20],
            policy: [4; 32],
            profile: [5; 32],
            toolchain: [6; 32],
            environment: [7; 32],
            dependencies: [8; 32],
            harness: [9; 32],
            workflow: [10; 32],
            status: ObservationStatus::Pass,
            material_steps: 3,
            complete_roster: true,
            negative_controls: true,
        };
        s.append_observation(&pass).unwrap();
        assert!(s.has_observation_hint(&lease, &pass).unwrap());
        let mut revoked = pass.clone();
        revoked.seq = 2;
        revoked.status = ObservationStatus::Revoked;
        s.append_observation(&revoked).unwrap();
        assert!(!s.has_observation_hint(&lease, &pass).unwrap());
        let count: i64 =
            s.db.query_row("SELECT count(*) FROM receipt", [], |r| r.get(0))
                .unwrap();
        assert_eq!(count, 0);
    }
    #[test]
    fn drain_stops_acquisition_and_renewal_but_preserves_completion() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 2,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        assert!(!s.is_draining().unwrap());
        assert!(s.poll_drain().is_err());
        let lease = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert_eq!(s.begin_drain().unwrap(), 1);
        assert!(s.is_draining().unwrap());
        assert!(s.acquire(2, "worker", 2).unwrap().is_none());
        assert!(!s.renew(&lease, 3).unwrap());
        s.settle_fixture(&lease, FixtureVerdict::Pass).unwrap();
        assert_eq!(s.poll_drain().unwrap(), 0);
        assert_eq!(s.begin_drain().unwrap(), 0);
        assert!(s.acquire(2, "worker", 2).unwrap().is_none());
    }
    #[test]
    fn acknowledged_cancellation_preserves_attempts_and_rejects_replay() {
        let mut s = Scheduler::create(
            ":memory:",
            &[Candidate {
                id: 1,
                repository: 1,
                manifest: [1; 32],
                parents: vec![],
            }],
        )
        .unwrap();
        let old = s.acquire(1, "worker", 2).unwrap().unwrap();
        let mut wrong = old.clone();
        wrong.nonce = vec![7; 32];
        assert!(!s.release_cancelled_lease(&wrong).unwrap());
        assert!(s.release_cancelled_lease(&old).unwrap());
        assert!(!s.release_cancelled_lease(&old).unwrap());
        assert!(s.settle_fixture(&old, FixtureVerdict::Pass).is_err());
        assert!(s.acquire(1, "worker", 2).unwrap().is_none());
        assert!(s.tick(1).unwrap());
        let next = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert_eq!(next.fence, old.fence + 1);
        assert!(!s.release_cancelled_lease(&old).unwrap());
        assert!(s.release_cancelled_lease(&next).unwrap());
        let count: i64 =
            s.db.query_row("SELECT count(*) FROM receipt", [], |r| r.get(0))
                .unwrap();
        assert_eq!(count, 0);
    }
    #[test]
    fn cancellation_quarantine_survives_expiry_and_reaping() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 1,
                    manifest: [2; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 3,
                    repository: 2,
                    manifest: [3; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        s.enable_cancellation_protocol().unwrap();
        assert!(s.enable_cancellation_protocol().is_err());
        let lease = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert!(s.request_cancellation(&lease).unwrap());
        assert!(!s.request_cancellation(&lease).unwrap());
        assert!(s.cancellation_requested(&lease).unwrap());
        assert!(s.renew(&lease, 3).is_err());
        assert!(s.settle_fixture(&lease, FixtureVerdict::Pass).is_err());
        assert!(s.tick(2).unwrap());
        // Reap inside a successful unrelated acquisition; pending cleanup survives.
        assert!(s.acquire(3, "worker", 2).unwrap().is_some());
        assert!(s.acquire(2, "worker", 2).unwrap().is_none());
        assert_eq!(s.pending_cancellations().unwrap(), 1);
        let mut wrong = lease.clone();
        wrong.nonce = vec![7; 32];
        assert!(!s.acknowledge_cancellation(&wrong).unwrap());
        assert!(s.acknowledge_cancellation(&lease).unwrap());
        assert!(!s.acknowledge_cancellation(&lease).unwrap());
        assert!(!s.cancellation_requested(&lease).unwrap());
        assert_eq!(s.pending_cancellations().unwrap(), 0);
        assert!(s.acquire(2, "worker", 2).unwrap().is_some());
    }
    #[test]
    fn unrequested_expiry_commits_cleanup_request_before_replacement() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 1,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        assert!(s.enable_expiry_quarantine().is_err());
        let lease = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert!(s.tick(2).unwrap());
        assert!(s.acquire(2, "worker", 2).unwrap().is_none());
        assert_eq!(s.pending_cancellations().unwrap(), 1);
        assert!(s.cancellation_requested(&lease).unwrap());
        let state: String =
            s.db.query_row("SELECT state FROM train WHERE id=1", [], |r| r.get(0))
                .unwrap();
        assert_eq!(state, "queued");
        assert!(s.settle_fixture(&lease, FixtureVerdict::Pass).is_err());
        assert!(s.acknowledge_cancellation(&lease).unwrap());
        assert!(!s.acknowledge_cancellation(&lease).unwrap());
        assert!(s.acquire(2, "worker", 2).unwrap().is_some());
    }
    #[test]
    fn registered_worker_blocks_receipts_and_replacement_until_cleanup() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 1,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        assert!(s.enable_worker_registry().is_err());
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        let lease = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert!(s.register_worker(&lease).unwrap());
        assert!(!s.register_worker(&lease).unwrap());
        assert!(s.settle_fixture(&lease, FixtureVerdict::Pass).is_err());
        assert!(s.request_cancellation(&lease).unwrap());
        assert!(s.acknowledge_cancellation(&lease).is_err());
        assert!(s.tick(2).unwrap());
        assert!(s.acquire(2, "worker", 2).unwrap().is_none());
        assert_eq!(s.pending_workers().unwrap(), 1);
        assert!(s.confirm_worker_cleanup(&lease).unwrap());
        assert!(!s.confirm_worker_cleanup(&lease).unwrap());
        assert!(s.acquire(2, "worker", 2).unwrap().is_none());
        assert!(s.acknowledge_cancellation(&lease).unwrap());
        assert!(s.acquire(2, "worker", 2).unwrap().is_some());
    }
    #[test]
    fn gated_launch_is_single_use_and_fenced_by_cancellation() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 2,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        assert!(s.enable_worker_launch_gate().is_err());
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        let first = s.acquire(1, "worker", 3).unwrap().unwrap();
        assert!(s.register_worker(&first).unwrap());
        assert!(s.enable_worker_launch_gate().is_err());
        assert!(s.confirm_worker_cleanup(&first).unwrap());
        s.enable_worker_launch_gate().unwrap();
        assert!(!s.authorize_worker_launch(&first).unwrap());
        s.settle_fixture(&first, FixtureVerdict::Pass).unwrap();
        let second = s.acquire(2, "worker", 3).unwrap().unwrap();
        assert!(!s.authorize_worker_launch(&second).unwrap());
        assert!(s.register_worker(&second).unwrap());
        let mut wrong = second.clone();
        wrong.nonce = vec![7; 32];
        assert!(!s.authorize_worker_launch(&wrong).unwrap());
        assert!(s.authorize_worker_launch(&second).unwrap());
        assert!(!s.authorize_worker_launch(&second).unwrap());
        assert!(s.request_cancellation(&second).unwrap());
        assert!(!s.authorize_worker_launch(&second).unwrap());
        assert!(s.confirm_worker_cleanup(&second).unwrap());
        assert!(s.acknowledge_cancellation(&second).unwrap());
        assert!(!s.authorize_worker_launch(&second).unwrap());
    }
    #[test]
    fn begin_tracked_drain_is_atomic_and_idempotent() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 2,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        let a = s.acquire(1, "worker-a", 2).unwrap().unwrap();
        assert!(s.begin_tracked_drain().is_err());
        assert!(!s.is_draining().unwrap());
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        s.enable_worker_launch_gate().unwrap();
        assert!(s.register_worker(&a).unwrap());
        assert!(s.authorize_worker_launch(&a).unwrap());
        let first = s.begin_tracked_drain().unwrap();
        assert_eq!(
            first,
            TrackedDrainStatus {
                running_leases: 1,
                pending_workers: 1,
                pending_cancellations: 0
            }
        );
        assert_eq!(first, s.begin_tracked_drain().unwrap());
        assert_eq!(first, s.poll_tracked_drain().unwrap());
        assert!(s.acquire(2, "worker-b", 2).unwrap().is_none());
        assert!(s.tick(2).unwrap());
        let expired = s.poll_tracked_drain().unwrap();
        assert_eq!(
            expired,
            TrackedDrainStatus {
                running_leases: 0,
                pending_workers: 1,
                pending_cancellations: 1
            }
        );
        assert!(!expired.locally_quiescent());
        assert!(s.confirm_worker_cleanup(&a).unwrap());
        assert!(s.acknowledge_cancellation(&a).unwrap());
        assert!(s.begin_tracked_drain().unwrap().locally_quiescent());
    }

    #[test]
    fn unpermitted_drain_claim_retirement_preserves_authorized_worker_debt() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 2,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        s.enable_worker_launch_gate().unwrap();
        let a = s.acquire(1, "worker-a", 2).unwrap().unwrap();
        let b = s.acquire(2, "worker-b", 2).unwrap().unwrap();
        assert!(s.register_worker(&a).unwrap());
        assert!(s.register_worker(&b).unwrap());
        assert!(s.authorize_worker_launch(&b).unwrap());
        assert!(!s.abandon_unpermitted_worker(&a).unwrap());
        s.begin_drain().unwrap();
        assert_eq!(
            s.begin_tracked_drain().unwrap(),
            TrackedDrainStatus {
                running_leases: 2,
                pending_workers: 2,
                pending_cancellations: 0
            }
        );
        assert!(s.request_cancellation(&a).unwrap());
        let mut wrong = a.clone();
        wrong.nonce = vec![7; 32];
        assert!(!s.abandon_unpermitted_worker(&wrong).unwrap());
        assert!(!s.abandon_unpermitted_worker(&b).unwrap());
        assert!(s.abandon_unpermitted_worker(&a).unwrap());
        assert!(!s.abandon_unpermitted_worker(&a).unwrap());
        assert!(!s.authorize_worker_launch(&a).unwrap());
        let status = s.poll_tracked_drain().unwrap();
        assert_eq!(
            status,
            TrackedDrainStatus {
                running_leases: 2,
                pending_workers: 1,
                pending_cancellations: 1
            }
        );
        assert!(s.acknowledge_cancellation(&a).unwrap());
        assert!(!s.poll_tracked_drain().unwrap().locally_quiescent());
        assert_eq!(s.pending_workers().unwrap(), 1);
    }
    #[test]
    fn tracked_drain_does_not_confuse_lease_expiry_with_worker_cleanup() {
        let mut s = Scheduler::create(
            ":memory:",
            &[
                Candidate {
                    id: 1,
                    repository: 1,
                    manifest: [1; 32],
                    parents: vec![],
                },
                Candidate {
                    id: 2,
                    repository: 2,
                    manifest: [2; 32],
                    parents: vec![],
                },
            ],
        )
        .unwrap();
        assert!(s.poll_tracked_drain().is_err());
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        s.enable_worker_launch_gate().unwrap();
        let a = s.acquire(1, "worker-a", 2).unwrap().unwrap();
        let b = s.acquire(2, "worker-b", 2).unwrap().unwrap();
        for lease in [&a, &b] {
            assert!(s.register_worker(lease).unwrap());
            assert!(s.authorize_worker_launch(lease).unwrap());
        }
        assert!(s.poll_tracked_drain().is_err());
        assert_eq!(s.begin_drain().unwrap(), 2);
        assert!(s.tick(2).unwrap());
        assert_eq!(s.poll_drain().unwrap(), 0);
        let status = s.poll_tracked_drain().unwrap();
        assert_eq!(
            status,
            TrackedDrainStatus {
                running_leases: 0,
                pending_workers: 2,
                pending_cancellations: 2
            }
        );
        assert!(!status.locally_quiescent());
        for lease in [&a, &b] {
            assert!(s.confirm_worker_cleanup(lease).unwrap());
            assert!(!s.poll_tracked_drain().unwrap().locally_quiescent());
            assert!(s.acknowledge_cancellation(lease).unwrap());
        }
        assert!(s.poll_tracked_drain().unwrap().locally_quiescent());
    }
    #[test]
    fn stale_and_replay_rejected() {
        let mut s = Scheduler::create(
            ":memory:",
            &[Candidate {
                id: 1,
                repository: 1,
                manifest: [1; 32],
                parents: vec![],
            }],
        )
        .unwrap();
        let old = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert!(s.invalidate(1).unwrap());
        assert!(s.settle_fixture(&old, FixtureVerdict::Pass).is_err());
        assert!(s.acquire(1, "worker", 2).unwrap().is_none());
        assert!(s.tick(1).unwrap());
        let new = s.acquire(1, "worker", 2).unwrap().unwrap();
        assert_ne!(old.fence, new.fence);
        s.settle_fixture(&new, FixtureVerdict::Pass).unwrap();
        assert!(s.settle_fixture(&new, FixtureVerdict::Pass).is_err());
    }
}
