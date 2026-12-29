#!/usr/bin/env bash
# Runs dev/update-tailscale-pin.sh against stand-ins for gh and curl, on a copy of the real pins.
# No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
# shellcheck source=dev/tests/tailscale-pin-rig.sh
source "$repo/dev/tests/tailscale-pin-rig.sh"

# The pins with the Tailscale package moved to <version>, released <days> ago.
moved() {
  jq --arg v "$1" --arg r "$(day_ago "$2")" --arg s "$(url_of "$1")" \
    'map(if .name == "tailscale_package" then .version = $v | .released = $r | .source = $s else . end)' \
    "$repo/recipe/server/pins.json"
}
# check <description> <exit code> <text the output holds> [<version moved to> <days ago>]
check() {
  local code=0 output want
  output=$(run update-tailscale-pin.sh) || code=$?
  if [ $# -gt 3 ]; then want=$(moved "$4" "$5"); else want=$(cat "$repo/recipe/server/pins.json"); fi
  [ "$code" = "$2" ] && [[ $output == *"$3"* ]] || fail "$1: want exit $2 with '$3', got exit $code: $output"
  [ "$(cat "$dir/root/recipe/server/pins.json")" = "$want" ] || fail "$1: pins.json is not as it should be: $(cat "$dir/root/recipe/server/pins.json")"
  [ ! -e "$dir/root/recipe/server/pins.json.new" ] || fail "$1: a temporary file is left"
}

setup
apt_both "$pinned" "$newer"
release "$newer" 6
check "a newer version is taken" 0 "moved Tailscale from $pinned to $newer" "$newer" 6

setup
apt_both "$pinned" "$newest" "$newer"
release "$newer" 20
release "$newest" 6
check "the newest is taken, by number and not by text" 0 "to $newest" "$newest" 6

setup
check "nothing new" 0 "there is no newer version to take"

setup
apt_both "$pinned" "$newer"
release "$newer" 5
check "a version released 5 days ago is too young until that day has ended" 0 "not taken yet"

setup
apt_both "$pinned" "$newer" "$newest"
release "$newer" 8
release "$newest" 2
check "one that is too young gives way to an older one that is not" 0 "to $newer" "$newer" 8

for cpu in amd64 arm64; do
  setup
  apt_both "$pinned"
  apt "$cpu" "$pinned" "$newer"
  release "$newer" 8
  check "a version apt has for $cpu only is not taken" 0 "there is no newer version to take"
done

setup
release "$newer" 8
check "a release that is not in apt is not taken" 0 "there is no newer version to take"

for kind in "true false" "false true"; do
  setup
  apt_both "$pinned" "$newer"
  # shellcheck disable=SC2086 # Two words on purpose.
  release "$newer" 8 $kind
  check "a prerelease or a draft is not taken (prerelease, draft: $kind)" 0 "is a draft or a prerelease"
done

setup
apt_both "$older" "$pinned"
release "$older" 30
check "an older version is never taken" 0 "there is no newer version to take"

setup
apt_both "$pinned" "$newer"
check "a version apt has and GitHub has no release of fails" 1 \
  "Tailscale stays at $pinned: Tailscale's apt repository has $newer, but GitHub has no release v$newer"

setup
apt_both "$pinned" "$newer" "$newest"
release "$newer" 8
check "it fails with an older version there to take, too" 1 "GitHub has no release v$newest"

setup
apt_both "$pinned" "$newer"
touch "$dir/gh-error"
check "an answer from GitHub that is no 404 fails" 1 "GitHub could not say"

# answer <published_at>: a release of $newer that is well formed but for it.
answer() { jq -nc --arg tag "v$newer" --arg at "$1" '{tag_name: $tag, draft: false, prerelease: false, published_at: $at}'; }
for answer in 'not json' '{}' "$(answer 0)" "$(answer 2026-13-45T00:00:00Z)" "$(answer 2026-02-30T00:00:00Z)"; do
  setup
  apt_both "$pinned" "$newer"
  echo "$answer" >"$dir/release-v$newer.json"
  check "a release answer that cannot be used fails: $answer" 1 "names no such release with its date"
done

setup
rm "$dir/apt-resolute-arm64"
check "an apt index that cannot be read fails" 1 "could not read Tailscale's apt index"

setup
echo "<html>" >"$dir/apt-resolute-amd64"
check "an apt index with no version fails" 1 "lists no tailscale version"

setup
apt arm64 "$older"
check "apt no longer having the pinned version fails" 1 "no longer has the pinned $pinned"

setup
sed 's/Ubuntu [0-9.]* LTS/Ubuntu 30.04 LTS/' "$repo/crates/drydock/src/vendor.rs" >"$dir/root/crates/drydock/src/vendor.rs"
check "an Ubuntu release with no known codename fails" 1 "no codename of that Ubuntu release is known"

exit $((failures > 0))
