# shellcheck shell=bash
# What dev/update-tailscale-pin.sh and dev/check-tailscale-update.sh share. Source it from the
# repository's root. GH and CURL replace gh and curl (the tests use that).

gh=${GH:-gh}
curl=${CURL:-curl}
pins=recipe/server/pins.json
version_format='^[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}$'
# As recipe/check-pins.sh has it.
min_age_days=5

fail() {
  echo "$*" >&2
  exit 1
}

# pinned <field> [<file>]: of the one pin of the Tailscale package.
pinned() {
  jq -er --arg field "$1" '[.[] | select(.name == "tailscale_package")] | select(length == 1) | .[0][$field] | strings' "${2:-$pins}" ||
    fail "${2:-$pins} has no one tailscale_package with a $1"
}

# newer <version> <than>
newer() { jq -ne --arg a "$1" --arg b "$2" 'def n: split(".") | map(tonumber); ($a | n) > ($b | n)' >/dev/null; }

# The codename of the Ubuntu release drydock makes servers with, which Tailscale's repository is
# filed under.
ubuntu_codename() {
  local os release
  os=$(sed -n 's/^pub const VULTR_OS: &str = "\(.*\)";$/\1/p' crates/drydock/src/vendor.rs)
  release=$(sed -n 's/^Ubuntu \([0-9][0-9]\.[0-9][0-9]\) .*/\1/p' <<<"$os")
  case $release in
    26.04) echo resolute ;;
    *) fail "VULTR_OS in crates/drydock/src/vendor.rs is \"$os\": no codename of that Ubuntu release is known here (dev/tailscale-pin-lib.sh)" ;;
  esac
}

# apt_versions <codename> <amd64|arm64>: the versions of the package a server of that CPU can install.
apt_versions() {
  local url index versions
  url=https://pkgs.tailscale.com/stable/ubuntu/dists/$1/main/binary-$2/Packages
  index=$("$curl" -fsSL --retry 3 "$url") || fail "could not read Tailscale's apt index at $url"
  versions=$(awk -v RS= -F '\n' '{
      name = version = ""
      for (i = 1; i <= NF; i++) {
        if ($i ~ /^Package: /) name = substr($i, 10)
        if ($i ~ /^Version: /) version = substr($i, 10)
      }
      if (name == "tailscale") print version
    }' <<<"$index" | { grep -E "$version_format" || true; })
  [ -n "$versions" ] || fail "Tailscale's apt index at $url lists no tailscale version"
  echo "$versions"
}

# release_of <version>: prints "<day it was published> <stable|unstable>" from the GitHub release.
# Returns 4 when GitHub has no such release, and 1 for any other answer that cannot be used.
release_of() {
  local out
  if ! out=$("$gh" api "repos/tailscale/tailscale/releases/tags/v$1" 2>&1); then
    case $out in
      *"HTTP 404"*) return 4 ;;
      *) fail "GitHub could not say what release v$1 of Tailscale is: $out" ;;
    esac
  fi
  jq -er --arg tag "v$1" 'select(.tag_name == $tag and (.draft | type) == "boolean" and (.prerelease | type) == "boolean"
      and (.published_at | type == "string" and test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))
      and (.published_at | . == (fromdateiso8601 | todateiso8601)))
    | .published_at[0:10] + " " + (if .draft or .prerelease then "unstable" else "stable" end)' <<<"$out" ||
    fail "GitHub's answer for release v$1 of Tailscale names no such release with its date"
}

# old_enough <day>: the release day counts as ending at 23:59:59 UTC, as in recipe/check-pins.sh.
old_enough() {
  jq -ne --arg day "$1" --argjson days "$min_age_days" '($day + "T23:59:59Z" | fromdateiso8601) + $days * 86400 <= now' >/dev/null
}

source_of() { echo "https://github.com/tailscale/tailscale/releases/tag/v$1"; }
