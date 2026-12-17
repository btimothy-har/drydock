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
printf 'use nest_core::x; // nest, Nest, NEST_OP, nests, nested, nesting, /var/lib/nest\n' \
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

fresh clean
check "a copied arrival checks clean with no output" \
  test -z "$(check_in)"
check "the word is renamed whole-word, in content and in paths" \
  test "$(cat "$tree/drydock-core/src/lib.rs")" = \
  'use drydock_core::x; // drydock, Drydock, DRYDOCK_OP, drydocks, nested, nesting, /var/lib/drydock'
check "a file in encrypted/ goes to the changed entry's own path with the model renamed" \
  test "$(cat "$tree/nest/src/model/mod.rs")" = 'use drydock::model::Settings;'
check "an executable source stays executable" test -x "$tree/drydock-core/run.sh"

fresh edited
echo '// edited' >>"$tree/drydock-core/src/lib.rs"
out=$(check_in || true)
check "an edited copy is named and its diff shown" \
  contains "$out" 'differs from its source: drydock-core/src/lib.rs'
check "an edited copy fails the check" bash -c "! (cd '$tree' && scripts/arrival/arrival-check a1 >/dev/null)"

fresh extra
echo stray >"$tree/stray.txt"
check "a file in no manifest is named" contains "$(check_in || true)" 'in no manifest: stray.txt'

fresh gone
rm "$tree/drydock-core/run.sh"
check "a listed file that is missing is named" contains "$(check_in || true)" 'missing: drydock-core/run.sh'

fresh mode
chmod -x "$tree/drydock-core/run.sh"
check "a copy that lost its executable bit is named" \
  contains "$(check_in || true)" 'not executable like its source: drydock-core/run.sh'

fresh changed
echo '// my edit' >>"$tree/nest/src/model/mod.rs"
check "an edited changed file passes and --changes shows its diff" \
  contains "$(check_in --changes)" '+// my edit'

fresh later
cat >"$tree/scripts/arrival/manifests/a2.list" <<LIST
pin $pin
changed nest-core/src/lib.rs drydock-core/src/lib.rs
new extra.txt
new scripts/arrival/manifests/a2.list
LIST
echo '// edited in the next arrival' >>"$tree/drydock-core/src/lib.rs"
echo x >"$tree/extra.txt"
check "a later manifest replaces an earlier copy entry" \
  test -z "$(cd "$tree" && scripts/arrival/arrival-check a2)"
check "the earlier manifest alone still names the edited file" \
  contains "$(check_in || true)" 'differs from its source: drydock-core/src/lib.rs'

fresh tree_only
echo '// edited' >>"$tree/drydock-core/src/lib.rs"
check "--tree-only reads no source and checks only the file lists" \
  test -z "$(cd "$tree" && env -u ARRIVAL_SOURCE scripts/arrival/arrival-check --tree-only a1)"

exit "$failures"
