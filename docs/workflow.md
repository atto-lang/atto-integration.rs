# Contributor workflow

Keep changes small, declare dependencies explicitly, and include semantic/API/ABI impact notes. Do not force-push a qualified head; any change invalidates prior receipts.

Run:
```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p atto-integration -- plan examples/candidates.json
```

Plans are advisory only and do not write Git refs or merge PRs.
