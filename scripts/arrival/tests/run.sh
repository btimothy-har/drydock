#!/usr/bin/env bash
# Runs the arrival tooling against a scratch source repository and a scratch copy of the
# tooling, so nothing of the real tree or the real source is read.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
git_() { git -c user.name=t -c user.email=t@example.test -c commit.gpgsign=false "$@"; }

failures=0
check() { # description, then a command that must succeed
  local what=$1
  shift
  if "$@"; then echo "ok   $what"; else echo "FAIL $what"; failures=$((failures + 1)); fi
}
# shellcheck disable=SC2329 # run by `check`
contains() { grep -qF -- "$2" <<<"$1"; }

# The source: one file using each way the word appears, one executable, one in `encrypted/`.
source_repo=$work/source
mkdir -p "$source_repo/nest-core/src" "$source_repo/nest/src/encrypted"
printf 'use nest_core::x; // nest, Nest, NEST_OP, nests, Nests, NESTS, nest2, nested, nesting, /var/lib/nest, crate::encrypted::X\n' \
  >"$source_repo/nest-core/src/lib.rs"
printf '#!/bin/sh\necho hi\n' >"$source_repo/nest-core/run.sh"
chmod +x "$source_repo/nest-core/run.sh"
printf 'use nest::encrypted::Settings;\n' >"$source_repo/nest/src/encrypted/mod.rs"
git_ -C "$source_repo" init -q
git_ -C "$source_repo" add -A
git_ -C "$source_repo" commit -q -m source
pin=$(git_ -C "$source_repo" rev-parse HEAD)

# A fresh tree holding the tooling and one manifest.
fresh() {
  tree=$work/tree-$1
  mkdir -p "$tree/scripts" "$tree/scripts/arrival/manifests"
  cp "$here"/{lib.sh,rename.pl,arrival-copy,arrival-check} "$tree/scripts/arrival/"
  cat >"$tree/scripts/arrival/manifests/a1.list" <<LIST
pin $pin
copy nest-core/src/lib.rs
copy nest-core/run.sh
changed nest/src/encrypted/mod.rs nest/src/model/mod.rs
new scripts/arrival/arrival-copy
new scripts/arrival/arrival-check
new scripts/arrival/lib.sh
new scripts/arrival/rename.pl
new scripts/arrival/manifests/a1.list
LIST
  git_ -C "$tree" init -q
  export ARRIVAL_SOURCE=$source_repo
  (cd "$tree" && scripts/arrival/arrival-copy a1 >/dev/null)
}
check_in() { (cd "$tree" && scripts/arrival/arrival-check "$@" a1); }
# The check ran clean: exit 0 and no output. --tree-only gets no source.
# shellcheck disable=SC2329 # run by `check`
clean() { local out; out=$(check_in "$@" 2>&1) && [ -z "$out" ]; }
# shellcheck disable=SC2329 # run by `check`
clean_tree_only() { local out; out=$(cd "$tree" && env -u ARRIVAL_SOURCE scripts/arrival/arrival-check --tree-only a1 2>&1) && [ -z "$out" ]; }
# The check failed with exit 1 or more and said this.
# shellcheck disable=SC2329 # run by `check`
fails_saying() { local out; ! out=$(check_in 2>&1) && contains "$out" "$1"; }
copy_in() { (cd "$tree" && scripts/arrival/arrival-copy a1 >/dev/null 2>&1); }

fresh clean
check "a copied arrival checks clean: no output, exit 0" clean
check "the word is renamed whole-word, in content and in paths" \
  test "$(cat "$tree/drydock-core/src/lib.rs")" = \
  'use drydock_core::x; // drydock, Drydock, DRYDOCK_OP, drydocks, Drydocks, DRYDOCKS, drydock2, nested, nesting, /var/lib/drydock, crate::model::X'
check "a file in encrypted/ goes to the changed entry's own path with the model renamed" \
  test "$(cat "$tree/nest/src/model/mod.rs")" = 'use drydock::model::Settings;'
check "an executable source stays executable" test -x "$tree/drydock-core/run.sh"

fresh edited
echo '// edited' >>"$tree/drydock-core/src/lib.rs"
check "an edited copy fails the check, is named and its diff shown" \
  fails_saying 'differs from its source: drydock-core/src/lib.rs'
check "the diff of an edited copy is shown" contains "$(check_in || true)" '+// edited'

fresh extra
echo stray >"$tree/stray.txt"
check "a file in no manifest fails the check and is named" fails_saying 'in no manifest: stray.txt'

fresh gone
rm "$tree/drydock-core/run.sh"
check "a listed file that is missing fails the check and is named" fails_saying 'missing: drydock-core/run.sh'

fresh mode
chmod -x "$tree/drydock-core/run.sh"
check "a copy that lost its executable bit fails the check and is named" \
  fails_saying 'not executable like its source: drydock-core/run.sh'

fresh mode_gained
chmod +x "$tree/drydock-core/src/lib.rs"
check "a copy that gained an executable bit fails the check and is named" \
  fails_saying 'executable, its source is not: drydock-core/src/lib.rs'

fresh changed
echo '// my edit' >>"$tree/nest/src/model/mod.rs"
check "an edited changed file passes, and --changes shows its diff" \
  bash -c "out=\$(cd '$tree' && scripts/arrival/arrival-check --changes a1) && grep -qF -- '+// my edit' <<<\"\$out\""
copy_in
check "copying again leaves an edited changed file as it is" \
  contains "$(cat "$tree/nest/src/model/mod.rs")" '// my edit'

# The next arrival: its manifest lists its own files and one a1 had as a copy, now changed.
fresh later
cat >"$tree/scripts/arrival/manifests/a2.list" <<LIST
pin $pin
changed nest-core/src/lib.rs drydock-core/src/lib.rs
new extra.txt
new scripts/arrival/manifests/a2.list
LIST
echo '// edited in the next arrival' >>"$tree/drydock-core/src/lib.rs"
echo x >"$tree/extra.txt"
check "the files of a later arrival are those of its manifest and the ones before it, a later entry replacing an earlier" \
  bash -c "out=\$(cd '$tree' && scripts/arrival/arrival-check a2) && [ -z \"\$out\" ]"
check "the earlier manifest alone still names the file the next arrival edited" \
  fails_saying 'differs from its source: drydock-core/src/lib.rs'

fresh later_edit
printf 'pin %s\nnew scripts/arrival/manifests/a2.list\n' "$pin" >"$tree/scripts/arrival/manifests/a2.list"
echo '// edited' >>"$tree/drydock-core/run.sh"
check "a file of an earlier arrival that the later manifest does not mention is still checked" \
  bash -c "out=\$(cd '$tree' && scripts/arrival/arrival-check a2 2>&1); [ \$? -ne 0 ] && grep -qF 'differs from its source: drydock-core/run.sh' <<<\"\$out\""

fresh later_copy
printf 'pin %s\nchanged nest-core/src/lib.rs drydock-core/src/lib.rs\nnew scripts/arrival/manifests/a2.list\n' "$pin" >"$tree/scripts/arrival/manifests/a2.list"
echo '// edited in the next arrival' >>"$tree/drydock-core/src/lib.rs"
rm "$tree/drydock-core/run.sh"
(cd "$tree" && scripts/arrival/arrival-copy a2 >/dev/null)
check "copying a later arrival brings back the files of the ones before it and leaves a changed file as it is" \
  bash -c "test -x '$tree/drydock-core/run.sh' && grep -qF '// edited in the next arrival' '$tree/drydock-core/src/lib.rs'"

fresh tree_only
echo '// edited' >>"$tree/drydock-core/src/lib.rs"
check "--tree-only reads no source and checks only the file lists" clean_tree_only

manifest=scripts/arrival/manifests/a1.list
fresh no_commit
printf 'pin %s\ncopy nest-core/run.sh\n' 0000000000000000000000000000000000000000 >"$tree/$manifest"
check "a pin the source does not have stops the check" fails_saying 'the source has no commit'

fresh no_pin
printf 'copy nest-core/run.sh\n' >"$tree/$manifest"
check "a copy before any pin stops the check" fails_saying 'no pin before the first copy'
check "a manifest error stops the copy with a failure" bash -c "! ( cd '$tree' && scripts/arrival/arrival-copy a1 >/dev/null 2>&1 )"

fresh unknown_word
printf 'pin %s\nbogus x\n' "$pin" >"$tree/$manifest"
check "an unknown manifest word stops the check" fails_saying 'unknown word "bogus"'

exit "$failures"
