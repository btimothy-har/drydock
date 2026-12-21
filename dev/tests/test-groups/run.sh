#!/usr/bin/env bash
# Runs dev/test-groups against small throwaway crates: every test lands in exactly one group, a
# test added later is picked up, and a test file cargo would not run fails the split. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

crate=$dir/crate
mkdir -p "$crate/src" "$crate/tests/wide"
printf '[package]\nname = "sample"\nversion = "0.1.0"\nedition = "2021"\n' >"$crate/Cargo.toml"
: >"$crate/src/lib.rs"
filler() { head -c "$1" /dev/zero | tr '\0' 'a'; }
filler 3000 >"$crate/tests/wide/main.rs"
filler 1000 >"$crate/tests/one.rs"
filler 900 >"$crate/tests/two.rs"
filler 800 >"$crate/tests/three.rs"

failures=0
fail() { printf 'FAIL: %s\n' "$1" >&2; failures=$((failures + 1)); }

# What every group runs, one name per line, sorted.
names_of() { jq -r '.[].args' | tr ' ' '\n' | sed 's/^--//' | grep -vx test | sort; }

out=$("$repo/dev/test-groups" "$crate" 2)
[ "$(names_of <<<"$out" | tr '\n' ' ')" = "bins doc lib one three two wide " ] || fail "every test runs in exactly one group: $out"
[ "$(jq -r '.[] | select(.args | contains("--test wide")) | .args' <<<"$out")" = "--test wide" ] || fail "the heaviest test has a group to itself: $out"

: >"$crate/tests/four.rs"
"$repo/dev/test-groups" "$crate" 2 | names_of | grep -qx four || fail "a test added later is in a group"

out=$("$repo/dev/test-groups" "$crate" 9)
[ "$(jq length <<<"$out")" = 6 ] || fail "more groups than items leaves no empty group: $out"

printf '[package]\nname = "sample"\nversion = "0.1.0"\nedition = "2021"\nautotests = false\n' >"$crate/Cargo.toml"
code=0
"$repo/dev/test-groups" "$crate" 2 2>"$dir/err" >/dev/null || code=$?
{ [ "$code" != 0 ] && grep -q 'would run in no group' "$dir/err"; } || fail "a test file cargo does not list fails the split"

exit $((failures > 0))
