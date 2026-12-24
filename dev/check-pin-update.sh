#!/usr/bin/env bash
# Checks the change dev/update-flake-lock.sh left in the working tree before it is proposed, and
# fails with a plain sentence when one of these does not hold:
#   1. only server/flake.lock and toolchain/flake.lock changed, and in them only the rev, narHash
#      and lastModified of an input;
#   2. each new rev is on the branch its input follows (GitHub's compare API says behind or
#      identical), because a revision that exists only in a fork resolves just the same;
#   3. each narHash is the hash nix computes for its rev. Evaluating is no substitute: Nix 2.35
#      takes a wrong narHash without a word when the store already holds the path it names;
#   4. the profiles of the newest published release that carries a toolchain still evaluate on
#      every system with the new pin. While no release carries one, this is skipped. A release
#      evaluates with the new pins of the inputs its own lock holds: one made before an input was
#      added refuses main's lock and keeps its own, so the new input is checked only once a
#      release carries it.
# Needs git, jq, gh, nix and tar, and GH_REPO (owner/name); GH and NIX replace gh and nix (the tests
# use that).
set -euo pipefail
cd "$(dirname "$0")/.."

gh=${GH:-gh}
nix=${NIX:-nix}
: "${GH_REPO:?GH_REPO must name the repository, as owner/name}"

fail() {
  echo "$*" >&2
  exit 1
}

changed=$(git status --porcelain --untracked-files=all | cut -c4-)
if [ -z "$changed" ]; then
  echo "no lock changed, nothing to check"
  exit 0
fi

locks=()
while IFS= read -r path; do
  case $path in
    server/flake.lock | toolchain/flake.lock) locks+=("$path") ;;
    *) fail "the update changes $path, which is not one of the two locks" ;;
  esac
done <<<"$changed"

moving='.nodes |= map_values(del(.locked.rev, .locked.narHash, .locked.lastModified))'
for lock in "${locks[@]}"; do
  [ "$(git show "HEAD:$lock" | jq -S "$moving")" = "$(jq -S "$moving" "$lock")" ] ||
    fail "the update changes $lock beyond the rev, narHash and lastModified of an input"
done

# owner, repo, branch, new rev and narHash of every GitHub input, once.
inputs=$(jq -r '.nodes[] | select(.locked.type == "github") | [.locked.owner, .locked.repo, (.original.ref // ""), .locked.rev, .locked.narHash] | @tsv' "${locks[@]}" | sort -u)
while IFS=$'\t' read -r owner repo ref rev narhash; do
  [ -n "$ref" ] || fail "$owner/$repo follows no branch, so $rev cannot be checked against one"
  status=$("$gh" api "repos/$owner/$repo/compare/$ref...$rev" --jq .status) ||
    fail "GitHub could not say whether $rev is on $ref of $owner/$repo"
  case $status in
    behind | identical) ;;
    *) fail "$rev is not on $ref of $owner/$repo (GitHub says $status)" ;;
  esac
  computed=$("$nix" --extra-experimental-features 'nix-command flakes' flake prefetch "github:$owner/$repo/$rev" --json </dev/null | jq -er .hash) ||
    fail "nix could not fetch $owner/$repo at $rev"
  [ "$computed" = "$narhash" ] ||
    fail "the narHash of $owner/$repo at $rev in the lock is $narhash, but nix computes $computed"
done <<<"$inputs"

tags=$("$gh" api "repos/$GH_REPO/releases" --jq '.[] | select(.draft | not) | .tag_name') ||
  fail "GitHub did not list the releases"
tag=
while read -r candidate; do
  if out=$("$gh" api "repos/$GH_REPO/contents/toolchain?ref=$candidate" 2>&1); then
    tag=$candidate
    break
  fi
  # Only a 404 says the release has no toolchain; any other answer must not skip the evaluation.
  case $out in
    *"HTTP 404"*) ;;
    *) fail "GitHub could not say whether release $candidate carries a toolchain: $out" ;;
  esac
done <<<"$tags"
if [ -z "$tag" ]; then
  echo "skipped: no release carries a toolchain yet, so no profiles were evaluated"
  exit 0
fi

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkdir "$dir/tree"
"$gh" api "repos/$GH_REPO/tarball/$tag" | tar -xz -C "$dir/tree" --strip-components=1
jq --slurpfile release "$dir/tree/toolchain/flake.lock" '($release[0].nodes | keys) as $held
  | .nodes |= with_entries(select(.key | IN($held[])))
  | .nodes.root.inputs |= with_entries(select(.value | IN($held[])))' toolchain/flake.lock >"$dir/flake.lock"
mv "$dir/flake.lock" "$dir/tree/toolchain/flake.lock"
profiles=$(cd "$dir/tree/toolchain/profiles" && printf '%s\n' *.nix | sed 's/\.nix$//' | jq -R . | jq -sc .)
jq --argjson profiles "$profiles" '. + {profiles: $profiles, identity: {name: "Test One", email: "test1@example.test", signing_key: null},
  private: {address: "192.0.2.1"}}' "$dir/tree/toolchain/machine/values.json" >"$dir/values.json"
mv "$dir/values.json" "$dir/tree/toolchain/machine/values.json"
for system in x86_64-linux aarch64-linux aarch64-darwin; do
  "$nix" --extra-experimental-features 'nix-command flakes' eval --no-update-lock-file --raw \
    "path:$dir/tree/toolchain#homeConfigurations.\"toolchain@$system\".activationPackage.drvPath" >/dev/null 2>"$dir/err" ||
    fail "the profiles of release $tag do not evaluate on $system with the new pin: $(tail -3 "$dir/err")"
done
