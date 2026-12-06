# AttoLang Integration Train

A Rust integration coordinator for collecting, ordering, qualifying, and promoting changes across the AttoLang compiler ecosystem.

## Status

Initial executable scaffold. It currently performs local candidate validation, dependency ordering, conservative change batching, and exact-head evidence validation. It does **not** yet call GitHub APIs, merge pull requests, update staging refs, or promote main.

See [architecture](docs/architecture.md), [policy](policies/merge-policy.md), and [roadmap](docs/roadmap.md).
