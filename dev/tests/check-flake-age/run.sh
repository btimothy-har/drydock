#!/usr/bin/env bash
# Runs dev/check-flake-age.sh against fake lock files. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

# A lock holding nixpkgs at a revision whose commit is the given number of days old.
write_lock() { # file, rev, days
  jq -n --arg rev "$2" --argjson days "$3" \
    '{nodes: {nixpkgs: {locked: {type: "github", rev: $rev, lastModified: (now - $days * 86400 | floor)}}, root: {inputs: {nixpkgs: "nixpkgs"}}}, root: "root", version: 7}' >"$1"
}

# A lock with nixpkgs-agents added to another, at a revision the given number of days old.
with_agents() { # file, from, rev, days
  jq --arg rev "$3" --argjson days "$4" '.nodes["nixpkgs-agents"] = {locked: {type: "github", rev: $rev, lastModified: (now - $days * 86400 | floor)}}
    | .nodes.root.inputs["nixpkgs-agents"] = "nixpkgs-agents"' "$2" >"$1"
}

failures=0
check() { # description, expected exit code, expected output, script arguments
  local description=$1 want_code=$2 want_output=$3 code=0 output
  shift 3
  output=$("$repo/dev/check-flake-age.sh" "$@" 2>&1) || code=$?
  if [ "$code" != "$want_code" ] || [ "$output" != "$want_output" ]; then
    printf 'FAIL: %s\n  want exit %s, output: %s\n  got  exit %s, output: %s\n' \
      "$description" "$want_code" "$want_output" "$code" "$output" >&2
    failures=$((failures + 1))
  fi
}

write_lock "$dir/old.lock" a 3.1
cp "$dir/old.lock" "$dir/old-same.lock"
write_lock "$dir/old-other.lock" b 3.1
write_lock "$dir/young.lock" c 2.9
check "old locks at the same revisions pass silently" 0 "" "$dir/old.lock" "$dir/old-same.lock"
check "an input under 3 days old fails" 1 "input nixpkgs in $dir/young.lock was last modified under 3 days ago" "$dir/young.lock"
check "a lock at other revisions than the first fails" 1 "$dir/old-other.lock pins other revisions than $dir/old.lock" "$dir/old.lock" "$dir/old-other.lock"
with_agents "$dir/agents-old.lock" "$dir/old.lock" d 1.1
with_agents "$dir/agents-young.lock" "$dir/old.lock" e 0.9
check "an agents input over 1 day old in a lock holding one more input passes silently" 0 "" "$dir/old.lock" "$dir/agents-old.lock"
check "an agents input under 1 day old fails" 1 "input nixpkgs-agents in $dir/agents-young.lock was last modified under 1 day ago" "$dir/agents-young.lock"

# With no argument the script reads the locks of the repository it sits in, the toolchain one too.
root=$dir/root
mkdir -p "$root/dev" "$root/server" "$root/toolchain"
cp "$repo/dev/check-flake-age.sh" "$root/dev/"
cp "$dir/old.lock" "$root/server/flake.lock"
cp "$dir/old-other.lock" "$root/toolchain/flake.lock"
code=0
output=$("$root/dev/check-flake-age.sh" 2>&1) || code=$?
if [ "$code" != 1 ] || [ "$output" != "toolchain/flake.lock pins other revisions than server/flake.lock" ]; then
  printf 'FAIL: with no argument the script checks both locks\n  got exit %s, output: %s\n' "$code" "$output" >&2
  failures=$((failures + 1))
fi

exit $((failures > 0))
