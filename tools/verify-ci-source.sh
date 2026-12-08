#!/usr/bin/env bash
# Detect accidental checkout/build mutations; not a sandbox for malicious guest code.
set -euo pipefail
phase=$1
: "${EXPECTED_HEAD:?missing expected head}"
test "$(git rev-parse HEAD)" = "$EXPECTED_HEAD"
test "$(git write-tree)" = "$(git rev-parse "$EXPECTED_HEAD^{tree}")"
git diff --exit-code --ignore-submodules=none HEAD -- >/dev/null
untracked=$(git ls-files --others --exclude-standard)
if [ "$phase" = before ]; then
  test -z "$untracked"
else
  # Cargo currently generates a lockfile in this unlocked workspace.
  # This is not a reproducible-dependency qualification.
  test -z "$untracked" || test "$untracked" = Cargo.lock
fi
