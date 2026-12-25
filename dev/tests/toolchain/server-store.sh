#!/usr/bin/env bash
# Makes this machine a server as far as the toolchain goes: accounts `admin` and `drydock` and an
# app's, a real switch of admin's toolchain, then old versions and unused entries. Then it runs the
# weekly clean-up as systemd does and looks at what is left. It makes accounts and units and deletes
# from the real store, so it runs as root on a CI machine only.
set -euo pipefail
trap 'echo "FAIL: line $LINENO: $BASH_COMMAND" >&2' ERR
if [ "${CI:-}" != true ] || [ "$(id -u)" != 0 ]; then
  echo "$0: runs as root on a CI machine only" >&2
  exit 2
fi

repo=$(cd "$(dirname "$0")/../../.." && pwd)
profiles=/nix/var/nix/profiles
nix=$profiles/default/bin
dir=$(mktemp -d)
chmod 755 "$dir"
fail() {
  echo "FAIL: $*" >&2
  exit 1
}

for account in admin drydock app-alpha; do
  # The machine may have a group of this name already.
  groupadd -f "$account"
  id "$account" >/dev/null 2>&1 || useradd -m -g "$account" -s /bin/bash "$account"
done
echo 'admin ALL=(ALL) NOPASSWD:ALL' >/etc/sudoers.d/90-admin
as() { # account command...
  local account=$1
  shift
  if [ "$account" = root ]; then
    "$@"
  else
    runuser -u "$account" -- env HOME="/home/$account" USER="$account" PATH="$nix:/usr/bin:/bin" "$@"
  fi
}
cd /

# The switch sets the timer up.
cp -R "$repo/toolchain" "$dir/tree"
echo '{"version":1,"user":"admin","home":"/home/admin","profiles":["base"],"packages":[],"private":null}' \
  >"$dir/tree/machine/values.json"
chown -R admin "$dir/tree"
as admin sh "$dir/tree/toolchain.sh" 2>"$dir/err" || fail "the switch: $(cat "$dir/err")"
if grep "toolchain.sh: warning" "$dir/err"; then fail "the switch warns"; fi
systemctl is-enabled --quiet drydock-store-clean-up.timer
systemctl is-active --quiet drydock-store-clean-up.timer
systemd-analyze verify /etc/systemd/system/drydock-store-clean-up.service \
  /etc/systemd/system/drydock-store-clean-up.timer
[ "$(stat -c '%U %a' /usr/local/lib/drydock-store/store-clean-up.sh)" = "root 644" ]

# A store entry with this name, that nothing uses yet.
entry() {
  mkdir -p "$dir/entries/$1/bin"
  echo "$1" >"$dir/entries/$1/bin/x"
  "$nix/nix" --extra-experimental-features nix-command store add --name "$1" "$dir/entries/$1"
}
# Three versions of a profile, made by its owner: 60 days old, the one before a switch 5 days ago,
# and the current one.
old=()
kept=()
versions() { # account profile
  local n=0 age path
  for age in 60 40 5; do
    n=$((n + 1))
    path=$(entry "$1-${2##*/}-$age")
    as "$1" "$nix/nix-env" -p "$2" --set "$path"
    touch -h -d "$age days ago" "$2-$n-link"
    if [ "$age" = 60 ]; then old+=("$path"); else kept+=("$path"); fi
  done
}
as drydock mkdir -p /home/drydock/.local/state/nix/profiles
versions drydock /home/drydock/.local/state/nix/profiles/home-manager
versions drydock /home/drydock/.local/state/nix/profiles/profile
versions root "$profiles/drydock-app"

unused=$(entry unused)
server=$(entry drydock-server)
ln -sfn "$server" /nix/var/nix/gcroots/drydock-server
argument=$(entry in-an-argument)
unit=$(entry in-a-unit)
as app-alpha bash -c 'sleep 600; :' "$argument/bin/x" &
as app-alpha mkdir -p /home/app-alpha/.config/systemd/user
# shellcheck disable=SC2016 # the app's sh expands these
as app-alpha sh -c 'echo "ExecStart=$1/bin/x" >"$HOME/.config/systemd/user/a.service"' sh "$unit"
sleep 1
# Nix alone would delete all three: else the test proves nothing about the script's own roots.
"$nix/nix-store" --gc --print-dead 2>/dev/null >"$dir/dead"
for path in "$argument" "$unit" "$unused"; do
  grep -qxF "$path" "$dir/dead" || fail "Nix already keeps $path"
done
kept+=("$server" "$argument" "$unit" "$(readlink -f /home/admin/.local/state/nix/profiles/home-manager)")

systemctl start drydock-store-clean-up.service ||
  fail "the clean-up: $(journalctl -u drydock-store-clean-up --no-pager)"
journalctl -u drydock-store-clean-up --no-pager | tail -5

for path in "${old[@]}" "$unused"; do [ ! -e "$path" ] || fail "still there: $path"; done
for path in "${kept[@]}"; do [ -e "$path" ] || fail "gone: $path"; done
as admin /home/admin/.nix-profile/bin/jq --version
[ ! -e /run/drydock-store-clean-up ]
[ "$(stat -c '%U %a' /run/drydock-stage.lock)" = "root 600" ]

# While a run of drydock's own holds the lock, the clean-up waits.
flock /run/drydock-stage.lock sleep 5 &
sleep 1
start=$(date +%s)
systemctl start drydock-store-clean-up.service
[ $(($(date +%s) - start)) -ge 3 ] || fail "the clean-up runs beside a run of drydock's"
echo "ok: the weekly clean-up of a server"
