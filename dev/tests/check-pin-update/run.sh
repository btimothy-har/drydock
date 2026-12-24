#!/usr/bin/env bash
# Runs dev/check-pin-update.sh against stand-ins for gh and nix, in a scratch git repository holding
# copies of the real locks. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

# gh answers from the files of the case: the compare status of each repository, the releases, which
# tags carry a toolchain, and the tarball of a release.
cat >"$dir/gh" <<'EOF'
#!/usr/bin/env bash
here=$(dirname "$0")
r1=$(printf '%040d' 1)
r2=$(printf '%040d' 2)
r3=$(printf '%040d' 3)
case $2 in
repos/NixOS/nixpkgs/compare/nixpkgs-unstable...$r1) cat "$here/compare-nixpkgs" ;;
repos/NixOS/nixpkgs/compare/nixos-unstable-small...$r3) cat "$here/compare-nixpkgs-agents" ;;
repos/nix-community/home-manager/compare/master...$r2) cat "$here/compare-home-manager" ;;
repos/example/drydock/releases) jq -r "$4" "$here/releases.json" ;;
repos/example/drydock/contents/toolchain\?ref=*)
  if [ -f "$here/contents-error" ]; then echo "gh: Bad Gateway (HTTP 502)" >&2; exit 1; fi
  [ -f "$here/carries-${2##*=}" ] || { echo "gh: Not Found (HTTP 404)" >&2; exit 1; } ;;
repos/example/drydock/tarball/*) cat "$here/release.tgz" ;;
*) exit 1 ;;
esac
EOF
# nix prefetches a reference with the hash its hash-<owner>-<repo>-<rev> file holds, and fails when
# there is none.
# To evaluate, it fails when the case says so, and otherwise only accepts a tree whose lock is the
# one the case wants (want.lock).
cat >"$dir/nix" <<'EOF'
#!/usr/bin/env bash
here=$(dirname "$0")
if [ "$3 $4" = "flake prefetch" ]; then
  ref=${5#github:}
  [ -f "$here/hash-${ref//\//-}" ] || { echo "error: cannot fetch $5" >&2; exit 1; }
  jq -n --arg h "$(cat "$here/hash-${ref//\//-}")" '{hash: $h, locked: {}}'
  exit
fi
[ ! -f "$here/nix-fails" ] || { echo "error: attribute 'git' missing" >&2; exit 1; }
tree=${@: -1}
echo "$tree" >>"$here/evaluated"
tree=${tree#path:}
tree=${tree%%#*}
[ "$(jq -S . "$tree/flake.lock")" = "$(jq -S . "$here/want.lock")" ] || { echo "evaluated with another lock" >&2; exit 1; }
[ "$(jq -r '.profiles | join(" ")' "$tree/machine/values.json")" = "base desk" ] || { echo "wrong profiles" >&2; exit 1; }
EOF
chmod +x "$dir/gh" "$dir/nix"

new_rev() { printf '%040d' "$1"; }

# A repository whose real lock files are committed, then moved the way the updater moves them; the
# release answers as if its tag carries a toolchain with the profiles base and desk, locked as the
# server is, without the agents' input of the toolchain lock. Evaluating it wants the server's new
# lock: the new pins of the inputs the release holds.
setup() { # the lock the release carries (the server's if left out)
  rm -rf "$dir/root" "$dir"/carries-* "$dir"/hash-* "$dir/nix-fails" "$dir/release" "$dir/release.tgz"
  mkdir -p "$dir/root/dev" "$dir/root/server" "$dir/root/toolchain"
  cp "$repo/dev/check-pin-update.sh" "$dir/root/dev/"
  cp "$repo/server/flake.lock" "$dir/root/server/"
  cp "$repo/toolchain/flake.lock" "$dir/root/toolchain/"
  git -C "$dir/root" init -q
  git -C "$dir/root" add .
  git -C "$dir/root" -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false commit -q -m base
  for lock in server toolchain; do
    jq --arg a "$(new_rev 1)" --arg b "$(new_rev 2)" --arg c "$(new_rev 3)" '
      .nodes.nixpkgs.locked += {rev: $a, narHash: "sha256-new-a", lastModified: 1790000000}
      | .nodes["home-manager"].locked += {rev: $b, narHash: "sha256-new-b", lastModified: 1790000001}
      | if .nodes["nixpkgs-agents"] then .nodes["nixpkgs-agents"].locked += {rev: $c, narHash: "sha256-new-c", lastModified: 1790000002} else . end' \
      "$repo/$lock/flake.lock" >"$dir/root/$lock/flake.lock"
  done
  cp "$dir/root/server/flake.lock" "$dir/want.lock"
  echo sha256-new-a >"$dir/hash-NixOS-nixpkgs-$(new_rev 1)"
  echo sha256-new-b >"$dir/hash-nix-community-home-manager-$(new_rev 2)"
  echo sha256-new-c >"$dir/hash-NixOS-nixpkgs-$(new_rev 3)"
  mkdir -p "$dir/release/drydock-abc/toolchain/profiles" "$dir/release/drydock-abc/toolchain/machine"
  cp "${1:-$repo/server/flake.lock}" "$dir/release/drydock-abc/toolchain/flake.lock"
  touch "$dir/release/drydock-abc/toolchain/profiles/base.nix" "$dir/release/drydock-abc/toolchain/profiles/desk.nix"
  echo '{}' >"$dir/release/drydock-abc/toolchain/machine/values.json"
  tar -czf "$dir/release.tgz" -C "$dir/release" drydock-abc
  echo behind >"$dir/compare-nixpkgs"
  echo identical >"$dir/compare-home-manager"
  echo behind >"$dir/compare-nixpkgs-agents"
  echo '[{"tag_name":"v2.0.0","draft":true},{"tag_name":"v1.1.0","draft":false},{"tag_name":"v1.0.0","draft":false}]' >"$dir/releases.json"
  rm -f "$dir/evaluated" "$dir/contents-error"
  touch "$dir/carries-v2.0.0" "$dir/carries-v1.1.0" "$dir/carries-v1.0.0"
}

failures=0
check() { # description, expected exit code, text the output must contain (may be empty)
  local code=0 output
  output=$(cd "$dir/root" && GH="$dir/gh" NIX="$dir/nix" GH_REPO=example/drydock dev/check-pin-update.sh 2>&1) || code=$?
  if [ "$code" != "$2" ] || [[ $output != *"$3"* ]]; then
    printf 'FAIL: %s\n  want exit %s with %s\n  got  exit %s: %s\n' "$1" "$2" "$3" "$code" "$output" >&2
    failures=$((failures + 1))
  fi
}

setup
check "a move of the revisions on their branches, with the profiles evaluating, passes" 0 ""
systems=$(sed 's/.*toolchain@\([^"]*\)".*/\1/' "$dir/evaluated" | sort | tr '\n' ' ')
[ "$systems" = "aarch64-darwin aarch64-linux x86_64-linux " ] ||
  { echo "FAIL: the profiles are evaluated on every system, got: $systems" >&2; failures=$((failures + 1)); }

setup "$repo/toolchain/flake.lock"
cp "$dir/root/toolchain/flake.lock" "$dir/want.lock"
check "a release that carries the agents' input evaluates with all of the new toolchain lock" 0 ""

setup
git -C "$dir/root" checkout -q -- .
check "no change has nothing to check" 0 "no lock changed"

setup
echo x >"$dir/root/dev/other.sh"
check "a changed path that is not a lock fails" 1 "the update changes dev/other.sh, which is not one of the two locks"

setup
jq '.nodes.nixpkgs.original.ref = "other"' "$dir/root/server/flake.lock" >"$dir/lock" && mv "$dir/lock" "$dir/root/server/flake.lock"
check "a changed field of a lock beyond the three fails" 1 "the update changes server/flake.lock beyond the rev, narHash and lastModified of an input"

for status in ahead diverged; do
  setup
  echo "$status" >"$dir/compare-nixpkgs"
  check "a revision GitHub calls $status of its branch fails" 1 "is not on nixpkgs-unstable of NixOS/nixpkgs (GitHub says $status)"
done

setup
rm "$dir/compare-home-manager"
check "a revision GitHub cannot place fails" 1 "GitHub could not say whether"

# Nix 2.35 takes a wrong narHash without a word when the store already holds the path it names, so
# the check computes the hash of each rev and compares, in each lock, whether a release is
# evaluated or not. Only the toolchain lock is wrong here.
for carried in yes no; do
  setup
  [ "$carried" = yes ] || rm "$dir"/carries-*
  jq '.nodes["home-manager"].locked.narHash = "sha256-other"' "$dir/root/toolchain/flake.lock" >"$dir/lock" &&
    mv "$dir/lock" "$dir/root/toolchain/flake.lock"
  check "a narHash that is not the hash of its rev fails (release with a toolchain: $carried)" 1 \
    "the narHash of nix-community/home-manager at $(new_rev 2) in the lock is sha256-other, but nix computes sha256-new-b"
done

setup
rm "$dir/hash-NixOS-nixpkgs-$(new_rev 1)"
check "a revision nix cannot fetch fails" 1 "nix could not fetch NixOS/nixpkgs at $(new_rev 1)"

setup
touch "$dir/nix-fails"
check "profiles of the release that do not evaluate fail" 1 "the profiles of release v1.1.0 do not evaluate on x86_64-linux with the new pin"

setup
rm "$dir"/carries-*
check "no release with a toolchain is skipped with a line saying so" 0 "skipped: no release carries a toolchain yet"

setup
touch "$dir/contents-error"
check "an answer from GitHub that is no 404 does not skip the profiles" 1 "GitHub could not say whether release v1.1.0 carries a toolchain"

exit $((failures > 0))
