# Scheduler nonce and explicit restore fencing

Schema v3 rejects v1 and v2 on ordinary open. A trusted, known v2 scheduler database can be upgraded explicitly with Scheduler::migrate_v2(path); v1 remains unsupported. Each acquisition returns a 32-byte random nonce checked by renewal and settlement. This prevents cross-database and rolled-back acquisition replay probabilistically. It does not protect a database copy containing an already active lease by itself.

For a restored copy, quarantine it before any workers open it. Use Scheduler::open_restored to increment all repository generations and reap active leases in one immediate transaction. Preserve attempts and backoff. A generation overflow aborts recovery. Ordinary open preserves live leases. There is no automatic clone detection, external fencing authority, or guarantee that the original database cannot still execute. Historical completion is local only, not qualification or promotion. No authenticated CI ingestion.

Execute python3 test_sql.py, python3 test_nonce.py and python3 test_restore.py from this crate. Python tests execute the embedded SQL, not Rust. Local results: 16,105 histories, 62,810 operations, 187 stale opportunities, zero oracle disagreements; 128 cross-database rejections and 128 omission controls; 64 unrotated clone unsafe admissions and 128 post-recovery rejections, overflow rollback; eight-process race and SIGKILL recovery. Rust wrapper compilation and independent review remain pending.

## Deadline horizon and v2 migration

Stop and fence all old clients, quarantine the database, and make a consistent SQLite backup before migration. Do not deploy an old binary against the upgraded database. The migration takes an immediate transaction, requires user_version=2, reclaims active leases with deadlines outside 1..=9007199254740000, installs deadline-range insert/update triggers, and commits user_version=3. Reclaimed leases consume their existing attempt and receive the normal retry backoff or exhausted state; no qualification or compiler-failure receipt is fabricated. In-range leases and historical receipts are preserved, including in-range expired leases that the normal reaper will handle. A failed trigger installation rolls back both reclamation and the version change. A repeat migration fails closed; ordinary open accepts v3 only.

After migrating a restored copy, run open_restored while the copy is still quarantined. This is not a general schema attestation, arbitrary-version migration, global clone fence, authenticated receipt system or remote promotion gate. Historical receipts remain fixture records. Neither migration nor terminal-clock recovery authorizes rewinding the clock; clock_exhausted() is an operational stop signal.

Verification requires native Rust compilation and execution of v2_deadline_migration_preserves_valid_leases_and_receipts, plus the full exact-head qualification suite.
