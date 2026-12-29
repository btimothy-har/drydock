#!/usr/bin/env bash
# Runs dev/check-tailscale-update.sh against stand-ins for gh and curl, in a scratch git repository
# holding a copy of the real pins. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
# shellcheck source=dev/tests/tailscale-pin-rig.sh
source "$repo/dev/tests/tailscale-pin-rig.sh"

pins=$dir/root/recipe/server/pins.json
edit() { jq "$@" "$pins" >"$dir/edited" && mv "$dir/edited" "$pins"; }
# Moves the pin to <version>, released <days> ago.
# shellcheck disable=SC2016 # $v, $r and $s are jq's.
move() {
  edit --arg v "$1" --arg r "$(day_ago "$2")" --arg s "$(url_of "$1")" \
    'map(if .name == "tailscale_package" then .version = $v | .released = $r | .source = $s else . end)'
}
# A move to the newer version that passes.
good() {
  setup
  apt_both "$pinned" "$newer"
  release "$newer" 6
  move "$newer" 6
}
check() { # description, exit code, text the output holds
  local code=0 output
  output=$(run check-tailscale-update.sh) || code=$?
  [ "$code" = "$2" ] && [[ $output == *"$3"* ]] || fail "$1: want exit $2 with '$3', got exit $code: $output"
}

good
check "the move of version, release date and source passes" 0 ""

setup
check "no change has nothing to check" 0 "no pin changed"

beyond="beyond the version, release date and source of tailscale_package"
good
edit 'map(if .name == "nix_installer" then .version = "0.0.1" else . end)'
check "a change to another pin fails" 1 "$beyond"
good
edit 'map(if .name == "tailscale_package" then .kind = "other" else . end)'
check "a change to another field of the pin fails" 1 "$beyond"
good
edit 'map(if .name == "tailscale_package" then .extra = "x" else . end)'
check "an added field fails" 1 "$beyond"
good
edit '. + [.[0]]'
check "a second tailscale_package fails" 1 "no one tailscale_package"
good
echo >>"$pins"
check "a change of the file's bytes alone fails" 1 "$beyond"

good
echo x >"$dir/root/dev/other.sh"
check "another changed file fails" 1 "the update changes dev/other.sh, which is not recipe/server/pins.json"

setup
release "$older" 30
move "$older" 30
check "an older version fails" 1 "the new version $older is not newer than $pinned"

setup
release "$pinned" 30
move "$pinned" 30
check "the same version with another date fails" 1 "is not newer than"

good
edit 'map(if .name == "tailscale_package" then .source = "https://example.test" else . end)'
check "another source fails" 1 "not its release"

good
move "$newer" 9
check "a date that is not the release's fails" 1 "but its release is of $(day_ago 6)"

for kind in "true false" "false true"; do
  good
  # shellcheck disable=SC2086 # Two words on purpose.
  release "$newer" 6 $kind
  check "a prerelease or a draft fails (prerelease, draft: $kind)" 1 "is a draft or a prerelease"
done

good
release "$newer" 5
move "$newer" 5
check "a release that is too young fails" 1 "under 5 days ago"

good
rm "$dir/release-v$newer.json"
check "a version with no release fails" 1 "GitHub has no release v$newer"

good
touch "$dir/gh-error"
check "an answer from GitHub that is no 404 fails" 1 "GitHub could not say"

for cpu in amd64 arm64; do
  good
  apt "$cpu" "$pinned"
  check "a version apt has not for $cpu fails" 1 "has no $newer for $cpu"
done

exit $((failures > 0))
