#!/bin/bash
# Cleans a Mac's Nix store: removes the versions of the account's toolchain older than 30 days,
# then runs Nix's own collector, which deletes what nothing uses. base.nix runs this once a week.
#
#   store-clean-up.sh <folder for its log> <folder nix is in>
#
# The collector keeps what a running build uses and what a process has open. On a Mac it can't see
# a path that is only in a process's environment, as an idle `nix develop` holds its tools, so
# those get a root here until the collector is done. macOS hides the environment of its own
# programs, such as /bin/zsh, from this too.
set -euo pipefail

dir=$1
nix=$2
days=30
status=0
keep=$dir/in-use
profiles=$HOME/.local/state/nix/profiles
# Where Home Manager looks next: the per-user folder of an older Nix setup.
[ -d "$profiles" ] || profiles=/nix/var/nix/profiles/per-user/$(id -un)
umask 077
mkdir -p "$dir"
# The log is the last run's alone.
exec >"$dir/clean-up.log" 2>&1
date
rm -rf "$keep"
mkdir "$keep"
trap 'rm -rf "$keep"' EXIT

# A switch makes a version of both profiles, and each holds nearly all the other's files. Nix keeps
# the current version, and the one before it for 30 days from the switch, as toolchain.sh does.
for profile in home-manager profile; do
  [ -L "$profiles/$profile" ] || continue
  "$nix/nix-env" -p "$profiles/$profile" --delete-generations "${days}d" || {
    status=1
    echo "removing old versions of $profile failed"
  }
done

# This run names its own store path, so no path at all is a fault too, and ends the run before
# the collector starts. The environments hold secrets, so they never reach a file.
# shellcheck disable=SC2009 # pgrep can't print an environment
ps -xEww -o command= | grep -oE '/nix/store/[0-9a-z]{32}-[0-9A-Za-z+._?=-]+' | sort -u >"$keep/paths"

# macOS lets nobody but the person change an app signed by a registered developer, and one such app
# would stop the collector partway, so these stay.
"$nix/nix-store" --gc --print-dead 2>/dev/null >"$keep/dead"
while read -r path; do
  case $path in *.drv) continue ;; esac
  [ -d "$path" ] || continue
  while read -r app; do
    signed=$(codesign -dv "$app" 2>&1) || continue
    case $signed in *TeamIdentifier=not\ set*) ;; *TeamIdentifier=*) echo "$path" >>"$keep/paths" ;; esac
  done < <(find "$path" -maxdepth 4 -name '*.app' -type d -prune)
done <"$keep/dead"

while read -r path; do
  # Realising a .drv would build it; a path the store doesn't have has nothing to keep.
  case $path in *.drv) continue ;; esac
  "$nix/nix-store" --check-validity "$path" 2>/dev/null || continue
  "$nix/nix-store" --realise "$path" --add-root "$keep/${path##*/}" >/dev/null
done < <(sort -u "$keep/paths")

# The collector names every path it deletes: the log takes the end, with what it freed or why it
# failed.
"$nix/nix-collect-garbage" >"$keep/output" 2>&1 || status=$?
tail -n 20 "$keep/output"
exit "$status"
