#!/usr/bin/env bash
# Moves the pinned Nix inputs to the newest revisions that are at least 5 days old, and writes
# server/flake.lock and, when it exists, toolchain/flake.lock to those same revisions. nixpkgs is
# taken by when the nixpkgs-unstable branch (the channel) reached a revision, Home Manager by commit
# date. An answer from GitHub that is missing, malformed or not old enough stops the script before
# any lock is written. Needs jq, gh and nix; GH and NIX replace those commands (the tests use that).
set -euo pipefail
cd "$(dirname "$0")/.."

gh=${GH:-gh}
nix=${NIX:-nix}
cutoff=$(jq -nr 'now - 5 * 86400 | floor | strftime("%Y-%m-%dT%H:%M:%SZ")')

fail() {
  echo "$*" >&2
  exit 1
}

# Pushes of the channel branch, newest first: the one before the cutoff is the newest revision the
# channel held for 5 days. Dates are zero-padded UTC, so they compare as text.
nixpkgs_rev=$("$gh" api 'repos/NixOS/nixpkgs/activity?ref=refs/heads/nixpkgs-unstable&activity_type=push&per_page=100' |
  jq -er --arg cutoff "$cutoff" \
    '[.[] | select((.timestamp | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")) and .timestamp <= $cutoff)] | sort_by(.timestamp) | last | .after') ||
  fail "no push of nixpkgs-unstable at least 5 days old"

# The date is checked as well as asked for: an answer that ignores `until` must not pass.
home_manager_rev=$("$gh" api "repos/nix-community/home-manager/commits?sha=master&until=$cutoff&per_page=1" |
  jq -er --arg cutoff "$cutoff" '.[0] | select(.commit.committer.date <= $cutoff) | .sha') ||
  fail "no Home Manager commit at least 5 days old"

for rev in "$nixpkgs_rev" "$home_manager_rev"; do
  [[ $rev =~ ^[0-9a-f]{40}$ ]] || fail "not a revision: $rev"
done

prefetch() { # owner/repo rev
  local locked
  locked=$("$nix" flake prefetch "github:$1/$2" --json | jq -ec --arg rev "$2" '.locked | select(.rev == $rev)') ||
    fail "nix did not lock $1 at $2"
  echo "$locked"
}
nixpkgs=$(prefetch NixOS/nixpkgs "$nixpkgs_rev")
home_manager=$(prefetch nix-community/home-manager "$home_manager_rev")

# Every lock is built beside its file first, so a failure leaves none of them changed.
locks=()
for lock in server/flake.lock toolchain/flake.lock; do
  [ -f "$lock" ] && locks+=("$lock")
done
for lock in "${locks[@]}"; do
  jq --argjson nixpkgs "$nixpkgs" --argjson home_manager "$home_manager" '
    reduce ({nixpkgs: $nixpkgs, "home-manager": $home_manager} | to_entries[]) as $input (.;
      if .nodes[$input.key] then .nodes[$input.key].locked += $input.value else error("no \($input.key) input") end)' \
    "$lock" >"$lock.new" || {
    rm -f "${locks[@]/%/.new}"
    fail "cannot update $lock"
  }
done
for lock in "${locks[@]}"; do
  mv "$lock.new" "$lock"
done
