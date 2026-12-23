#!/usr/bin/env bash
# Fails when an input of a flake lock (by default server/flake.lock and, when it exists,
# toolchain/flake.lock) was last modified under 3 days ago, or when two locks pin different
# revisions. A GitHub input's last-modified time is its commit's, so this is a floor: the updater
# is what holds a revision back until its channel has kept it for 3 days. Prints nothing when all
# is well. Needs jq; no network.
set -euo pipefail
cd "$(dirname "$0")/.."

locks=("$@")
if [ ${#locks[@]} -eq 0 ]; then
  locks=(server/flake.lock)
  [ ! -f toolchain/flake.lock ] || locks+=(toolchain/flake.lock)
fi
status=0

for lock in "${locks[@]}"; do
  young=$(jq -r '.nodes | to_entries[] | select(.value.locked.type == "github" and (now - .value.locked.lastModified) < 3 * 86400) | .key' "$lock")
  for input in $young; do
    echo "input $input in $lock was last modified under 3 days ago" >&2
    status=1
  done
  if [ "$lock" != "${locks[0]}" ] &&
    [ "$(jq -S '.nodes | map_values(.locked)' "$lock")" != "$(jq -S '.nodes | map_values(.locked)' "${locks[0]}")" ]; then
    echo "$lock pins other revisions than ${locks[0]}" >&2
    status=1
  fi
done

exit "$status"
