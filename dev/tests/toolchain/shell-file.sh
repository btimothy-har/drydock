#!/usr/bin/env bash
# Switches a home of its own to the toolchain with base, desk and development, and checks the
# file of a person's own shell lines, ~/.config/drydock/shell.sh: when a switch makes it, what a
# switch leaves alone, and that bash and zsh read it after everything the profiles set. It runs
# Home Manager's activation, which writes to the account's Nix profiles and may talk to its
# systemd, so it refuses to run outside CI. Needs Linux, nix, jq and the network.
set -euo pipefail

if [ "${CI:-}" != true ] || [ "$(uname -s)" != Linux ]; then
  echo "shell-file.sh runs only in CI, on Linux" >&2
  exit 1
fi

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
home=$dir/home
file=$home/.config/drydock/shell.sh
mkdir -p "$home"
cp -R "$repo/toolchain" "$dir/tree"
jq -c --arg user "$(id -un)" --arg home "$home" \
  '.user = $user | .home = $home | .profiles = ["desk", "development"]' \
  "$repo/toolchain/machine/values.json" >"$dir/tree/machine/values.json"
nix build --no-update-lock-file --out-link "$dir/generation" \
  "path:$dir/tree#homeConfigurations.\"toolchain@$(uname -m)-linux\".activationPackage"

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

# Nothing of the runner's own environment, so that only the home's files set the shell up.
in_home() {
  env -i HOME="$home" USER="$(id -un)" TERM=xterm-256color \
    PATH="$home/.nix-profile/bin:/nix/var/nix/profiles/default/bin:/usr/bin:/bin" "$@" </dev/null
}
switch() { in_home "$dir/generation/activate" >"$dir/switch" 2>&1 || fail "$1: the switch failed: $(cat "$dir/switch")"; }

# The four shells a person meets: each interactive, as a login shell and not.
shells=("zsh -i" "zsh -l -i" "bash -i" "bash -l -i")
# What `script` prints in one of them, marked so that a system's own greeting is left out.
says() { # shell script
  local words
  read -ra words <<<"$1"
  in_home "$home/.nix-profile/bin/${words[0]}" "${words[@]:1}" -c "$2" 2>"$dir/err" | sed -n 's/^says://p'
}

switch "a new home"
[ -f "$file" ] && [ ! -L "$file" ] || fail "a switch makes the file"
if [ ! -s "$file" ] || grep -qv '^#' "$file"; then
  fail "the new file holds only comments: $(cat "$file")"
fi
for rc in .zshrc .bashrc; do
  grep -v '^[[:space:]]*$' "$home/$rc" | tail -n 1 | grep -qF '.config/drydock/shell.sh' ||
    fail "$rc does not end with reading the file"
done

rm "$file"
for shell in "${shells[@]}"; do
  # shellcheck disable=SC2016 # the shell under test expands $?
  [ "$(says "$shell" 'echo "says:$?"')" = 0 ] || fail "$shell starts badly without the file: $(cat "$dir/err")"
  grep -qF shell.sh "$dir/err" && fail "$shell complains without the file: $(cat "$dir/err")"
  # The alias the lines below have to win over.
  # shellcheck disable=SC2016
  says "$shell" 'echo "says:$(alias cat)"' | grep -q . || fail "$shell has no alias of cat to win over"
done

own="$dir/own"
cat >"$own" <<'LINES'
alias cat='echo mine'
export BAT_PAGER=mine
export PATH="$HOME/mine:$PATH"
LINES
cp "$own" "$file"
switch "a file of the person's"
cmp -s "$own" "$file" || fail "a switch changed the person's file"
for shell in "${shells[@]}"; do
  # shellcheck disable=SC2016 # the shell under test expands these
  got=$(says "$shell" 'echo "says:$(alias cat)"; echo "says:$BAT_PAGER"; echo "says:${PATH%%:*}"')
  case $got in *"echo mine"*$'\n'mine$'\n'"$home/mine") ;; *) fail "$shell: the file's lines do not win: $got $(cat "$dir/err")" ;; esac
done
# Shells that run a command or a script do not read it.
for shell in zsh bash; do
  # shellcheck disable=SC2016
  [ "$(says "$shell" 'echo "says:${BAT_PAGER-unset}"')" != mine ] || fail "$shell -c reads the file"
done

rm "$file"
ln -s "$dir/nowhere/shell.sh" "$file"
switch "a dangling link"
[ "$(readlink "$file")" = "$dir/nowhere/shell.sh" ] || fail "a switch changed a dangling link"
[ ! -e "$dir/nowhere" ] || fail "a switch made something where a dangling link points"

rm "$file"
cp "$own" "$dir/elsewhere"
ln -s "$dir/elsewhere" "$file"
switch "a link to a file"
[ "$(readlink "$file")" = "$dir/elsewhere" ] || fail "a switch changed a link to a file"
cmp -s "$own" "$dir/elsewhere" || fail "a switch changed the file a link points to"

if [ "$failures" -ne 0 ]; then
  echo "shell file: $failures failed" >&2
  exit 1
fi
echo "shell file: all passed"
