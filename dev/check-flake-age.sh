#!/usr/bin/env bash
# Fails when an input of a flake lock (by default server/flake.lock and, when it exists,
# toolchain/flake.lock) was last modified under 3 days ago (1 day for nixpkgs-agents, the agents'
# faster channel), or when two locks pin different revisions of an input both hold. A GitHub
# input's last-modified time is its commit's, so this is a floor: the updater is what holds a
# revision back until its channel has kept it that long. Prints nothing when all is well. Needs
# jq; no network.
set -euo pipefail
cd "$(dirname "$0")/.."

locks=("$@")
if [ ${#locks[@]} -eq 0 ]; then
  locks=(server/flake.lock)
  [ ! -f toolchain/flake.lock ] || locks+=(toolchain/flake.lock)
fi
status=0

# What pins each input of $1 that $2 holds too.
shared() {
  jq -S --slurpfile other "$2" '.nodes | with_entries(select(.key as $k | $other[0].nodes | has($k))) | map_values(.locked)' "$1"
}

for lock in "${locks[@]}"; do
  young=$(jq -r --arg lock "$lock" '.nodes | to_entries[]
    | (if .key == "nixpkgs-agents" then [1, "1 day"] else [3, "3 days"] end) as [$days, $hold]
    | select(.value.locked.type == "github" and (now - .value.locked.lastModified) < $days * 86400)
    | "input \(.key) in \($lock) was last modified under \($hold) ago"' "$lock")
  if [ -n "$young" ]; then
    echo "$young" >&2
    status=1
  fi
  if [ "$lock" != "${locks[0]}" ] && [ "$(shared "$lock" "${locks[0]}")" != "$(shared "${locks[0]}" "$lock")" ]; then
    echo "$lock pins other revisions than ${locks[0]}" >&2
    status=1
  fi
done

exit "$status"
