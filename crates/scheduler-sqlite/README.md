# Scheduler nonce and explicit restore fencing

Schema v2 rejects v1 on ordinary open; no migration. Each acquisition returns a 32-byte random nonce checked by renewal and settlement. This prevents cross-database and rolled-back acquisition replay probabilistically. It does not protect a database copy containing an already active lease by itself.

For a restored copy, quarantine it before any workers open it. Use Scheduler::open_restored to increment all repository generations and reap active leases in one immediate transaction. Preserve attempts and backoff. A generation overflow aborts recovery. Ordinary open preserves live leases. There is no automatic clone detection, external fencing authority, or guarantee that the original database cannot still execute. Historical completion is local only, not qualification or promotion. No authenticated CI ingestion.

Execute python3 test_sql.py, python3 test_nonce.py and python3 test_restore.py from this crate. Python tests execute the embedded SQL, not Rust. Local results: 16,105 histories, 62,810 operations, 187 stale opportunities, zero oracle disagreements; 128 cross-database rejections and 128 omission controls; 64 unrotated clone unsafe admissions and 128 post-recovery rejections, overflow rollback; eight-process race and SIGKILL recovery. Rust wrapper compilation and independent review remain pending.
