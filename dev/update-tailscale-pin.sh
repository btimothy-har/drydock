#!/usr/bin/env bash
# Moves tailscale_package in recipe/server/pins.json to the newest stable version that is at least
# 5 days old and is in Tailscale's apt repository for the Ubuntu release drydock's servers run, for
# amd64 and arm64. The apt index says what a server can install, the GitHub release when it came
# out. It never moves to an older version. It fails, and leaves the file alone, when an answer
# cannot be used, or when nothing moves and apt has a newer version that GitHub has no release of.
# Needs jq, gh and curl; GH and CURL replace those two (the tests use that).
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=dev/tailscale-pin-lib.sh
source dev/tailscale-pin-lib.sh

current=$(pinned version)
[[ $current =~ $version_format ]] || fail "the pinned version $current is not three numbers"
codename=$(ubuntu_codename)
amd64=$(apt_versions "$codename" amd64)
arm64=$(apt_versions "$codename" arm64)
for versions in "$amd64" "$arm64"; do
  grep -qxF "$current" <<<"$versions" ||
    fail "Tailscale's apt repository for $codename no longer has the pinned $current for both amd64 and arm64"
done

# What both CPUs can install, newest first.
candidates=$(grep -xF -f <(echo "$arm64") <<<"$amd64" |
  jq -R . | jq -rs 'unique_by(split(".") | map(tonumber)) | reverse | .[]')

unknown=
while read -r version; do
  newer "$version" "$current" || break
  code=0
  release=$(release_of "$version") || code=$?
  if [ "$code" = 4 ]; then
    unknown="Tailscale's apt repository has $version, but GitHub has no release v$version"
    echo "$unknown" >&2
    continue
  fi
  [ "$code" = 0 ] || exit "$code"
  read -r day kind <<<"$release"
  if [ "$kind" != stable ]; then
    echo "$version is a draft or a prerelease: not taken"
  elif ! old_enough "$day"; then
    echo "$version was released $day, under $min_age_days days ago: not taken yet"
  else
    jq --arg version "$version" --arg released "$day" --arg source "$(source_of "$version")" \
      'map(if .name == "tailscale_package" then .version = $version | .released = $released | .source = $source else . end)' \
      "$pins" >"$pins.new"
    mv "$pins.new" "$pins"
    echo "moved Tailscale from $current to $version, released $day"
    exit 0
  fi
done <<<"$candidates"

[ -z "$unknown" ] || fail "Tailscale stays at $current: $unknown"
echo "Tailscale stays at $current: there is no newer version to take"
