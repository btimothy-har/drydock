#!/usr/bin/env bash
# Fails when a pin in the pins file (default server/pins.json) is younger than 5 days, has no valid
# release date, when a provider version in versions.tf differs from its pin, or when versions.tf and
# the pins file list different providers. Takes the pins file and the versions file (default
# server/versions.tf), so that another root is checked with its own; both are relative to this
# folder, which the script runs from. Needs jq; no network.
set -euo pipefail
cd "$(dirname "$0")"

pins=${1:-server/pins.json}
versions=${2:-server/versions.tf}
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

providers=$(jq -r '.[] | select(.kind == "provider") | [.name, .version] | @tsv' "$pins")
while IFS=$'\t' read -r name version; do
  declared=$(grep -A1 -E "source *= *\"[^\"]*/$name\"" "$versions" || true)
  if ! grep -Eq "version += \"$version\"" <<<"$declared"; then
    echo "$versions does not pin provider $name to $version" >&2
    status=1
  fi
done <<<"$providers"

# Every provider versions.tf uses must have a pin, and the reverse.
declared=$(grep -oE 'source *= *"[^"]+"' "$versions" | sed -E 's|.*/||; s|"||' | sort)
pinned=$(jq -r '.[] | select(.kind == "provider") | .name' "$pins" | sort)
if [ "$declared" != "$pinned" ]; then
  echo "the providers in $versions and in $pins differ" >&2
  status=1
fi

exit "$status"
