#!/usr/bin/env bash
# Build an isolated local integration candidate from already-fetched exact SHAs.
# No contributor or trunk refs are created, updated, or pushed.
set -euo pipefail

usage() {
  echo "usage: $0 <local-git-repo> <base-sha> <head-sha> [<head-sha> ...]" >&2
  exit 2
}
[[ $# -ge 3 ]] || usage
repo=$(cd "$1" && pwd)
base=$2
shift 2
heads=("$@")

valid_sha() { [[ "$1" =~ ^[0-9a-fA-F]{40}$ ]]; }
valid_sha "$base" || { echo "invalid base SHA" >&2; exit 2; }
for sha in "${heads[@]}"; do valid_sha "$sha" || { echo "invalid head SHA: $sha" >&2; exit 2; }; done

git -C "$repo" rev-parse --git-dir >/dev/null
git -C "$repo" cat-file -e "${base}^{commit}"
for sha in "${heads[@]}"; do git -C "$repo" cat-file -e "${sha}^{commit}"; done

worktree=$(mktemp -d "${TMPDIR:-/tmp}/atto-integration.XXXXXX")
rmdir "$worktree"
cleanup() {
  git -C "$repo" worktree remove --force "$worktree" >/dev/null 2>&1 || true
  git -C "$repo" worktree prune >/dev/null 2>&1 || true
}
trap cleanup EXIT INT TERM

git -C "$repo" worktree add --detach "$worktree" "$base" >/dev/null
for sha in "${heads[@]}"; do
  echo "Integrating exact commit $sha"
  if ! git -C "$worktree" -c rerere.enabled=false merge --no-edit --no-ff "$sha"; then
    echo "candidate conflict: resolve in a PR/integration-fix branch; this worktree will be discarded" >&2
    exit 1
  fi
done

candidate=$(git -C "$worktree" rev-parse HEAD)
echo "CANDIDATE_SHA=$candidate"
echo "BASE_SHA=$base"
printf 'INCLUDED_HEAD_SHA=%s\n' "${heads[@]}"
