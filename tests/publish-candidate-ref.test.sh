#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "$0")/.." && pwd)/scripts/publish-candidate-ref.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/atto-publish-test.XXXXXX")
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT INT TERM

git init --bare "$tmp/remote.git" >/dev/null
git init "$tmp/work" >/dev/null
git -C "$tmp/work" config user.email test@example.invalid
git -C "$tmp/work" config user.name "Atto Integration Test"

printf 'base\n' > "$tmp/work/file.txt"
git -C "$tmp/work" add file.txt
git -C "$tmp/work" commit -m base >/dev/null
base=$(git -C "$tmp/work" rev-parse HEAD)

printf 'candidate\n' >> "$tmp/work/file.txt"
git -C "$tmp/work" commit -am candidate >/dev/null
candidate=$(git -C "$tmp/work" rev-parse HEAD)
git -C "$tmp/work" remote add origin "$tmp/remote.git"

"$script" "$tmp/work" origin integration/candidate-test "$candidate" "$base"
"$script" "$tmp/work" origin integration/candidate-test "$candidate" "$base"
published=$(git --git-dir="$tmp/remote.git" rev-parse refs/heads/integration/candidate-test)
[[ "$published" == "$candidate" ]]

printf 'other\n' >> "$tmp/work/file.txt"
git -C "$tmp/work" commit -am other >/dev/null
other=$(git -C "$tmp/work" rev-parse HEAD)
if "$script" "$tmp/work" origin integration/candidate-test "$other" "$base" >"$tmp/negative.log" 2>&1; then
  echo "ERROR: a different SHA overwrote an existing candidate ref" >&2
  exit 1
fi
grep -q "refusing to overwrite" "$tmp/negative.log"

for invalid_ref in integration/candidate-../main integration/candidate-name.lock integration/candidate-name/.hidden; do
  if "$script" "$tmp/work" origin "$invalid_ref" "$other" "$base" >"$tmp/invalid.log" 2>&1; then
    echo "ERROR: unsafe candidate ref was accepted: $invalid_ref" >&2
    exit 1
  fi
done
if "$script" "$tmp/work" --upload-pack origin integration/candidate-injection "$other" "$base" >"$tmp/remote.log" 2>&1; then
  echo "ERROR: option-like remote was accepted" >&2
  exit 1
fi
grep -q "remote must be a configured remote name" "$tmp/remote.log"

echo "PASS: create, idempotent publish, immutable-ref negative, unsafe-ref negative"
