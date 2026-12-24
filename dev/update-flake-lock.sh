#!/usr/bin/env bash
# Moves the pinned Nix inputs to the newest revisions that are at least 3 days old, and writes
# server/flake.lock and, when it exists, toolchain/flake.lock to those same revisions. nixpkgs is
# taken by when the nixpkgs-unstable branch (the channel) reached a revision, Home Manager by commit
# date. nixpkgs-agents, the toolchain lock's own input, is taken by when nixos-unstable-small
# reached a revision at least 1 day old. An answer from GitHub that is missing, malformed or not old
# enough stops the script before any lock is written. Needs jq, gh and nix; GH and NIX replace those
# commands (the tests use that).
set -euo pipefail
cd "$(dirname "$0")/.."

gh=${GH:-gh}
nix=${NIX:-nix}
cutoff_of() { jq -nr --argjson days "$1" 'now - $days * 86400 | floor | strftime("%Y-%m-%dT%H:%M:%SZ")'; }
cutoff=$(cutoff_of 3)

fail() {
  echo "$*" >&2
  exit 1
}

# Dates are zero-padded UTC, so a well-formed one compares as text; a missing or odd one is no date.
iso='^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$'

# Pushes of a channel branch: the newest one before the cutoff is the newest revision the channel
# held that long.
channel_rev() { # branch, cutoff, how old
  "$gh" api "repos/NixOS/nixpkgs/activity?ref=refs/heads/$1&activity_type=push&per_page=100" |
    jq -er --arg cutoff "$2" --arg iso "$iso" \
      '[.[] | select((.timestamp | test($iso)) and .timestamp <= $cutoff)] | sort_by(.timestamp) | last | .after' ||
    fail "no push of $1 at least $3 old"
}
nixpkgs_rev=$(channel_rev nixpkgs-unstable "$cutoff" "3 days")
agents_rev=$(channel_rev nixos-unstable-small "$(cutoff_of 1)" "1 day")

# The date is checked as well as asked for: an answer that ignores `until` must not pass.
home_manager_rev=$("$gh" api "repos/nix-community/home-manager/commits?sha=master&until=$cutoff&per_page=100" |
  jq -er --arg cutoff "$cutoff" --arg iso "$iso" \
    '[.[] | select((.commit.committer.date | test($iso)) and .commit.committer.date <= $cutoff)] | sort_by(.commit.committer.date) | last | .sha') ||
  fail "no Home Manager commit at least 3 days old"

# A revision that is not a full hash is never locked: nix reports the full one, which differs. The
# narHash comes from the top-level hash, since Nix 2.35 leaves it out of the lock entry it prints.
prefetch() { # owner/repo rev
  "$nix" flake prefetch "github:$1/$2" --json |
    jq -ec --arg rev "$2" 'select(.locked.rev == $rev and (.hash | type == "string")) | .locked + {narHash: .hash}' ||
    fail "nix did not lock $1 at $2 with a hash"
}
nixpkgs=$(prefetch NixOS/nixpkgs "$nixpkgs_rev")
home_manager=$(prefetch nix-community/home-manager "$home_manager_rev")
agents=$(prefetch NixOS/nixpkgs "$agents_rev")

# Every lock is built beside its file first, so a failure leaves none of them changed.
locks=()
for lock in server/flake.lock toolchain/flake.lock; do
  [ -f "$lock" ] && locks+=("$lock")
done
for lock in "${locks[@]}"; do
  pins=$(jq -n --argjson nixpkgs "$nixpkgs" --argjson home_manager "$home_manager" '{nixpkgs: $nixpkgs, "home-manager": $home_manager}')
  if [ "$lock" = toolchain/flake.lock ]; then
    pins=$(jq --argjson agents "$agents" '. + {"nixpkgs-agents": $agents}' <<<"$pins")
  fi
  jq --argjson pins "$pins" '
    reduce ($pins | to_entries[]) as $input (.;
      if .nodes[$input.key] then .nodes[$input.key].locked += $input.value else error("no \($input.key) input") end)' \
    "$lock" >"$lock.new" || {
    rm -f "${locks[@]/%/.new}"
    fail "cannot update $lock"
  }
done
for lock in "${locks[@]}"; do
  mv "$lock.new" "$lock"
done
