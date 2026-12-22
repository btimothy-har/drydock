#!/usr/bin/env bash
# Evaluates the toolchain flake for each system with values.json files a machine could be given,
# and checks what each one sets or why it is refused. Needs nix, jq, git and the network for the
# locked inputs; builds nothing.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'chmod -R u+w "$dir"; rm -rf "$dir"' EXIT
cp -R "$repo/toolchain" "$dir/tree"

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

# Writes the default values with the fields given over them.
values() { # jq-object
  jq -c ". + $1" "$repo/toolchain/machine/values.json" >"$dir/tree/machine/values.json"
}
# Evaluates an attribute of a system's configuration, with --apply when one is given.
cfg() { # system attribute [apply]
  local out=(--raw)
  [ -z "${3:-}" ] || out=(--json --apply "$3")
  nix --extra-experimental-features 'nix-command flakes' eval --no-update-lock-file "${out[@]}" \
    "path:$dir/tree#homeConfigurations.\"toolchain@$1\".$2" 2>"$dir/err"
}
drv() { cfg "$1" activationPackage.drvPath; }
refused() { # name system message
  if drv "$2" >/dev/null; then
    fail "$1 evaluates on $2"
  elif ! grep -qF "$3" "$dir/err"; then
    fail "$1 on $2 is refused for another reason: $(tail -5 "$dir/err")"
  fi
}
packages() { cfg "$1" config.home.packages 'map (p: p.pname or p.name)'; }
# git's own reading of the config file the configuration writes.
git_config() { # system key
  cfg "$1" 'config.xdg.configFile."git/config".text' >"$dir/gitconfig"
  git config -f "$dir/gitconfig" --get "$2" || true
}
sshd() { # the sshd config text, and the agent's arguments with the config's store path as CONFIG
  # shellcheck disable=SC2016 # a Nix expression: Nix expands ${f.source}, not the shell
  cfg aarch64-darwin config 'c: let f = c.xdg.configFile."drydock/sshd_config"; in {
    text = f.text;
    args = map (a: if a == "${f.source}" then "CONFIG" else a) c.launchd.agents.drydock-sshd.config.ProgramArguments; }' |
    jq -r '.text, (.args | join(" "))'
}
mac_private='{"profiles":["base","private"],"private":{"address":"192.0.2.1"}}'

# The default, and the account it names.
values '{}'
for s in x86_64-linux aarch64-linux aarch64-darwin; do
  drv "$s" >/dev/null || fail "the default values evaluate on $s: $(tail -5 "$dir/err")"
done
values '{"user":"test1","home":"/home/test1"}'
for s in x86_64-linux aarch64-linux aarch64-darwin; do
  [ "$(cfg "$s" config.home.username)" = test1 ] || fail "the account is user on $s"
  [ "$(cfg "$s" config.home.homeDirectory)" = /home/test1 ] || fail "the home folder is home on $s"
done

# Every profile, on every system: it evaluates, and no activation entry fetches anything.
all='{"profiles":["base","identity","development","private"],
  "identity":{"name":"Test One","email":"test1@example.test","signing_key":"ssh-ed25519 AAAAexample"},
  "private":{"address":"192.0.2.1","port":2222,"forwards":[]}}'
values "$all"
for s in x86_64-linux aarch64-linux aarch64-darwin; do
  drv "$s" >/dev/null || fail "every profile evaluates on $s: $(tail -5 "$dir/err")"
  activation=$(cfg "$s" config.home.activation 'a: map (e: e.data) (builtins.attrValues a)') ||
    fail "the activation of every profile on $s evaluates"
  case $activation in *curl* | *wget*) fail "an activation entry on $s fetches: $activation" ;; esac
done

# The refusals, each with the sentence that says why.
while IFS='|' read -r name system json message; do
  values "$json"
  refused "$name" "$system" "$message"
done <<'EOF'
an unknown profile|x86_64-linux|{"profiles":["base","fancy"]}|unknown profile "fancy"
a package nixpkgs lacks|x86_64-linux|{"packages":["no-such-package-x"]}|package "no-such-package-x" is not in nixpkgs
an unfree package not on the list|x86_64-linux|{"packages":["vscode"]}|unfree license
identity without its values|x86_64-linux|{"profiles":["base","identity"]}|the profile identity needs a name and an email
identity without an email|x86_64-linux|{"profiles":["base","identity"],"identity":{"name":"Test One","email":"","signing_key":null}}|the profile identity needs a name and an email
a later values version|x86_64-linux|{"version":2}|values.json version 2: only 1 is known
private on 0.0.0.0|aarch64-darwin|{"profiles":["private"],"private":{"address":"0.0.0.0"}}|private.address must be one specific IP address
private on ::|aarch64-darwin|{"profiles":["private"],"private":{"address":"::"}}|private.address must be one specific IP address
private on 0|aarch64-darwin|{"profiles":["private"],"private":{"address":"0"}}|private.address must be one specific IP address
private on no address|aarch64-darwin|{"profiles":["private"],"private":{"address":""}}|private.address must be one specific IP address
private on *|aarch64-darwin|{"profiles":["private"],"private":{"address":"*"}}|private.address must be one specific IP address
private on a host name|aarch64-darwin|{"profiles":["private"],"private":{"address":"mac.example.com"}}|private.address must be one specific IP address
a forward to any|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","forwards":["any"]}}|private.forwards entries must be host:port or host:*
a forward to a * host|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","forwards":["*:22"]}}|private.forwards entries must be host:port or host:*
a forward with a space|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","forwards":["host :22"]}}|private.forwards entries must be host:port or host:*
EOF

# Packages: a named one is added, and base comes with any list of profiles.
values '{"profiles":["development"],"packages":["hello"]}'
case " $(packages x86_64-linux | jq -r 'join(" ")') " in
  *" hello "*" git "* | *" git "*" hello "*) ;;
  *) fail "a named package and base's git are in the packages" ;;
esac

# identity: a Mac signs with the key, Linux only names the author.
values "$all"
[ "$(git_config aarch64-darwin user.name),$(git_config aarch64-darwin user.email)" = "Test One,test1@example.test" ] ||
  fail "the Mac's git names the author"
[ "$(git_config aarch64-darwin user.signingkey)" = "ssh-ed25519 AAAAexample" ] || fail "the Mac signs with the key"
[ "$(git_config aarch64-darwin gpg.format),$(git_config aarch64-darwin commit.gpgsign)" = "ssh,true" ] ||
  fail "the Mac signs every commit with ssh"
case $(git_config aarch64-darwin gpg.ssh.program) in
  */1Password.app/Contents/MacOS/op-ssh-sign) ;;
  *) fail "the Mac signs through 1Password" ;;
esac
[ "$(cfg aarch64-darwin 'config.xdg.configFile."git/allowed_signers".text')" = 'test1@example.test namespaces="git" ssh-ed25519 AAAAexample' ] ||
  fail "the allowed signers name the email and the key"
[ "$(git_config x86_64-linux user.name),$(git_config x86_64-linux user.email)" = "Test One,test1@example.test" ] ||
  fail "Linux's git names the author"
[ -z "$(git_config x86_64-linux user.signingkey)$(git_config x86_64-linux commit.gpgsign)" ] ||
  fail "Linux has no signing key and signs no commit"

# private: the Mac's sshd, with its defaults and with forwards.
values "$mac_private"
config=$(sshd) || fail "private on the Mac evaluates: $(tail -5 "$dir/err")"
for line in "ListenAddress 192.0.2.1" "Port 2222" "PasswordAuthentication no" "AllowAgentForwarding no" \
  "AllowTcpForwarding no" "/usr/sbin/sshd -D -e -f CONFIG"; do
  grep -qxF "$line" <<<"$config" || fail "the Mac's sshd has '$line': $config"
done
grep -q '^HostKey /nix/store' <<<"$config" && fail "the host key is outside the store"
values '{"profiles":["base","private"],"private":{"address":"192.0.2.1","forwards":["127.0.0.1:8080","127.0.0.1:*"]}}'
config=$(sshd) || fail "private with forwards evaluates: $(tail -5 "$dir/err")"
grep -qxF "AllowTcpForwarding local" <<<"$config" || fail "forwards allow local forwarding: $config"
grep -qxF "PermitOpen 127.0.0.1:8080 127.0.0.1:*" <<<"$config" || fail "forwards are the only places open: $config"

# private adds nothing on Linux, set or not.
values '{}'
base=$(drv x86_64-linux) || fail "the default evaluates"
for json in '{"profiles":["base","private"]}' '{"profiles":["base","private"],"private":{"address":"192.0.2.1"}}'; do
  values "$json"
  [ "$(drv x86_64-linux)" = "$base" ] || fail "private adds nothing on Linux with $json"
done

exit $((failures > 0))
