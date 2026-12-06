#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "$0")/.." && pwd)/scripts/build-candidate.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/atto-build-test.XXXXXX")
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT INT TERM

git init "$tmp/repo" >/dev/null
git -C "$tmp/repo" config user.email test@example.invalid
git -C "$tmp/repo" config user.name "Atto Integration Test"

printf 'base\n' > "$tmp/repo/value.txt"
git -C "$tmp/repo" add value.txt
git -C "$tmp/repo" commit -m base >/dev/null
base=$(git -C "$tmp/repo" rev-parse HEAD)
git -C "$tmp/repo" branch -M main

git -C "$tmp/repo" checkout -b feature-a >/dev/null
printf 'feature-a\n' > "$tmp/repo/value.txt"
git -C "$tmp/repo" commit -am feature-a >/dev/null
head_a=$(git -C "$tmp/repo" rev-parse HEAD)

git -C "$tmp/repo" checkout main >/dev/null
git -C "$tmp/repo" checkout -b feature-b >/dev/null
printf 'feature-b\n' > "$tmp/repo/value.txt"
git -C "$tmp/repo" commit -am feature-b >/dev/null
head_b=$(git -C "$tmp/repo" rev-parse HEAD)

refs_before=$(git -C "$tmp/repo" show-ref)
worktrees_before=$(git -C "$tmp/repo" worktree list --porcelain | grep -c '^worktree ')
output=$("$script" "$tmp/repo" "$base" "$head_a")
candidate=$(printf '%s\n' "$output" | sed -n 's/^CANDIDATE_SHA=//p')
[[ "$candidate" =~ ^[0-9a-f]{40}$ ]]
git -C "$tmp/repo" cat-file -e "${candidate}^{commit}"
[[ "$(git -C "$tmp/repo" rev-parse HEAD)" == "$head_b" ]]
[[ "$(git -C "$tmp/repo" show-ref)" == "$refs_before" ]]
[[ "$(git -C "$tmp/repo" worktree list --porcelain | grep -c '^worktree ')" == "$worktrees_before" ]]

if "$script" "$tmp/repo" "$base" "$head_a" "$head_b" >"$tmp/conflict.log" 2>&1; then
  echo "ERROR: conflicting candidate heads unexpectedly merged" >&2
  exit 1
fi
grep -q "candidate conflict" "$tmp/conflict.log"
[[ "$(git -C "$tmp/repo" rev-parse HEAD)" == "$head_b" ]]
[[ "$(git -C "$tmp/repo" show-ref)" == "$refs_before" ]]
[[ "$(git -C "$tmp/repo" worktree list --porcelain | grep -c '^worktree ')" == "$worktrees_before" ]]

echo "PASS: detached candidate build, source refs unchanged, conflict cleanup"
