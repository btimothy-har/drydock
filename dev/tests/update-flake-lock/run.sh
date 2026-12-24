#!/usr/bin/env bash
# Runs dev/update-flake-lock.sh against stand-ins for gh and nix, on copies of the real server lock. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

# gh answers each endpoint from a file of the case; nix prints a prefetch file when the case has
# one for that revision or else that repository, else a fresh prefetch of the revision it is asked
# for, shaped as Nix 2.35 prints it: the hash at the top, none in the lock entry.
cat >"$dir/gh" <<'EOF'
#!/usr/bin/env bash
case $2 in
'repos/NixOS/nixpkgs/activity?ref=refs/heads/nixpkgs-unstable&activity_type=push&per_page=100') cat "$(dirname "$0")/nixpkgs.json" ;;
'repos/NixOS/nixpkgs/activity?ref=refs/heads/nixos-unstable-small&activity_type=push&per_page=100') cat "$(dirname "$0")/agents.json" ;;
'repos/nix-community/home-manager/commits?sha=master&until='*'&per_page=100') cat "$(dirname "$0")/home-manager.json" ;;
*) exit 1 ;;
esac
EOF
cat >"$dir/nix" <<'EOF'
#!/usr/bin/env bash
ref=${3#github:}
owner=${ref%%/*}
rest=${ref#*/}
name=${rest%%/*}
rev=${rest#*/}
if [ -f "$(dirname "$0")/prefetch-$rev.json" ]; then
  cat "$(dirname "$0")/prefetch-$rev.json"
elif [ -f "$(dirname "$0")/prefetch-$name.json" ]; then
  cat "$(dirname "$0")/prefetch-$name.json"
else
  jq -n --arg o "$owner" --arg n "$name" --arg r "$rev" \
    '{hash: ("sha256-new-" + $n), locked: {lastModified: 1790000000, owner: $o, repo: $n, rev: $r, type: "github"}}'
fi
EOF
chmod +x "$dir/gh" "$dir/nix"

days_ago() { jq -nr --argjson d "$1" 'now - $d * 86400 | floor | strftime("%Y-%m-%dT%H:%M:%SZ")'; }
rev() { printf '%040d' "$1"; }
push() { jq -n --arg t "$(days_ago "$1")" --arg a "$(rev "$2")" '{timestamp: $t, after: $a, activity_type: "push"}'; }
commit() { jq -n --arg d "$(days_ago "$1")" --arg s "$(rev "$2")" '{sha: $s, commit: {committer: {date: $d}}}'; }

# A new root with the real server lock, and the real toolchain lock when asked, and the usual
# answers: nixpkgs reached revision 1 just under 3 days ago, 2 just over, and 3 nine days ago, as
# GitHub lists them, newest first; Home Manager's commit 8 is just under 3 days old and 7 just
# over; nixos-unstable-small reached revision 4 just under 1 day ago, 5 just over and 6 five days
# ago.
setup() { # with-toolchain|server-only
  rm -rf "$dir/root" "$dir"/prefetch-*.json
  mkdir -p "$dir/root/dev" "$dir/root/server"
  cp "$repo/dev/update-flake-lock.sh" "$dir/root/dev/"
  cp "$repo/server/flake.lock" "$dir/root/server/"
  if [ "$1" = with-toolchain ]; then
    mkdir "$dir/root/toolchain"
    cp "$repo/toolchain/flake.lock" "$dir/root/toolchain/"
  fi
  jq -s . <(push 2.9 1) <(push 3.1 2) <(push 9 3) >"$dir/nixpkgs.json"
  jq -s . <(push 0.9 4) <(push 1.1 5) <(push 5 6) >"$dir/agents.json"
  jq -s . <(commit 2.9 8) <(commit 3.1 7) >"$dir/home-manager.json"
}
run() { (cd "$dir/root" && GH="$dir/gh" NIX="$dir/nix" dev/update-flake-lock.sh 2>&1); }
lock_state() { cat "$dir/root"/*/flake.lock; }
failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

setup with-toolchain
code=0
output=$(run) || code=$?
for lock in server toolchain; do
  got=$(jq -c '[.nodes.nixpkgs.locked.rev, .nodes.nixpkgs.locked.narHash, .nodes["home-manager"].locked.rev, .nodes["home-manager"].locked.narHash, .nodes.nixpkgs.original.ref]' "$dir/root/$lock/flake.lock")
  want="[\"$(rev 2)\",\"sha256-new-nixpkgs\",\"$(rev 7)\",\"sha256-new-home-manager\",\"nixpkgs-unstable\"]"
  if [ "$code" != 0 ] || [ -n "$output" ] || [ "$got" != "$want" ]; then
    fail "the $lock lock holds the newest revisions at least 3 days old: exit $code, output '$output', got $got"
  fi
done
got=$(jq -c '[.nodes["nixpkgs-agents"].locked.rev, .nodes["nixpkgs-agents"].locked.narHash, .nodes["nixpkgs-agents"].original.ref]' "$dir/root/toolchain/flake.lock")
[ "$got" = "[\"$(rev 5)\",\"sha256-new-nixpkgs\",\"nixos-unstable-small\"]" ] ||
  fail "the toolchain lock holds the newest agents revision at least 1 day old, got $got"
jq -e '.nodes | has("nixpkgs-agents") | not' "$dir/root/server/flake.lock" >/dev/null || fail "the server lock gets no agents input"
[ "$(ls "$dir/root/server")" = flake.lock ] || fail "no temporary file is left after an update"

setup server-only
run || fail "a missing toolchain lock is no error"
[ ! -e "$dir/root/toolchain" ] || fail "a missing toolchain lock is not made"

# The locks' own revisions come back as they are: the file is not reformatted.
setup with-toolchain
own=$repo/toolchain/flake.lock
for node in nixpkgs home-manager nixpkgs-agents; do
  jq --arg n "$node" '{hash: .nodes[$n].locked.narHash, locked: (.nodes[$n].locked | del(.narHash))}' "$own" >"$dir/prefetch-$(jq -r --arg n "$node" '.nodes[$n].locked.rev' "$own").json"
done
jq -s . <(jq -n --arg t "$(days_ago 6)" --arg a "$(jq -r .nodes.nixpkgs.locked.rev "$own")" '{timestamp: $t, after: $a}') >"$dir/nixpkgs.json"
jq -s . <(jq -n --arg t "$(days_ago 6)" --arg a "$(jq -r '.nodes["nixpkgs-agents"].locked.rev' "$own")" '{timestamp: $t, after: $a}') >"$dir/agents.json"
jq -s . <(jq -n --arg d "$(days_ago 6)" --arg s "$(jq -r '.nodes["home-manager"].locked.rev' "$own")" '{sha: $s, commit: {committer: {date: $d}}}') >"$dir/home-manager.json"
run || fail "the locks' own revisions are accepted"
for lock in server toolchain; do
  cmp -s "$repo/$lock/flake.lock" "$dir/root/$lock/flake.lock" || fail "the $lock lock at the answered revisions is rewritten byte for byte"
done

# Any answer that cannot be trusted stops the script and leaves every lock as it was, even when
# the other input's answer was good.
bad_case() { # description, then the file to break and its content
  local description=$1 file=$2 content=$3 code=0 before
  setup with-toolchain
  printf '%s\n' "$content" >"$dir/$file"
  before=$(lock_state)
  run >/dev/null || code=$?
  if [ "$code" = 0 ] || [ "$(lock_state)" != "$before" ] || [ "$(ls "$dir/root/server")" != flake.lock ]; then
    fail "$description: exit $code, locks changed or temporary files left"
  fi
}
bad_case "no push of the channel" nixpkgs.json '[]'
bad_case "a channel answer that is not JSON" nixpkgs.json 'rate limited'
bad_case "only pushes under 3 days old" nixpkgs.json "[{\"timestamp\":\"$(days_ago 2.9)\",\"after\":\"$(rev 1)\"}]"
bad_case "no push of the agents' channel" agents.json '[]'
bad_case "only pushes of the agents' channel under 1 day old" agents.json "[{\"timestamp\":\"$(days_ago 0.9)\",\"after\":\"$(rev 4)\"}]"
bad_case "a push with a malformed date" nixpkgs.json "[{\"timestamp\":\"0\",\"after\":\"$(rev 1)\"}]"
bad_case "no Home Manager commit" home-manager.json '[]'
bad_case "only Home Manager commits under 3 days old" home-manager.json "[{\"sha\":\"$(rev 7)\",\"commit\":{\"committer\":{\"date\":\"$(days_ago 2.9)\"}}}]"
bad_case "a Home Manager commit with no date" home-manager.json "[{\"sha\":\"$(rev 7)\",\"commit\":{}}]"
bad_case "a Home Manager commit with a malformed date" home-manager.json "[{\"sha\":\"$(rev 7)\",\"commit\":{\"committer\":{\"date\":\"0\"}}}]"
bad_case "a prefetch of another revision" prefetch-home-manager.json "{\"hash\":\"sha256-x\",\"locked\":{\"rev\":\"$(rev 9)\"}}"
bad_case "a prefetch with no hash" prefetch-home-manager.json "{\"locked\":{\"rev\":\"$(rev 7)\",\"narHash\":\"sha256-x\"}}"
for input in nixpkgs home-manager nixpkgs-agents; do
  bad_case "a toolchain lock with no $input input" root/toolchain/flake.lock "$(jq --arg i "$input" 'del(.nodes[$i])' "$repo/toolchain/flake.lock")"
done

exit $((failures > 0))
