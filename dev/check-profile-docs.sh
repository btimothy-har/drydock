#!/usr/bin/env bash
# Fails when a toolchain profile and its page in the manual don't name the same packages.
#
# The page of toolchain/profiles/<name>.nix is docs/toolchain/profiles/<name>.md. It names each
# package in backticks in the first cell of a table whose first column is headed "Package". Under
# a heading that says "Mac only" a table lists what only a Mac gets, under "server only" what only
# a server gets, and under any other heading what both get. A page with no profile, such as
# identity's, has no such table.
#
# Needs nix, jq, and the network for the flake's locked inputs. Builds nothing. The one argument
# is the repository to check, by default this one.
set -euo pipefail

dev=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "${1:-$dev/..}" && pwd)
pages=$repo/docs/toolchain/profiles
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
work=$(cd "$work" && pwd -P)

# private.nix needs an address on a Mac: a reserved one.
for tree in tree bare; do
  cp -R "$repo/toolchain" "$work/$tree"
  jq '.profiles = [] | .packages = [] | .private = {address: "192.0.2.1"}' \
    "$repo/toolchain/machine/values.json" >"$work/$tree/machine/values.json"
done
echo '{ ... }: { }' >"$work/bare/profiles/base.nix"

nix --extra-experimental-features 'nix-command flakes' eval --impure --json \
  --expr "import $dev/profile-packages.nix { tree = \"$work/tree\"; bare = \"$work/bare\"; }" \
  >"$work/packages.json"

# The packages a page lists, one "<both|mac|server> <name>" a line.
listed() {
  awk '
    /^#/ { where = /Mac only/ ? "mac" : /server only/ ? "server" : "both"; table = 0; next }
    !/^\|/ { table = 0; next }
    {
      split($0, cell, "|")
      first = cell[2]
      gsub(/^[ \t]+|[ \t]+$/, "", first)
    }
    first == "Package" { table = 1; next }
    table && first !~ /^:?-+:?$/ {
      n = split(first, part, "`")
      if (n < 3) { print "unnamed " NR; next }
      for (i = 2; i <= n; i += 2) print (where == "" ? "both" : where), part[i]
    }
  ' "$1"
}

status=0
complain() {
  echo "$1" >&2
  status=1
}

while IFS= read -r system; do
  case $system in *-darwin) kind=mac machine='a Mac' ;; *) kind=server machine='a server' ;; esac
  while IFS= read -r profile; do
    page=$pages/$profile.md
    [ -f "$page" ] || continue
    jq -r --arg s "$system" --arg p "$profile" '.[$s][$p][]' "$work/packages.json" | sort -u >"$work/brought"
    listed "$page" | awk -v kind="$kind" '$1 == "both" || $1 == kind { print $2 }' | sort -u >"$work/named"
    while IFS= read -r name; do
      complain "docs/toolchain/profiles/$profile.md does not name \`$name\`, which the profile brings to $machine ($system)"
    done < <(comm -23 "$work/brought" "$work/named")
    while IFS= read -r name; do
      complain "docs/toolchain/profiles/$profile.md names \`$name\` for $machine, which the profile does not bring there ($system)"
    done < <(comm -13 "$work/brought" "$work/named")
  done < <(jq -r --arg s "$system" '.[$s] | keys[]' "$work/packages.json")
done < <(jq -r 'keys[]' "$work/packages.json")

for file in "$repo"/toolchain/profiles/*.nix; do
  profile=$(basename "$file" .nix)
  [ -f "$pages/$profile.md" ] || complain "toolchain/profiles/$profile.nix has no page docs/toolchain/profiles/$profile.md"
done
for page in "$pages"/*.md; do
  [ -f "$page" ] || continue
  profile=$(basename "$page" .md)
  rows=$(listed "$page")
  if grep -q '^unnamed ' <<<"$rows"; then
    complain "docs/toolchain/profiles/$profile.md has a row in a Package table with no name in backticks"
  fi
  if [ ! -f "$repo/toolchain/profiles/$profile.nix" ] && [ -n "$rows" ]; then
    complain "docs/toolchain/profiles/$profile.md lists packages, but there is no toolchain/profiles/$profile.nix"
  fi
done

exit "$status"
