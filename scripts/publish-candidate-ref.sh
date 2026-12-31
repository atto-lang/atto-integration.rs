#!/usr/bin/env bash
# Publish an exact, locally-built candidate commit as a new disposable branch.
# Never force-push or update an existing candidate branch.
set -euo pipefail

usage() {
  echo "usage: $0 <local-repo> <remote> <integration/candidate-NAME> <candidate-sha> <base-sha>" >&2
  exit 2
}
[[ $# -eq 5 ]] || usage
repo=$(cd "$1" && pwd)
remote=$2
candidate_ref=$3
candidate_sha=$4
base_sha=$5

[[ "$candidate_ref" =~ ^integration/candidate-[A-Za-z0-9._-]+$ ]] || {
  echo "candidate ref must match integration/candidate-NAME" >&2; exit 2;
}
[[ "$candidate_ref" != *..* && "$candidate_ref" != */ && "$candidate_ref" != *.@* ]] || {
  echo "unsafe candidate ref" >&2; exit 2;
}
git check-ref-format "refs/heads/$candidate_ref" >/dev/null || {
  echo "candidate ref is not a valid Git branch name" >&2; exit 2;
}
[[ "$remote" != -* ]] || { echo "remote must be a configured remote name, not an option" >&2; exit 2; }
git -C "$repo" remote get-url "$remote" >/dev/null 2>&1 || {
  echo "remote must already be configured in the local repository" >&2; exit 2;
}
valid_sha() { [[ "$1" =~ ^[0-9a-fA-F]{40}$ ]]; }
valid_sha "$candidate_sha" || { echo "invalid candidate SHA" >&2; exit 2; }
valid_sha "$base_sha" || { echo "invalid base SHA" >&2; exit 2; }

git -C "$repo" rev-parse --git-dir >/dev/null
git -C "$repo" cat-file -e "${candidate_sha}^{commit}"
git -C "$repo" cat-file -e "${base_sha}^{commit}"
git -C "$repo" merge-base --is-ancestor "$base_sha" "$candidate_sha" || {
  echo "candidate is not descended from the declared base SHA" >&2; exit 1;
}

existing=$(git -C "$repo" ls-remote --heads "$remote" "refs/heads/$candidate_ref" | awk 'NR==1 {print $1}')
if [[ -n "$existing" ]]; then
  if [[ "$existing" == "$candidate_sha" ]]; then
    echo "ALREADY_PUBLISHED=$candidate_sha"
    exit 0
  fi
  echo "candidate branch already exists at $existing; refusing to overwrite it" >&2
  exit 1
fi

local_ref="refs/atto-integration/publish/${candidate_sha}"
cleanup() { git -C "$repo" update-ref -d "$local_ref" >/dev/null 2>&1 || true; }
trap cleanup EXIT INT TERM
git -C "$repo" update-ref "$local_ref" "$candidate_sha"
# The empty expected value is a create-only lease. If another writer creates
# the ref after ls-remote, this push fails instead of fast-forwarding it.
git -C "$repo" push --force-with-lease="refs/heads/$candidate_ref:" "$remote" "$local_ref:refs/heads/$candidate_ref"

published=$(git -C "$repo" ls-remote --heads "$remote" "refs/heads/$candidate_ref" | awk 'NR==1 {print $1}')
[[ "$published" == "$candidate_sha" ]] || {
  echo "post-push ref verification failed: expected $candidate_sha, found ${published:-missing}" >&2
  exit 1
}
echo "PUBLISHED_REF=refs/heads/$candidate_ref"
echo "PUBLISHED_SHA=$published"
echo "BASE_SHA=$base_sha"
