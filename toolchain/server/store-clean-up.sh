#!/bin/bash
# Cleans a server's Nix store: removes the versions older than 30 days of every profile drydock
# makes, then runs Nix's own collector, which deletes what nothing uses. Runs as root, from
# drydock-store-clean-up.timer; toolchain.sh installs both.
#
#   store-clean-up.sh <a folder of its own> <Nix's profiles folder>
#
# The collector keeps what a process has open or in its environment. It doesn't see a path that is
# only among a process's arguments or in a unit file. A container needs one there: podman starts it
# with its own store path as the command to run when the container stops, and without that podman
# the container never restarts. So those get a root here until the collector is done.
set -euo pipefail

keep=$1/in-use
nix_profiles=$2
nix=$nix_profiles/default/bin
status=0
store_path='/nix/store/[0-9a-z]{32}-[0-9A-Za-z+._?=-]+'
rm -rf "$keep"
mkdir "$keep"
trap 'rm -rf "$keep"' EXIT

# Runs a fixed text as an account, given its home and the arguments: root follows no path an
# account controls.
as() { # account script argument...
  local account=$1 script=$2 home
  shift 2
  home=$(getent passwd "$account" | cut -d: -f6)
  runuser -u "$account" -- env HOME="$home" sh -c "$script" sh "$@"
}

# The current version always stays, and the one before it for 30 days from the switch.
# shellcheck disable=SC2016 # the account's sh expands these
expire='
  profiles=$HOME/.local/state/nix/profiles
  [ -d "$profiles" ] || profiles=$2/per-user/$(id -un)
  status=0
  for profile in home-manager profile; do
    [ -L "$profiles/$profile" ] || continue
    "$1/nix-env" -p "$profiles/$profile" --delete-generations 30d || status=1
  done
  exit $status'
for account in admin drydock; do
  as "$account" "$expire" "$nix" "$nix_profiles" || {
    status=1
    echo "removing old versions of $account failed"
  }
done
# The tools every app shares. A server with no app has none.
if [ -L "$nix_profiles/drydock-app" ]; then
  "$nix/nix-env" -p "$nix_profiles/drydock-app" --delete-generations 30d || {
    status=1
    echo "removing old versions of drydock-app failed"
  }
fi

# grep's 1 is no path at all; anything else that fails ends the run before the collector starts.
named() { grep -oE "$store_path" || [ $? = 1 ]; }
ps -eww -o args= | named >"$keep/paths"
# shellcheck disable=SC2016
units='
  units=$HOME/.config/systemd/user
  [ -d "$units" ] || exit 0
  grep -rhoE "$1" "$units" || [ $? = 1 ]'
accounts=$(getent passwd)
while IFS=: read -r account _; do
  case $account in
    admin | drydock | app-*) as "$account" "$units" "$store_path" </dev/null >>"$keep/paths" ;;
  esac
done <<<"$accounts"
sort -u "$keep/paths" >"$keep/sorted"
while read -r path; do
  # Realising a .drv would build it; a path the store doesn't have has nothing to keep.
  case $path in *.drv) continue ;; esac
  "$nix/nix-store" --check-validity "$path" 2>/dev/null || continue
  "$nix/nix-store" --realise "$path" --add-root "$keep/${path##*/}" >/dev/null
done <"$keep/sorted"

# The collector names every path it deletes: the journal takes the end, with what it freed or why
# it failed.
"$nix/nix-collect-garbage" >"$keep/output" 2>&1 || status=$?
tail -n 20 "$keep/output"
exit "$status"
