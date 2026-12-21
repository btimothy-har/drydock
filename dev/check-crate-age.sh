#!/usr/bin/env bash
# Fails when a crates.io package in a Cargo.lock (by default those of the three crates) was created less
# than 5 days ago, is yanked, or cannot be looked up. Prints nothing when all is well. Needs jq and
# network access to crates.io's public API; CURL replaces the curl command (the tests use that).
set -euo pipefail
cd "$(dirname "$0")/.."

locks=("$@")
[ ${#locks[@]} -gt 0 ] || locks=(crates/drydock-core/Cargo.lock crates/drydock/Cargo.lock crates/drydock-server/Cargo.lock)
MIN_AGE_SECONDS=$((5 * 86400))
status=0

# Run awk before the loop: a failure inside `< <(awk ...)` would not stop the script.
# Packages without a registry source (the workspace itself, path or git ones) are not on crates.io.
# A crate in several locks is looked up once.
packages=$(awk '
  function flush() { if (source ~ /^registry\+/) print name, version }
  FNR == 1 { flush(); name = version = source = "" }
  /^\[\[package\]\]/ { flush(); name = version = source = ""; next }
  /^name = /    { split($0, parts, "\""); name = parts[2] }
  /^version = / { split($0, parts, "\""); version = parts[2] }
  /^source = /  { split($0, parts, "\""); source = parts[2] }
  END { flush() }
' "${locks[@]}" | sort -u)

while read -r name version; do
  [ -n "$name" ] || continue
  # created_at looks like 2025-01-14T12:11:34.386227+00:00; jq's date parser wants whole seconds and Z.
  if ! checked=$("${CURL:-curl}" -fsS -A 'drydock-crate-age-check' "https://crates.io/api/v1/crates/$name/$version" |
    jq -er '[(now - (.version.created_at | sub("\\.[0-9]+"; "") | sub("\\+00:00$"; "Z") | fromdateiso8601) | floor), (.version.yanked | tostring)] | @tsv'); then
    echo "crate $name $version could not be checked" >&2
    status=1
    continue
  fi
  IFS=$'\t' read -r age yanked <<<"$checked"
  if [ "$age" -lt "$MIN_AGE_SECONDS" ]; then
    echo "crate $name $version was created under 5 days ago" >&2
    status=1
  fi
  if [ "$yanked" = "true" ]; then
    echo "crate $name $version is yanked" >&2
    status=1
  fi
done <<<"$packages"

exit "$status"
