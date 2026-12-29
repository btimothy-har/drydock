#!/usr/bin/env bash
# Checks the change dev/update-tailscale-pin.sh left in the working tree before it is proposed, and
# fails with a plain sentence unless the only change is to the version, release date and source of
# tailscale_package in recipe/server/pins.json, and the new version is newer than the old, is a
# stable release of at least 5 days ago with that date and source, and is in Tailscale's apt
# repository for amd64 and arm64.
# Needs git, jq, gh and curl; GH and CURL replace the last two (the tests use that).
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=dev/tailscale-pin-lib.sh
source dev/tailscale-pin-lib.sh

changed=$(git status --porcelain --untracked-files=all | cut -c4-)
if [ -z "$changed" ]; then
  echo "no pin changed, nothing to check"
  exit 0
fi
while IFS= read -r path; do
  [ "$path" = "$pins" ] || fail "the update changes $path, which is not $pins"
done <<<"$changed"

version=$(pinned version)
released=$(pinned released)
source=$(pinned source)
# Byte for byte: the committed file with these three fields set is the whole of the new one.
cmp -s "$pins" <(git show "HEAD:$pins" | jq --arg version "$version" --arg released "$released" --arg source "$source" \
  'map(if .name == "tailscale_package" then .version = $version | .released = $released | .source = $source else . end)') ||
  fail "the update changes $pins beyond the version, release date and source of tailscale_package"

old=$(pinned version <(git show "HEAD:$pins"))
[[ $version =~ $version_format ]] || fail "the new version $version is not three numbers"
newer "$version" "$old" || fail "the new version $version is not newer than $old"
[ "$source" = "$(source_of "$version")" ] || fail "the source of $version is $source, not its release"

code=0
release=$(release_of "$version") || code=$?
[ "$code" != 4 ] || fail "GitHub has no release v$version of Tailscale"
[ "$code" = 0 ] || exit "$code"
read -r day kind <<<"$release"
[ "$kind" = stable ] || fail "release v$version is a draft or a prerelease"
[ "$released" = "$day" ] || fail "the pin says $version was released $released, but its release is of $day"
old_enough "$day" || fail "$version was released $day, under $min_age_days days ago"

codename=$(ubuntu_codename)
for arch in amd64 arm64; do
  versions=$(apt_versions "$codename" "$arch")
  grep -qxF "$version" <<<"$versions" || fail "Tailscale's apt repository for $codename has no $version for $arch"
done
