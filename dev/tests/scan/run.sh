#!/usr/bin/env bash
# Runs dev/scan over scratch repositories: each kind of hit is found and named, what is
# allowed is let through, and commit authors, committers and messages are read.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

failures=0
verdict() { # description, whether it held (0 = yes)
  if [ "$2" = 0 ]; then echo "ok   $1"; else echo "FAIL $1"; failures=$((failures + 1)); fi
}

# What the scan looks for is built from pieces, so this file is clean for the scan itself.
old=$(printf 'ne%s' st) Old=$(printf 'Ne%s' st) OLD=$(printf 'NE%s' ST)
home=$(printf '/Us%s/someone' ers)
email=$(printf 'someone@%s.org' mail)
address=$(printf '10.1.2.%s' 3)
tailnet=$(printf 'my-net.ts.%s' net)
ticket=$(printf 'ticket #%s' 123)

fresh() { # name, then the lines of the one file
  local dir=$work/$1
  shift
  mkdir -p "$dir/dev"
  cp "$repo/dev/scan" "$dir/dev/scan"
  printf '# allowed hits\n' >"$dir/dev/scan-allow"
  printf '%s\n' "$@" >"$dir/file.txt"
  git -C "$dir" init -q
  git -C "$dir" add -A
  tree=$dir
}
# Runs the scan, leaving its output in $work/out and its exit status in $status.
scan_in() {
  status=0
  (cd "$tree" && dev/scan "$@" >"$work/out" 2>&1) || status=$?
}
commit_in() { # a message, then the environment of the commit
  local message=$1
  shift
  env "$@" git -C "$tree" -c user.name=t -c commit.gpgsign=false commit -q --allow-empty -m "$message"
}
quiet() { [ ! -s "$work/out" ]; }
status_is() { if [ "$status" = "$1" ]; then echo 0; else echo 1; fi; }
names() { grep -q -- ": $1: " "$work/out"; }

# description, rule, the line the file holds
hits=(
  "the old name|old-name|the $old is here"
  "the old name capitalised|old-name|the $Old is here"
  "the old name in capitals with an underscore|old-name|${OLD}_OP is set"
  "the old name joined by an underscore|old-name|${old}_core::x"
  "the old name joined in CamelCase|old-name|use ${Old}Store"
  "a home path|home-path|see $home/x"
  "an email|email|write to $email"
  "a private key header|key|$(printf -- '-----BEGIN OPENSSH PRIVATE %s-----' KEY)"
  "an age identity|key|$(printf 'AGE-SECRET-KEY-%s' 1QQQQ)"
  "a fine-grained token|key|$(printf 'github_%s' pat_11AAAA)"
  "a classic token|key|$(printf 'gh%s' p_0123456789012345678901)"
  "a 1Password service-account token|key|$(printf 'ops%s' _0123456789abcdefghijklmnop)"
  "a Tailscale key|key|$(printf 'tskey%s' -auth-0123456789)"
  "an address|address|host $address"
  "a tailnet name|tailnet|on $tailnet"
  "a ticket number|ticket|for $ticket"
)
for row in "${hits[@]}"; do
  IFS='|' read -r what rule line <<<"$row"
  fresh hit "$line"
  scan_in
  verdict "$what is found and named" "$([ "$status" = 1 ] && names "$rule"; echo $?)"
done

fresh fine "nested and nesting stay" "the owner is 62061780+x@users.noreply.github.com" \
  "docs use admin@srv.example.test and t@example.test and 192.0.2.7 and 127.0.0.1" \
  "and 0.0.0.0 and 198.51.100.1 and 203.0.113.1"
scan_in
verdict "words around the name, the noreply address, example.test and documentation addresses pass in silence" \
  "$([ "$status" = 0 ] && quiet; echo $?)"

fresh allowed "see $home/x"
printf 'home-path file.txt %s\n' "$home" >>"$tree/dev/scan-allow"
scan_in
verdict "a hit on the allow-list passes" "$([ "$status" = 0 ] && quiet; echo $?)"

fresh wildcard "see $home/x"
printf 'home-path * *\n' >>"$tree/dev/scan-allow"
scan_in
verdict "an allow-list line with * for the path and the text passes any hit of its rule" \
  "$([ "$status" = 0 ] && quiet; echo $?)"

fresh empty "see $home/x"
: >"$tree/dev/scan-allow"
scan_in
verdict "an empty allow-list lets no hit through" "$([ "$status" = 1 ] && names home-path; echo $?)"

fresh late "clean"
printf 'see %s/x\n' "$home" >"$tree/late.txt"
scan_in
verdict "a file that is not added yet is read" "$([ "$status" = 1 ] && names home-path; echo $?)"

fresh authors "clean"
commit_in first GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
commit_in second GIT_AUTHOR_EMAIL="$email" GIT_COMMITTER_EMAIL=t@example.test
scan_in HEAD~1
verdict "a commit author's email is found" "$([ "$status" = 1 ] && names email; echo $?)"

fresh committers "clean"
commit_in first GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
commit_in second GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL="$email"
scan_in HEAD~1
verdict "a commit committer's email is found" "$([ "$status" = 1 ] && names email; echo $?)"

fresh github "clean"
commit_in first GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
commit_in merge GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=noreply@github.com
scan_in HEAD~1
verdict "a commit committed by GitHub's own address passes in silence" "$([ "$status" = 0 ] && quiet; echo $?)"

fresh messages "clean"
commit_in first GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
commit_in "moves the $old over" GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
scan_in HEAD~1
verdict "a commit message with the old name is found" "$([ "$status" = 1 ] && names old-name; echo $?)"

fresh removed "clean"
commit_in first GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
printf 'see %s/x\n' "$home" >"$tree/later.txt"
git -C "$tree" add later.txt
commit_in adds GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
git -C "$tree" rm -q later.txt
commit_in removes GIT_AUTHOR_EMAIL=t@example.test GIT_COMMITTER_EMAIL=t@example.test
scan_in HEAD~2
verdict "a value one commit adds and a later commit removes is found" "$([ "$status" = 1 ] && names home-path; echo $?)"

fresh base "clean"
scan_in no-such-base
verdict "a base that does not resolve fails the scan" "$(status_is 2)"

fresh broken "clean"
printf 'garbage\n' >"$tree/.git/HEAD"
scan_in
verdict "a repository git cannot read fails the scan, it is not clean" "$(status_is 2)"

exit "$failures"
