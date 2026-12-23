#!/usr/bin/env bash
# Fails when a pin in the pins file (default server/pins.json) is younger than 5 days or has no
# valid release date. Takes the pins file, relative to this folder, which the script runs from.
# Needs jq; no network.
set -euo pipefail
cd "$(dirname "$0")"

pins=${1:-server/pins.json}
MIN_AGE_DAYS=5
status=0

# Run jq before the loops: a failure inside `< <(jq ...)` would not stop the script.
if ! jq -e 'all(.[]; (.released | type == "string") and (.released | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}$")))' "$pins" >/dev/null; then
  echo "a pin in $pins has no valid release date" >&2
  exit 1
fi

# The release day counts as ending at 23:59:59 UTC, so a pin is never aged up to a day too much.
ages=$(jq -r '.[] | [.name, .released, ((now - (.released + "T23:59:59Z" | fromdateiso8601)) / 86400 | floor)] | @tsv' "$pins")
while IFS=$'\t' read -r name released age; do
  if [ "$age" -lt "$MIN_AGE_DAYS" ]; then
    echo "pin $name was released $released, under $MIN_AGE_DAYS days ago" >&2
    status=1
  fi
done <<<"$ages"

exit "$status"
