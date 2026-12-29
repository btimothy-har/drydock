# shellcheck shell=bash
# What the tests of dev/update-tailscale-pin.sh and dev/check-tailscale-update.sh share: a scratch
# root holding copies of the real pins, vendor.rs and the scripts, and stand-ins for gh and curl.
# Sourced with $repo and $dir set. Every version is counted from the one the real pins have.
# The test that sources it sets those two and reads what is set here.
# shellcheck disable=SC2034,SC2154

# gh answers a release from release-<tag>.json, and 404 when there is none; a gh-error file makes
# every answer a failure that is no 404.
cat >"$dir/gh" <<'STANDIN'
#!/usr/bin/env bash
here=$(dirname "$0")
[ ! -f "$here/gh-error" ] || { echo "gh: Bad Gateway (HTTP 502)" >&2; exit 1; }
case $2 in
repos/tailscale/tailscale/releases/tags/*)
  cat "$here/release-${2##*/}.json" 2>/dev/null || { echo "gh: Not Found (HTTP 404)" >&2; exit 1; } ;;
*) exit 1 ;;
esac
STANDIN
# curl answers the apt index of the one codename and CPU the URL names, from apt-<codename>-<cpu>.
cat >"$dir/curl" <<'STANDIN'
#!/usr/bin/env bash
url=${@: -1}
[[ $url =~ ^https://pkgs\.tailscale\.com/stable/ubuntu/dists/([a-z]+)/main/binary-([a-z0-9]+)/Packages$ ]] || exit 1
cat "$(dirname "$0")/apt-${BASH_REMATCH[1]}-${BASH_REMATCH[2]}" 2>/dev/null || exit 22
STANDIN
chmod +x "$dir/gh" "$dir/curl"

pinned=$(jq -r '.[] | select(.name == "tailscale_package") | .version' "$repo/recipe/server/pins.json")
IFS=. read -r major minor patch <<<"$pinned"
older=$major.$((minor - 2)).$patch
newer=$major.$minor.$((patch + 1))
# Higher as a number than $newer, and lower as text.
newest=$major.$minor.$((patch + 10))

day_ago() { jq -nr --argjson d "$1" 'now - $d * 86400 | floor | strftime("%Y-%m-%d")'; }
url_of() { echo "https://github.com/tailscale/tailscale/releases/tag/v$1"; }
# release <version> <days ago> [<prerelease>] [<draft>]
release() {
  jq -n --arg tag "v$1" --arg at "$(day_ago "$2")T04:29:00Z" --argjson pre "${3:-false}" --argjson draft "${4:-false}" \
    '{tag_name: $tag, published_at: $at, prerelease: $pre, draft: $draft}' >"$dir/release-v$1.json"
}
# apt <cpu> <version...>: the index for one CPU, with another package beside it.
apt() {
  local cpu=$1 version
  shift
  {
    printf 'Package: tailscale-relay\nVersion: 99.0.0\n\n'
    for version in "$@"; do printf 'Package: tailscale\nArchitecture: %s\nVersion: %s\n\n' "$cpu" "$version"; done
  } >"$dir/apt-resolute-$cpu"
}
apt_both() {
  apt amd64 "$@"
  apt arm64 "$@"
}

# A fresh root, committed, and an apt that has the older and the pinned version.
setup() {
  rm -rf "$dir/root" "$dir"/release-v*.json "$dir"/apt-* "$dir/gh-error"
  mkdir -p "$dir/root/dev" "$dir/root/recipe/server" "$dir/root/crates/drydock/src"
  cp "$repo/dev/tailscale-pin-lib.sh" "$repo/dev/update-tailscale-pin.sh" "$repo/dev/check-tailscale-update.sh" "$dir/root/dev/"
  cp "$repo/recipe/server/pins.json" "$dir/root/recipe/server/"
  cp "$repo/crates/drydock/src/vendor.rs" "$dir/root/crates/drydock/src/"
  git -C "$dir/root" init -q
  git -C "$dir/root" add .
  git -C "$dir/root" -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false commit -q -m base
  apt_both "$older" "$pinned"
}
run() { (cd "$dir/root" && GH="$dir/gh" CURL="$dir/curl" "dev/$1" 2>&1); }

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}
