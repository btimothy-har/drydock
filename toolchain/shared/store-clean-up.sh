#!/bin/bash
# Deletes what nothing uses from a Mac's Nix store, and no generation of any profile: Nix's own
# collector with no option, so every version that can be switched back to stays whole.
# toolchain.sh alone removes generations. base.nix runs this once a week.
#
#   store-clean-up.sh <folder for its log> <folder nix is in>
#
# Nix keeps what a running build uses and what a process has open. On a Mac it can't see a path
# that is only in a process's environment, as an idle `nix develop` holds its tools, so those get
# a root here until the collector is done. macOS hides the environment of its own programs, such
# as /bin/zsh, from this too.
set -euo pipefail

dir=$1
nix=$2
keep=$dir/in-use
umask 077
mkdir -p "$dir"
# The log is the last run's alone.
exec >"$dir/clean-up.log" 2>&1
date
rm -rf "$keep"
mkdir "$keep"
trap 'rm -rf "$keep"' EXIT

# This run names its own store path, so no path at all is a fault too, and ends the run before
# anything is deleted. The environments hold secrets, so they never reach a file.
# shellcheck disable=SC2009 # pgrep can't print an environment
ps -xEww -o command= | grep -oE '/nix/store/[0-9a-z]{32}-[0-9A-Za-z+._?=-]+' | sort -u >"$keep/paths"
while read -r path; do
  # Realising a .drv would build it; a path the store doesn't have has nothing to keep.
  case $path in *.drv) continue ;; esac
  "$nix/nix-store" --check-validity "$path" 2>/dev/null || continue
  "$nix/nix-store" --realise "$path" --add-root "$keep/${path##*/}" >/dev/null
done <"$keep/paths"

# The collector names every path it deletes: the log takes the end, with what it freed or why it
# failed.
status=0
"$nix/nix-collect-garbage" >"$keep/output" 2>&1 || status=$?
tail -n 20 "$keep/output"
exit "$status"
