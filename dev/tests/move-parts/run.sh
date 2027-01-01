#!/usr/bin/env bash
# The container check runs the cases of move.sh in several jobs, a part in each. Every case has to be
# in exactly one part, also one that is added later. Starts no container.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
move=$root/crates/drydock-server/tests/container/move.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail() { echo "FAIL: $1" >&2; exit 1; }
# parts_hold_all <script> <parts>
parts_hold_all() {
  local part
  for ((part = 1; part <= $2; part++)); do "$1" --cases "$part/$2"; done | sort >"$work/parts"
  "$1" --cases | sort | diff - "$work/parts" || fail "$2 parts do not hold every case once"
}

count=$("$move" --cases | grep -c .)
# The list is that of the script's functions, not an empty one that any parts would hold.
[ "$count" -eq "$(grep -c '^case_' "$move")" ] || fail "--cases prints $count cases"
for parts in 1 2 3 4 7 "$count"; do parts_hold_all "$move" "$parts"; done
echo "ok: the parts hold every case once"

cp "$(dirname "$move")"/*.sh "$work/"
awk '{ print } /^case_whole\(\)/ { print "case_added_later() { true; }" }' "$move" >"$work/move.sh"
"$work/move.sh" --cases >"$work/cases"
grep -qx added_later "$work/cases" || fail "a case added to the script is not listed"
parts_hold_all "$work/move.sh" 4
echo "ok: a case added later is in one of them"

for part in 0/4 5/4 4 /4 1/ 1/0 a/b "1/4 2/4" "" "$((count + 1))/$((count + 1))"; do
  if "$move" --cases "$part" >"$work/out" 2>"$work/err"; then fail "part '$part' is taken"; fi
  grep -Eq "there is no part|has no case" "$work/err" || fail "part '$part': $(cat "$work/err")"
  [ ! -s "$work/out" ] || fail "part '$part' prints cases"
done
if "$move" no-program no_such_case 2>"$work/err"; then fail "a case that does not exist is taken"; fi
grep -q "there is no case no_such_case" "$work/err" || fail "$(cat "$work/err")"
echo "ok: a part or a case that does not exist is refused"
