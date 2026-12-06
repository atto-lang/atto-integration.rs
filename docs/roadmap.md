# Roadmap

## Phase 0 — Local safety scaffold
- [x] Candidate schema and full-SHA validation
- [x] Dependency ordering and cycle detection
- [x] Conservative path-overlap batching
- [x] Exact-head receipts and fail-closed promotion gate
- [x] Local CLI

## Phase 1 — GitHub read-only
- [ ] Discover PRs and checks in configured repositories
- [ ] Record reviews, changed paths, draft state, and dependencies
- [ ] Immutable candidate manifests and stale-base detection

## Phase 2 — Staging synthesis
- [ ] Disposable staging refs built from manifests
- [ ] Stack/rebase/merge strategy policies
- [ ] Source PR to synthesized commit provenance
- [ ] Conflict classification and resolution proposals

## Phase 3 — Qualification and promotion
- [ ] Backend-specific CI matrix and cross-backend semantic conformance
- [ ] Formal checks and negative controls
- [ ] Mirror tree-equivalence evidence
- [ ] Human approval, compare-and-swap promotion, rollback

## Phase 4 — VCS research
- [ ] Jujutsu stacked-change developer workflow
- [ ] Pijul patch-composition experiment
- [ ] Semantic conflict detection for AST, type system, ownership, ABI, runtime contracts


## Phase 5 — Local candidate materialization
- [x] Verify immutable manifest digest, repository/base/head identities, batch constraints, and dependency order
- [x] Fetch exact PR heads into local-only refs and verify full SHA ancestry
- [x] Merge candidates cumulatively in a disposable worktree using Git's merge engine
- [x] Preserve source PR/head/manifest provenance in merge commit trailers
- [x] Create expected-absent local candidate refs; never push from the materializer
- [ ] Run exact-candidate integrated backend qualification and capture jobs/steps/negative controls
- [ ] Add approved remote staging ref promotion with expected-SHA lease and rollback
