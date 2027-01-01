//! Narrow, locally owned direct-child cancellation supervisor.
//! No descendant containment, restart adoption, or remote acknowledgement authority.
use crate::{Lease, Scheduler, REAP};
use rusqlite::{params, TransactionBehavior};
use std::{
    io,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopProgress {
    NotRequested,
    WaitingForExit,
    ExitObserved(ExitStatus),
    Acknowledged,
}

/// A committed permit exists but the OS spawn returned an error. The lease
/// remains quarantined: this error is not a cleanup or no-spawn receipt.
/// A trusted reconciler may use the exact lease to inspect durable obligations.
#[derive(Debug)]
pub struct UnresolvedLaunch {
    pub lease: Lease,
    pub source: io::Error,
}
impl std::fmt::Display for UnresolvedLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "registered worker launch unresolved: {}", self.source)
    }
}
impl std::error::Error for UnresolvedLaunch {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// The caller must bind the actual child to the exact acquired lease, enable both
/// cancellation extensions before launching, retain the sole stdin writer, and
/// keep the supervisor alive until cleanup. The child must treat EOF as STOP.
/// No detached descendants may share resources under this narrow contract.
pub struct OwnedWorker {
    lease: Lease,
    child: Child,
    deadline: Option<Instant>,
    exit: Option<ExitStatus>,
    kill_sent: bool,
    acknowledged: bool,
}

/// Atomically claim and authorize a previously unregistered exact lease.
/// A denied authorization rolls back the registration; a failed/uncertain commit
/// is never permission to spawn. No reaping or external I/O inside this transaction.
fn prepare_launch(scheduler: &mut Scheduler, lease: &Lease) -> rusqlite::Result<bool> {
    let tx = scheduler
        .db
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let enabled: bool = tx.query_row(
        "SELECT count(*)=4 FROM sqlite_schema WHERE type='trigger' AND name IN ('cancel_quarantine','quarantine_stale_release','worker_replacement_guard','worker_launch_intent_guard')",
        [], |r| r.get(0),
    )?;
    if !enabled {
        tx.rollback()?;
        return Ok(false);
    }
    let l = lease;
    if tx.execute(
        include_str!("sql/register_worker.sql"),
        params![l.train, l.owner, l.fence, l.generation, l.manifest, l.nonce],
    )? != 1
        || tx.execute(
            include_str!("sql/authorize_worker_launch.sql"),
            params![l.train, l.owner, l.fence, l.generation, l.manifest, l.nonce],
        )? != 1
    {
        tx.rollback()?;
        return Ok(false);
    }
    tx.commit()?;
    Ok(true)
}

impl OwnedWorker {
    /// Preferred trusted direct-child launcher. Requires all four local extensions.
    /// The supplied command must be a reviewed local worker, not guest input.
    /// The worker must treat stdin EOF as STOP; callers must avoid undrained output pipes.
    /// Once launch authorization commits, any spawn error leaves ownership unresolved.
    /// Cancellation may race between commit and spawn: retain the claim until actual
    /// cleanup is established. This is not process-tree containment or restart adoption.
    pub fn spawn_registered(
        scheduler: &mut Scheduler,
        lease: &Lease,
        command: &mut Command,
    ) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        if !prepare_launch(scheduler, lease)? {
            return Ok(None);
        }
        let child = command
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|source| UnresolvedLaunch {
                lease: lease.clone(),
                source,
            })?;
        Ok(Some(Self {
            lease: lease.clone(),
            child,
            deadline: None,
            exit: None,
            kill_sent: false,
            acknowledged: false,
        }))
    }

    /// Legacy trusted adapter; does not register or authorize launch.
    /// Takes ownership of a directly spawned child. On invalid configuration,
    /// return the child so the caller retains responsibility for it.
    pub fn new(lease: Lease, child: Child) -> Result<Self, Child> {
        if child.stdin.is_none() {
            return Err(child);
        }
        Ok(Self {
            lease,
            child,
            deadline: None,
            exit: None,
            kill_sent: false,
            acknowledged: false,
        })
    }

    /// Persist the request before closing stdin. Reaping and the pending-request
    /// check share the same write transaction, including already expired leases.
    /// A false result leaves the child owned but does not authorize acknowledgement.
    pub fn begin_stop(
        &mut self,
        scheduler: &mut Scheduler,
        grace: Duration,
    ) -> rusqlite::Result<bool> {
        if self.acknowledged {
            return Ok(false);
        }
        if self.deadline.is_some() {
            return Ok(true);
        }
        let deadline = Instant::now()
            .checked_add(grace)
            .ok_or(rusqlite::Error::InvalidQuery)?;
        let tx = scheduler
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let enabled: bool = tx.query_row(
            "SELECT count(*)=2 FROM sqlite_schema WHERE type='trigger' AND name IN ('cancel_quarantine','quarantine_stale_release')",
            [], |r| r.get(0),
        )?;
        if !enabled {
            return Err(rusqlite::Error::InvalidQuery);
        }
        tx.execute(REAP, [])?;
        let l = &self.lease;
        tx.execute(
            include_str!("sql/request_cancellation.sql"),
            params![l.train, l.owner, l.fence, l.generation, l.manifest, l.nonce],
        )?;
        let pending: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pending_cancellation WHERE train_id=?1 AND owner=?2 AND fence=?3 AND generation=?4 AND manifest=?5 AND nonce=?6)",
            params![l.train,l.owner,l.fence,l.generation,l.manifest,l.nonce], |r| r.get(0),
        )?;
        tx.commit()?;
        if !pending {
            return Ok(false);
        }
        self.deadline = Some(deadline);
        drop(self.child.stdin.take()); // cooperative EOF, no blocking pipe write
        Ok(true)
    }

    /// One nonblocking observation. At grace expiry request termination of only
    /// the owned direct child. Sending termination is not exit confirmation.
    /// Caller must continue polling; OS scheduling/exit has no hard upper bound.
    pub fn poll_stop(&mut self) -> io::Result<StopProgress> {
        if self.acknowledged {
            return Ok(StopProgress::Acknowledged);
        }
        let Some(deadline) = self.deadline else {
            return Ok(StopProgress::NotRequested);
        };
        if let Some(status) = self.exit {
            return Ok(StopProgress::ExitObserved(status));
        }
        if let Some(status) = self.child.try_wait()? {
            self.exit = Some(status);
            return Ok(StopProgress::ExitObserved(status));
        }
        if Instant::now() >= deadline && !self.kill_sent {
            // Child::kill targets the owned child, not a caller-supplied PID.
            // Keep ownership and require try_wait on a subsequent poll.
            self.child.kill()?;
            self.kill_sent = true;
        }
        Ok(StopProgress::WaitingForExit)
    }

    /// Trusted resource probe returns an owned exclusive guard covering all
    /// resources in the caller's contract. Hold it until the DB write returns.
    /// Neither process exit alone nor a sent termination signal is sufficient.
    /// An error or missing guard leaves the cleanup journal unresolved.
    pub fn try_acknowledge<G>(
        &mut self,
        scheduler: &Scheduler,
        probe: impl FnOnce() -> io::Result<Option<G>>,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        if self.acknowledged || self.deadline.is_none() || self.exit.is_none() {
            return Ok(false);
        }
        let Some(guard) = probe()? else {
            return Ok(false);
        };
        // A guarded cleanup observation and cancellation acknowledgement must
        // either both commit or neither commit. An absent request cannot consume
        // a registered worker claim. The guard stays held through commit/rollback.
        let tx = scheduler.db.unchecked_transaction()?;
        let registry: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='worker_replacement_guard')",
            [], |r| r.get(0),
        )?;
        let l = &self.lease;
        if registry {
            tx.execute(
                include_str!("sql/confirm_worker_cleanup.sql"),
                params![l.train, l.owner, l.fence, l.generation, l.manifest, l.nonce],
            )?;
        }
        let accepted = tx.execute(
            include_str!("sql/ack_cancellation.sql"),
            params![l.train, l.owner, l.fence, l.generation, l.manifest, l.nonce],
        )? == 1;
        if accepted {
            tx.commit()?;
            self.acknowledged = true;
        } else {
            tx.rollback()?;
        }
        drop(guard);
        Ok(accepted)
    }
}

// No implicit acknowledgement on Drop: dropping a Child is not evidence of
// exit or cleanup. The caller must retain ownership and finish supervision.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Candidate;
    use std::process::{Command, Stdio};
    use std::{io::Read, thread};

    #[test]
    fn fixture_child() {
        let Ok(mode) = std::env::var("ATTO_OWNED_CHILD_FIXTURE") else {
            return;
        };
        if mode == "graceful" {
            let mut data = Vec::new();
            io::stdin().read_to_end(&mut data).unwrap();
        } else {
            thread::sleep(Duration::from_secs(30));
        }
    }

    #[test]
    fn atomic_launch_denial_does_not_leave_claim() {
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
        let lease = s.acquire(1, "worker", 5).unwrap().unwrap();
        assert!(!prepare_launch(&mut s, &lease).unwrap());
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        s.enable_worker_launch_gate().unwrap();
        s.db.execute_batch("CREATE TRIGGER inject_launch_failure BEFORE INSERT ON worker_launch_intent BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        assert!(prepare_launch(&mut s, &lease).is_err());
        assert_eq!(s.pending_workers().unwrap(), 0);
        s.db.execute_batch("DROP TRIGGER inject_launch_failure;")
            .unwrap();
        s.begin_drain().unwrap();
        assert!(!prepare_launch(&mut s, &lease).unwrap());
        assert_eq!(s.pending_workers().unwrap(), 0);
        let count: i64 =
            s.db.query_row("SELECT count(*) FROM worker_claim", [], |r| r.get(0))
                .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn failed_spawn_retains_permit_and_exact_identity() {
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
        s.enable_cancellation_protocol().unwrap();
        s.enable_expiry_quarantine().unwrap();
        s.enable_worker_registry().unwrap();
        s.enable_worker_launch_gate().unwrap();
        let lease = s.acquire(1, "worker", 5).unwrap().unwrap();
        // A child path under the current executable (a file) cannot be executed.
        let mut command = Command::new(std::env::current_exe().unwrap().join("not-a-program"));
        let failure = match OwnedWorker::spawn_registered(&mut s, &lease, &mut command) {
            Err(error) => error,
            Ok(_) => panic!("expected spawn failure"),
        };
        let unresolved = failure
            .downcast_ref::<UnresolvedLaunch>()
            .expect("typed launch error");
        assert_eq!(unresolved.lease, lease);
        assert_eq!(s.pending_workers().unwrap(), 1);
        assert_eq!(
            s.db.query_row("SELECT count(*) FROM worker_launch_intent", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(!s.authorize_worker_launch(&lease).unwrap());
        s.begin_drain().unwrap();
        assert!(!s.abandon_unpermitted_worker(&lease).unwrap());
        assert!(s.request_cancellation(&lease).unwrap());
        match s.acknowledge_cancellation(&lease) {
            Err(rusqlite::Error::SqliteFailure(code, Some(message))) => {
                assert_eq!(code.extended_code, 1811); // SQLITE_CONSTRAINT_TRIGGER
                assert_eq!(message, "worker cleanup pending");
            }
            other => panic!("expected worker cleanup trigger denial, got {other:?}"),
        }
        assert_eq!(
            s.db.query_row("SELECT count(*) FROM cancel_ack", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let status = s.poll_tracked_drain().unwrap();
        assert_eq!(status.pending_workers, 1);
        assert_eq!(status.pending_cancellations, 1);
        assert!(!status.locally_quiescent());
    }

    #[test]
    fn owned_child_stop_requires_exit_and_cleanup_guard() {
        for mode in ["graceful", "forced"] {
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
            s.enable_worker_registry().unwrap();
            s.enable_worker_launch_gate().unwrap();
            let lease = s.acquire(1, "worker", 5).unwrap().unwrap();
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "supervisor::tests::fixture_child", "--nocapture"])
                .env("ATTO_OWNED_CHILD_FIXTURE", mode)
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let mut w = OwnedWorker::spawn_registered(&mut s, &lease, &mut command)
                .unwrap()
                .unwrap();
            assert!(OwnedWorker::spawn_registered(&mut s, &lease, &mut command)
                .unwrap()
                .is_none());
            assert_eq!(w.poll_stop().unwrap(), StopProgress::NotRequested);
            let grace = if mode == "graceful" {
                Duration::from_secs(2)
            } else {
                Duration::ZERO
            };
            assert!(w.begin_stop(&mut s, grace).unwrap());
            assert!(!w.try_acknowledge(&s, || Ok(Some(()))).unwrap());
            assert!(s.acquire(2, "worker", 2).unwrap().is_none());
            let limit = Instant::now() + Duration::from_secs(5);
            loop {
                if let StopProgress::ExitObserved(status) = w.poll_stop().unwrap() {
                    assert_eq!(status.success(), mode == "graceful");
                    break;
                }
                assert!(Instant::now() < limit, "owned child exit timeout");
                thread::sleep(Duration::from_millis(5));
            }
            assert!(!w.try_acknowledge(&s, || Ok(None::<()>)).unwrap());
            assert_eq!(s.pending_workers().unwrap(), 1);
            assert!(s.acquire(2, "worker", 2).unwrap().is_none());
            assert!(w.try_acknowledge(&s, || Ok(Some(()))).unwrap());
            assert_eq!(s.pending_workers().unwrap(), 0);
            assert!(!w.try_acknowledge(&s, || Ok(Some(()))).unwrap());
            assert!(s.acquire(2, "worker", 2).unwrap().is_some());
        }
    }
}
