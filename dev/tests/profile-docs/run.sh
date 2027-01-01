#!/usr/bin/env bash
# Tests dev/check-profile-docs.sh against a toolchain of its own: the real flake and lock, with
# profiles and pages written here, so nothing follows what the real profiles hold. Needs nix, jq
# and the network for the locked inputs; builds nothing.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

# A repository with base, which brings jq everywhere and tree on a Mac, and its page.
fresh() {
  rm -rf "$dir/repo"
  mkdir -p "$dir/repo/docs/toolchain/profiles"
  cp -R "$repo/toolchain" "$dir/repo/toolchain"
  rm "$dir/repo/toolchain/profiles/"*.nix
  cat >"$dir/repo/toolchain/profiles/base.nix" <<'NIX'
{ lib, pkgs, isDarwin, ... }:
{
  home.packages = [ pkgs.jq ] ++ lib.optionals isDarwin [ pkgs.tree ];
}
NIX
  cat >"$dir/repo/docs/toolchain/profiles/base.md" <<'MD'
# base

## Tools

| Package | What it does |
|---|---|
| `jq` | reads JSON |

### On a Mac only

| Package | What it does |
|---|---|
| `tree` | shows folders |
MD
}

passes() { # name
  dev/check-profile-docs.sh "$dir/repo" >"$dir/out" 2>&1 || fail "$1: refused: $(cat "$dir/out")"
}
refused() { # name message
  if dev/check-profile-docs.sh "$dir/repo" >"$dir/out" 2>&1; then
    fail "$1: passed"
  elif ! grep -qF -- "$2" "$dir/out"; then
    fail "$1: said: $(cat "$dir/out")"
  fi
}
cd "$repo"
page=$dir/repo/docs/toolchain/profiles/base.md
nix=$dir/repo/toolchain/profiles/base.nix

fresh
passes "a page that names what its profile brings"

fresh
# shellcheck disable=SC2016 # the backticks are the message's
{
  sed 's/\[ pkgs.jq \]/[ pkgs.jq pkgs.hello ]/' "$nix" >"$nix.new" && mv "$nix.new" "$nix"
  refused "a package added to a profile" 'does not name `hello`'
}

fresh
# shellcheck disable=SC2016
{
  sed 's/\[ pkgs.jq \]/[ ]/' "$nix" >"$nix.new" && mv "$nix.new" "$nix"
  refused "a package taken out of a profile" 'names `jq` for a server, which the profile does not bring'
}

fresh
# shellcheck disable=SC2016
{
  sed 's/^### On a Mac only/### More/' "$page" >"$page.new" && mv "$page.new" "$page"
  refused "a Mac's package listed for both" 'names `tree` for a server'
}

fresh
# shellcheck disable=SC2016
{
  sed 's/^## Tools/## On a Mac only/' "$page" >"$page.new" && mv "$page.new" "$page"
  refused "a package of both listed for a Mac only" 'does not name `jq`, which the profile brings to a server'
}

fresh
# shellcheck disable=SC2016
sed 's/| `jq` |/| jq |/' "$page" >"$page.new" && mv "$page.new" "$page"
refused "a row without a name in backticks" 'no name in backticks'

fresh
echo '{ ... }: { }' >"$dir/repo/toolchain/profiles/more.nix"
refused "a profile without a page" 'toolchain/profiles/more.nix has no page'

fresh
cp "$page" "$dir/repo/docs/toolchain/profiles/gone.md"
refused "the page of a profile that is gone" 'there is no toolchain/profiles/gone.nix'

if [ "$failures" -ne 0 ]; then
  echo "profile docs: $failures failed" >&2
  exit 1
fi
echo "profile docs: all passed"
