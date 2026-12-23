#!/usr/bin/env bash
# Evaluates the toolchain flake for each system with values.json files a machine could be given,
# and checks what each one sets or why it is refused. Needs nix, jq, git and the network for the
# locked inputs; builds nothing.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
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
# Pure: an evaluation that may read the environment, given another one, gives the same result.
pure=$(drv aarch64-darwin)
cache=${XDG_CACHE_HOME:-$HOME/.cache}
impure=$(HOME="$dir/elsewhere" USER=other XDG_CONFIG_HOME="$dir/elsewhere" XDG_STATE_HOME="$dir/elsewhere" \
  XDG_CACHE_HOME="$cache" nix --extra-experimental-features 'nix-command flakes' eval \
  --impure --no-update-lock-file --raw "path:$dir/tree#homeConfigurations.\"toolchain@aarch64-darwin\".activationPackage.drvPath") ||
  fail "the default evaluates with --impure"
[ "$pure" = "$impure" ] || fail "the environment changes the configuration"
values '{"user":"test1","home":"/home/test1"}'
for s in x86_64-linux aarch64-linux aarch64-darwin; do
  [ "$(cfg "$s" config.home.username)" = test1 ] || fail "the account is user on $s"
  [ "$(cfg "$s" config.home.homeDirectory)" = /home/test1 ] || fail "the home folder is home on $s"
done

# Every profile, on every system: it evaluates, and no activation entry fetches anything.
all='{"profiles":["base","identity","development","desk","private","runtime","agents"],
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
private on ::0|aarch64-darwin|{"profiles":["private"],"private":{"address":"::0"}}|private.address must be one specific IP address
private on 0|aarch64-darwin|{"profiles":["private"],"private":{"address":"0"}}|private.address must be one specific IP address
private on no address|aarch64-darwin|{"profiles":["private"],"private":{"address":""}}|private.address must be one specific IP address
private on *|aarch64-darwin|{"profiles":["private"],"private":{"address":"*"}}|private.address must be one specific IP address
private on a host name|aarch64-darwin|{"profiles":["private"],"private":{"address":"mac.example.com"}}|private.address must be one specific IP address
a forward to any|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","forwards":["any"]}}|private.forwards entries must be host:port or host:*
a forward to a * host|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","forwards":["*:22"]}}|private.forwards entries must be host:port or host:*
a forward with a space|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","forwards":["host :22"]}}|private.forwards entries must be host:port or host:*
a port that is text|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","port":"2222\nListenAddress 0.0.0.0"}}|private.port must be a whole number from 1 to 65535
a port out of range|aarch64-darwin|{"profiles":["private"],"private":{"address":"192.0.2.1","port":65536}}|private.port must be a whole number from 1 to 65535
EOF

# Packages: a named one is added, and base comes with any list of profiles.
values '{"profiles":["development"],"packages":["hello"]}'
case " $(cfg x86_64-linux config.home.packages 'map (p: p.pname or p.name)' | jq -r 'join(" ")') " in
  *" hello "*" git "* | *" git "*" hello "*) ;;
  *) fail "a named package and base's git are in the packages" ;;
esac

# The tool lists: what a profile holds, and that runtime and development share their tools.
pkgs() { cfg "$1" config.home.packages 'map (p: p.pname or p.name)' | jq -r 'join(" ")'; }
has() { case " $1 " in *" $2 "*) return 0 ;; *) return 1 ;; esac; }
times() { tr ' ' '\n' <<<"$1" | grep -cxF "$2" || true; } # how often a name is listed
for s in x86_64-linux aarch64-linux aarch64-darwin; do
  values '{"profiles":["agents"]}'
  have=$(pkgs "$s") || fail "agents evaluates on $s: $(tail -5 "$dir/err")"
  for p in omp pi-coding-agent claude-code; do has "$have" "$p" || fail "agents holds $p on $s"; done
  values '{"profiles":["runtime"]}'
  have=$(pkgs "$s") || fail "runtime evaluates on $s: $(tail -5 "$dir/err")"
  for p in nodejs npm uvx pnpm bun uv podman podman-compose git-lfs; do has "$have" "$p" || fail "runtime holds $p on $s"; done
  has "$have" go && fail "runtime holds no go on $s"
  # The 5-day limits and the folders on PATH.
  [ "$(cfg "$s" config.home.sessionVariables.npm_config_min_release_age)" = 5 ] || fail "runtime limits npm to 5 days on $s"
  [ "$(cfg "$s" config.home.sessionVariables.pnpm_config_minimum_release_age)" = 7200 ] || fail "runtime limits pnpm to 5 days on $s"
  grep -qF 'minimumReleaseAge = "5d"' < <(cfg "$s" 'config.home.file.".bunfig.toml".text') || fail "runtime limits bun to 5 days on $s"
  grep -qF 'exclude-newer = "5 days"' < <(cfg "$s" 'config.xdg.configFile."uv/uv.toml".text') || fail "runtime limits uv pip to 5 days on $s"
  grep -qF '$HOME/.bun/bin' < <(cfg "$s" config.programs.bash.initExtra) || fail "runtime puts bun's folder on PATH on $s"
  # Both profiles on one machine take the shared tools once: a second copy would list them twice
  # and write the bun settings twice.
  values '{"profiles":["runtime","development"]}'
  have=$(pkgs "$s") || fail "runtime with development evaluates on $s: $(tail -5 "$dir/err")"
  for p in bun podman go cargo; do has "$have" "$p" || fail "runtime with development holds $p on $s"; done
  [ "$(times "$have" nodejs)" = 1 ] || fail "runtime with development lists node once on $s"
  [ "$(cfg "$s" 'config.home.file.".bunfig.toml".text' | grep -cF 'minimumReleaseAge')" = 1 ] || fail "runtime with development writes the bun settings once on $s"
  for p in lazygit postgresql ruff neovim tmux herdr-core pinentry_mac; do has "$have" "$p" && fail "runtime with development holds no $p on $s"; done
  values '{}'
  have=$(pkgs "$s") || fail "base evaluates on $s: $(tail -5 "$dir/err")"
  for p in wget ssh-copy-id; do has "$have" "$p" || fail "base holds $p on $s"; done
  for p in neovim tmux; do has "$have" "$p" && fail "base holds no $p on $s"; done
done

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
[ "$(git_config aarch64-darwin gpg.ssh.allowedSignersFile)" = /home/check/.config/git/allowed_signers ] ||
  fail "git reads the allowed signers"
[ "$(git_config x86_64-linux user.name),$(git_config x86_64-linux user.email)" = "Test One,test1@example.test" ] ||
  fail "Linux's git names the author"
[ -z "$(git_config x86_64-linux user.signingkey)$(git_config x86_64-linux commit.gpgsign)" ] ||
  fail "Linux has no signing key and signs no commit"
values '{"profiles":["base","identity"],"identity":{"name":"Test One","email":"test1@example.test","signing_key":null}}'
[ "$(git_config aarch64-darwin user.name),$(git_config aarch64-darwin user.email)" = "Test One,test1@example.test" ] ||
  fail "a Mac with no key names the author: $(tail -5 "$dir/err")"
[ -z "$(git_config aarch64-darwin user.signingkey)$(git_config aarch64-darwin commit.gpgsign)" ] ||
  fail "a Mac with no key signs no commit"

# private: the Mac's sshd, with its defaults and with forwards.
values "$mac_private"
config=$(sshd) || fail "private on the Mac evaluates: $(tail -5 "$dir/err")"
for line in "ListenAddress 192.0.2.1" "Port 2222" "HostKey /home/check/.local/state/drydock/sshd/ssh_host_ed25519_key" \
  "PasswordAuthentication no" "AllowAgentForwarding no" "AllowTcpForwarding no" "/usr/sbin/sshd -D -e -f CONFIG"; do
  grep -qxF "$line" <<<"$config" || fail "the Mac's sshd has '$line': $config"
done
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
