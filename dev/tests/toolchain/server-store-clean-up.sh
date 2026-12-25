#!/usr/bin/env bash
# Runs toolchain/server/store-clean-up.sh with stand-ins for ps, getent, runuser and Nix. No real
# store is touched.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
nix=$dir/profiles/default/bin
mkdir -p "$dir/bin" "$nix" "$dir/state" "$dir/home/app-alpha" "$dir/home/person"
for account in admin drydock; do
  mkdir -p "$dir/home/$account/.local/state/nix/profiles"
  ln -s none "$dir/home/$account/.local/state/nix/profiles/home-manager"
  ln -s none "$dir/home/$account/.local/state/nix/profiles/profile"
done
ln -s none "$dir/profiles/drydock-app"

# ps prints the file processes. runuser runs its command, naming the account to it. nix-store knows
# the paths in valid and links a root like the real one. nix-env writes who ran it and its
# arguments to expired; the collector its arguments and the roots it finds to collected.
# FAKE_<STEP> sets the exit status of a step; FAKE_EXPIRE names the account whose removal fails.
cat >"$dir/bin/ps" <<'EOF'
#!/bin/sh
cat "${0%/*}/../processes"
exit "${FAKE_PS:-0}"
EOF
cat >"$dir/bin/getent" <<'EOF'
#!/bin/sh
d=${0%/*}/../home
for a in admin drydock app-alpha person; do
  [ -n "${2:-}" ] && [ "$2" != "$a" ] || echo "$a:x:1:1::$d/$a:/bin/sh"
done
EOF
cat >"$dir/bin/runuser" <<'EOF'
#!/bin/sh
[ "$1 $3" = "-u --" ] || exit 9
FAKE_AS=$2
export FAKE_AS
shift 3
exec "$@"
EOF
cat >"$nix/nix-env" <<'EOF'
#!/bin/sh
d=${0%/*}/../../..
echo "${FAKE_AS:-root} ${2##*/} $3 $4" >>"$d/expired"
[ "${FAKE_EXPIRE:-}" != "${FAKE_AS:-root}" ]
EOF
cat >"$nix/nix-store" <<'EOF'
#!/bin/sh
d=${0%/*}/../../..
case $1 in
  --check-validity) grep -qxF "$2" "$d/valid" ;;
  --realise) [ "$3" = --add-root ] || exit 9; ln -s "$2" "$4"; exit "${FAKE_ROOT:-0}" ;;
  *) exit 9 ;;
esac
EOF
cat >"$nix/nix-collect-garbage" <<'EOF'
#!/bin/sh
d=${0%/*}/../../..
{ echo "arguments: $*"; find "$d/state/in-use" -type l -exec readlink {} \; | sort; } >"$d/collected"
echo "100 store paths deleted"
exit "${FAKE_COLLECT:-0}"
EOF
chmod +x "$dir"/bin/* "$nix"/*

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}
run() { # name=value...
  rm -f "$dir/collected" "$dir/expired"
  status=0
  output=$(env "$@" PATH="$dir/bin:$PATH" bash "$repo/toolchain/server/store-clean-up.sh" \
    "$dir/state" "$dir/profiles" 2>&1) || status=$?
  [ ! -e "$dir/state/in-use" ] || fail "a run leaves its roots behind"
}

hash=0123456789abcdfghijklmnpqrsvwxyz
podman=/nix/store/$hash-podman-6.0
unit=/nix/store/$hash-unit-tool
others=/nix/store/$hash-of-a-person
recipe=/nix/store/$hash-tool.drv
gone=/nix/store/$hash-gone
printf '%s\n' "$podman" "$unit" "$others" "$recipe" >"$dir/valid"
echo "conmon --exit-command $podman/bin/podman --exit-command-arg $recipe $gone/bin/x" >"$dir/processes"
for account in app-alpha person; do mkdir -p "$dir/home/$account/.config/systemd/user/a.service.d"; done
echo "ExecStart=$unit/bin/run" >"$dir/home/app-alpha/.config/systemd/user/a.service.d/b.conf"
echo "ExecStart=$others/bin/run" >"$dir/home/person/.config/systemd/user/a.service"

# Each account removes its own old versions, root only the shared ones. The collector gets no option,
# which could remove versions, and a root for each path a process or an app's unit names.
run
[ "$status" = 0 ] || fail "a run succeeds: $status $output"
[ "$(cat "$dir/expired")" = "admin home-manager --delete-generations 30d
admin profile --delete-generations 30d
drydock home-manager --delete-generations 30d
drydock profile --delete-generations 30d
root drydock-app --delete-generations 30d" ] || fail "versions over 30 days old go: $(cat "$dir/expired")"
[ "$(cat "$dir/collected")" = "$(printf '%s\n' "arguments: " "$podman" "$unit")" ] ||
  fail "a root for each path in use: $(cat "$dir/collected")"
[ "$output" = "100 store paths deleted" ] || fail "the log says what was freed: $output"

# A removal that fails is told, and the rest still runs.
for account in admin root; do
  run "FAKE_EXPIRE=$account"
  [ "$status" = 1 ] || fail "a failed removal for $account fails the run: $status"
  [ -e "$dir/collected" ] || fail "the collector runs after a failed removal for $account"
  case $output in
    *"removing old versions of "*" failed"*) ;;
    *) fail "a failed removal for $account is told: $output" ;;
  esac
done
run FAKE_COLLECT=3
[ "$status" = 3 ] || fail "a failed collector fails the run: $status"

# Nothing is collected when what is in use can't be told or kept.
for step in FAKE_PS FAKE_ROOT; do
  run "$step=2"
  [ "$status" != 0 ] || fail "a run with $step fails"
  [ ! -e "$dir/collected" ] || fail "a run with $step collects nothing"
done

# A server with no app, where nothing names a path.
rm "$dir/profiles/drydock-app"
rm -r "$dir/home/app-alpha/.config"
echo "sshd: admin" >"$dir/processes"
run
[ "$status" = 0 ] || fail "a server with no app is cleaned: $status $output"
[ "$(cat "$dir/collected")" = "arguments: " ] || fail "nothing in use needs no root: $(cat "$dir/collected")"

exit $((failures > 0))
