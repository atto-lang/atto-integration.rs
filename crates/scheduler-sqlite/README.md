# Rust SQLite scheduler candidate

Draft workspace crate, stacked on #38. Uses rusqlite 0.32 bundled SQLite as in legacy #2. No production promotion API.

Run `python3 crates/scheduler-sqlite/test_sql.py` on a Unix host with SQLite >=3.37. This executes the same embedded SQL, not the Rust wrapper. Rust qualification still requires `cargo fmt --all -- --check`, `cargo test -p atto-scheduler-sqlite-candidate`, `cargo clippy --workspace --all-targets -- -D warnings` and full exact-head workspace CI. No Cargo.lock generated locally; review dependency resolution.

Local SQL execution: 16,105 histories, 62,810 operations, zero oracle disagreements, 187 stale rejection opportunities, nine mutation controls, eight-process acquisition race with one winner, and process-kill rollback. This revision additionally seals clock insertion and deletion and opens existing databases without create permission.

The API is a fixture scheduler using externally supplied manifest digests, a trusted logical clock, and trusted DB writers. A fixture verdict does not establish authenticated provider evidence or remote promotion authority. Historical local completion is not current qualification. Dependencies represent local completion, not remote publication. No real clock driver, schema attestation, migrations, authenticated cache integration, CLI integration, power-loss qualification or production Rust execution established. Raw SQLite access is not a security boundary.
