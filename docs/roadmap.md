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
