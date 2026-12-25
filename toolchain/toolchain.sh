#!/bin/sh
# Switches the toolchain of the account running it to what this tree describes, then removes
# its generations older than 30 days and the store paths only they held. On a server it also sets
# up the weekly clean-up of the store, with sudo.
# Reads HOME, USER (Home Manager needs it), PATH (for the base system's tools) and, when set,
# XDG_STATE_HOME, which moves the folder of the account's Nix profiles, and NIX_STATE_DIR, which
# moves Nix's own. DRYDOCK_NIX, an absolute path, says where nix is, for a test.
set -eu

case "$(uname -sm)" in
  "Linux x86_64") system=x86_64-linux ;;
  "Linux aarch64") system=aarch64-linux ;;
  "Darwin arm64") system=aarch64-darwin ;;
  *) echo "toolchain.sh: no toolchain for $(uname -sm)" >&2; exit 1 ;;
esac

tree=$(cd "$(dirname "$0")" && pwd)
nix=${DRYDOCK_NIX:-/nix/var/nix/profiles/default/bin/nix}
nix_store=$(dirname "$nix")/nix-store
nix_profiles=${XDG_STATE_HOME:-$HOME/.local/state}/nix/profiles
# Where Home Manager looks next: the per-user folder of an older Nix setup.
[ -d "$nix_profiles" ] || nix_profiles=${NIX_STATE_DIR:-/nix/var/nix}/profiles/per-user/$USER
days=30
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Home Manager runs nix, nix-build and nix-env by name, and on a Mac whose Nix has flakes off.
PATH=$(dirname "$nix"):$PATH
NIX_CONFIG="extra-experimental-features = nix-command flakes"
export PATH NIX_CONFIG

nix() { "$nix" --extra-experimental-features 'nix-command flakes' "$@"; }
# The tree is read-only here and its lock is complete: a stale lock must fail, not be written.
hm() { nix run --no-update-lock-file "path:$tree#home-manager" -- "$@"; }

# The old generations other than the current one, and their closures, taken before the switch
# adds one and the expiry removes their links. A failed query only means less is removed.
: >"$work/held"
: >"$work/older"
if [ -d "$nix_profiles" ]; then
  current=$(readlink "$nix_profiles/home-manager" || true)
  find "$nix_profiles" -maxdepth 1 -name 'home-manager-*-link' -mmin +$((days * 1440)) | sort >"$work/old"
  while IFS= read -r link; do
    case ${link##*/} in "${current##*/}" | home-manager-*[!0-9]*-link) continue ;; esac
    echo "$link" >>"$work/older"
    "$nix_store" -qR "$link" >>"$work/held" || true
  done <"$work/old"
  # Home Manager expires a generation by its link's own time. The one current until this switch
  # may be the person's only way back, so it stays for 30 days from now. Like the queries, this
  # only keeps more: its failure never stops the switch.
  if [ -L "$nix_profiles/${current##*/}" ]; then
    touch -h "$nix_profiles/${current##*/}" ||
      echo "toolchain.sh: warning: the generation current until now may be removed in less than $days days" >&2
  fi
fi

hm switch --no-update-lock-file --flake "path:$tree#toolchain@$system" -b backup

# Names only what an old generation held and the store reported dead, in one call, without
# --ignore-liveness: Nix stops at a path that became live since, after deleting the ones before it.
# `set -e` does not hold inside a function called from `if`, hence the returns.
clean_up() {
  hm expire-generations "-$days days" || return 1
  # Home Manager skips a generation whose store path is gone, so its link would stay for good.
  while IFS= read -r link; do
    [ -e "$link" ] || [ ! -L "$link" ] || rm "$link" || return 1
  done <"$work/older"
  [ -s "$work/held" ] || return 0
  "$nix_store" --gc --print-dead >"$work/dead" || return 1
  sort -u "$work/held" >"$work/held.sorted" || return 1
  sort -u "$work/dead" >"$work/dead.sorted" || return 1
  comm -12 "$work/held.sorted" "$work/dead.sorted" >"$work/candidates" || return 1
  [ -s "$work/candidates" ] || return 0
  # Nix also refuses a dead path that a dead path left out of the call still refers to, such as
  # a build never switched to: what those refer to stays.
  xargs "$nix_store" -q --referrers-closure <"$work/candidates" >"$work/referrers" || return 1
  sort -u "$work/referrers" >"$work/referrers.sorted" || return 1
  comm -23 "$work/referrers.sorted" "$work/candidates" >"$work/blockers" || return 1
  : >"$work/kept"
  if [ -s "$work/blockers" ]; then
    xargs "$nix_store" -qR <"$work/blockers" >"$work/kept" || return 1
  fi
  sort -u "$work/kept" >"$work/kept.sorted" || return 1
  comm -23 "$work/candidates" "$work/kept.sorted" >"$work/remove" || return 1
  [ -s "$work/remove" ] || return 0
  nix store delete --stdin <"$work/remove" || return 1
}
# drydock shows only the warning lines: the last three lines the clean-up wrote to standard error
# go out as warnings, so the note says why.
if ! clean_up 2>"$work/clean-up.err"; then
  {
    echo "toolchain.sh: warning: removing old generations failed; the switch is done"
    tail -n 3 "$work/clean-up.err" | sed 's/^/toolchain.sh: warning: /'
  } >&2
fi

# A server cleans its whole store once a week, as root: what drydock's other accounts and the apps
# leave behind is not this account's to remove. A Mac's own job comes with base.nix.
case $system in *-linux)
  # shellcheck disable=SC2016 # root's sh expands these
  if ! sudo -n sh -c 'set -e
    umask 022
    install -d -m 0755 /usr/local/lib/drydock-store
    install -m 0644 "$1/store-clean-up.sh" /usr/local/lib/drydock-store/
    install -m 0644 "$1/drydock-store-clean-up.service" "$1/drydock-store-clean-up.timer" /etc/systemd/system/
    systemctl daemon-reload
    systemctl --quiet enable drydock-store-clean-up.timer
    systemctl restart drydock-store-clean-up.timer' sh "$tree/server" 2>"$work/server.err"; then
    {
      echo "toolchain.sh: warning: setting up the weekly clean-up of the Nix store failed; the switch is done"
      tail -n 3 "$work/server.err" | sed 's/^/toolchain.sh: warning: /'
    } >&2
  fi ;;
esac
