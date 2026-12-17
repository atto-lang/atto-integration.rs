#!/usr/bin/env bash
# Physical tracked-source check for trusted CI; not a sandbox for hostile code.
set -euo pipefail
phase=${1:-}
case "$phase" in before|after) ;; *) exit 2 ;; esac
: "${EXPECTED_HEAD:?missing expected head}"
cd "$(git rev-parse --show-toplevel)"
test "$(git rev-parse HEAD)" = "$EXPECTED_HEAD"
test "$(git write-tree)" = "$(git rev-parse "$EXPECTED_HEAD^{tree}")"
# Materialize NUL-delimited inventories so producer errors cannot be swallowed.
manifest=$(mktemp)
extras=$(mktemp)
trap 'rm -f "$manifest" "$extras"' EXIT
git ls-files --stage -z > "$manifest"
git ls-files --others --directory -z > "$extras"
while IFS= read -r -d '' entry; do
  meta=${entry%%$'\t'*}
  path=${entry#*$'\t'}
  read -r mode oid stage <<< "$meta"
  test "$stage" = 0
  case "$mode" in 100644|100755) ;; *) exit 1 ;; esac
  test -f "$path" && test ! -L "$path"
  parent=$path
  while [[ $parent == */* ]]; do
    parent=${parent%/*}
    test -d "$parent" && test ! -L "$parent"
  done
  actual_mode=$(stat -c '%a' -- "$path")
  if (( (8#$actual_mode & 0100) != 0 )); then
    test "$mode" = 100755
  else
    test "$mode" = 100644
  fi
  test "$(git hash-object --no-filters -- "$path")" = "$oid"
done < "$manifest"
while IFS= read -r -d '' path; do
  test "$phase" = after
  case "$path" in
    Cargo.lock) test -f "$path" && test ! -L "$path" ;;
    target/) test -d target && test ! -L target ;;
    *) exit 1 ;;
  esac
done < "$extras"
