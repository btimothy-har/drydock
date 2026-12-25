#!/usr/bin/env bash
# Runs toolchain/shared/store-clean-up.sh with stand-ins for ps, nix-store and
# nix-collect-garbage. No real store is touched.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkdir -p "$dir/bin" "$dir/nix"

# ps prints the file processes. nix-store knows the paths in valid and links a root like the real
# one. The collector writes its arguments and the roots it finds to collected. FAKE_<STEP> sets the
# exit status of a step.
cat >"$dir/bin/ps" <<'EOS'
#!/bin/sh
cat "${0%/*}/../processes"
exit "${FAKE_PS:-0}"
EOS
cat >"$dir/nix/nix-store" <<'EOS'
#!/bin/sh
d=${0%/*}/..
case $1 in
  --check-validity) grep -qxF "$2" "$d/valid" ;;
  --realise) [ "$3" = --add-root ] || exit 9; echo "$2"; ln -s "$2" "$4"; exit "${FAKE_ROOT:-0}" ;;
  *) exit 9 ;;
esac
EOS
cat >"$dir/nix/nix-collect-garbage" <<'EOS'
#!/bin/sh
d=${0%/*}/..
{ echo "arguments: $*"; find "$d/state/in-use" -type l -exec readlink {} \; | sort; } >"$d/collected"
i=0; while [ $i -lt 100 ]; do echo "deleting '/nix/store/$i'" >&2; i=$((i + 1)); done
echo "100 store paths deleted"
exit "${FAKE_COLLECT:-0}"
EOS
chmod +x "$dir/bin/ps" "$dir/nix/nix-store" "$dir/nix/nix-collect-garbage"

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}
run() { # name=value...
  rm -f "$dir/collected"
  status=0
  env "$@" PATH="$dir/bin:$PATH" bash "$repo/toolchain/shared/store-clean-up.sh" "$dir/state" "$dir/nix" ||
    status=$?
  [ ! -e "$dir/state/in-use" ] || fail "a run leaves its roots behind"
}

hash=0123456789abcdfghijklmnpqrsvwxyz
shell=/nix/store/$hash-shell-env
tool=/nix/store/$hash-tool-1.0
gone=/nix/store/$hash-gone
recipe=/nix/store/$hash-tool-1.0.drv
printf '%s\n' "$shell" "$tool" "$recipe" >"$dir/valid"
echo "bash NIX_GCROOT=$shell PATH=$tool/bin:/usr/bin:$gone/bin TOKEN=hidden drv=$recipe again=$tool" >"$dir/processes"

# What a process names is rooted while the collector runs, which gets no option: -d or
# --delete-older-than would remove generations.
run
[ "$status" = 0 ] || fail "a run succeeds: $status"
[ "$(cat "$dir/collected")" = "$(printf '%s\n' "arguments: " "$shell" "$tool")" ] ||
  fail "the collector gets no option, and a root for each path in use: $(cat "$dir/collected")"
log=$dir/state/clean-up.log
grep -qxF "100 store paths deleted" "$log" || fail "the log says what was freed: $(cat "$log")"
grep -q hidden "$log" && fail "the log holds nothing of an environment"

# The log stays small: it is the last run's alone, and not every path deleted.
run
[ "$(wc -l <"$log")" -le 21 ] || fail "the log holds one short run: $(wc -l <"$log") lines"

# A failed collector shows in the exit status and the log.
run FAKE_COLLECT=3
[ "$status" = 3 ] || fail "a failed collector fails the run: $status"

# Nothing is deleted when what is in use can't be told or kept.
for step in FAKE_PS FAKE_ROOT; do
  run "$step=1"
  [ "$status" != 0 ] || fail "a run with $step fails"
  [ ! -e "$dir/collected" ] || fail "a run with $step deletes nothing"
done
echo "bash TOKEN=hidden" >"$dir/processes"
run
[ "$status" != 0 ] && [ ! -e "$dir/collected" ] || fail "a run that sees no path at all deletes nothing"

exit $((failures > 0))
