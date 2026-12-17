#!/usr/bin/env bash
# Runs scripts/scan over scratch repositories: each kind of hit is found, what is allowed is
# let through, and commit authors and messages are read.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

failures=0
verdict() { # description, expected exit status, actual exit status
  if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1 (exit $3, wanted $2)"; failures=$((failures + 1)); fi
}

# What the scan looks for is built from pieces, so this file is clean for the scan itself.
old=$(printf 'ne%s' st)
home=$(printf '/Us%s/someone' ers)
email=$(printf 'someone@%s.org' mail)
key=$(printf -- '-----BEGIN OPENSSH PRIVATE %s-----' KEY)
address=$(printf '10.1.2.%s' 3)
tailnet=$(printf 'my-net.ts.%s' net)
ticket=$(printf 'ticket #%s' 123)

fresh() { # name, then the lines of the one file
  local dir=$work/$1
  shift
  mkdir -p "$dir/scripts"
  cp "$repo/scripts/scan" "$dir/scripts/scan"
  printf '# allowed hits\n' >"$dir/scripts/scan-allow"
  printf '%s\n' "$@" >"$dir/file.txt"
  git -C "$dir" init -q
  git -C "$dir" add -A
  tree=$dir
}
scan_in() { (cd "$tree" && scripts/scan "$@" >"$work/out" 2>&1); }

rows=(
  "the old name|the $old is here"
  "a home path|see $home/x"
  "an email|write to $email"
  "a private key header|$key"
  "an address|host $address"
  "a tailnet name|on $tailnet"
  "a ticket number|for $ticket"
)
for row in "${rows[@]}"; do
  fresh hit "${row#*|}"
  status=0
  scan_in || status=$?
  verdict "${row%%|*} is found" 1 "$status"
done

fresh fine "nested and nesting stay" "the owner is 62061780+x@users.noreply.github.com" \
  "docs use admin@srv.example.test and 192.0.2.7 and 127.0.0.1"
status=0
scan_in || status=$?
verdict "words around the name, the noreply address, example.test and documentation addresses pass" 0 "$status"

fresh allowed "see $home/x"
printf 'home-path file.txt %s\n' "$home" >>"$tree/scripts/scan-allow"
status=0
scan_in || status=$?
verdict "a hit on the allow-list passes" 0 "$status"

fresh commits "clean"
git -C "$tree" -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false commit -q -m "first"
git -C "$tree" -c user.name=t -c user.email="$email" -c commit.gpgsign=false commit -q --allow-empty -m "second"
status=0
scan_in HEAD~1 || status=$?
verdict "a commit author's email is found" 1 "$status"

fresh messages "clean"
git -C "$tree" -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false commit -q -m "first"
git -C "$tree" -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false commit -q --allow-empty -m "moves the $old over"
status=0
scan_in HEAD~1 || status=$?
verdict "a commit message with the old name is found" 1 "$status"

exit "$failures"
