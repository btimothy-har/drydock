#!/usr/bin/env bash
# Runs toolchain/shared/store-clean-up.sh with stand-ins for ps, codesign, nix-env, nix-store and
# nix-collect-garbage. No real store is touched.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
profiles=$dir/home/.local/state/nix/profiles
mkdir -p "$dir/bin" "$dir/nix" "$profiles"
ln -s none "$profiles/home-manager"
ln -s none "$profiles/profile"

# ps prints the file processes. nix-store knows the paths in valid and links a root like the real
# one, and lists the file dead. codesign prints the file signature of an app. nix-env writes its
# arguments to expired. The collector writes its arguments and the roots it finds to collected. FAKE_<STEP> sets the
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
  --gc) [ "$2" = --print-dead ] || exit 9; cat "$d/dead"; exit "${FAKE_DEAD:-0}" ;;
  *) exit 9 ;;
esac
EOS
cat >"$dir/nix/nix-env" <<'EOS'
#!/bin/sh
echo "$*" >>"${0%/*}/../expired"
exit "${FAKE_EXPIRE:-0}"
EOS
cat >"$dir/bin/codesign" <<'EOS'
#!/bin/sh
cat "$2/signature" >&2
EOS
cat >"$dir/nix/nix-collect-garbage" <<'EOS'
#!/bin/sh
d=${0%/*}/..
{ echo "arguments: $*"; find "$d/state/in-use" -type l -exec readlink {} \; | sort; } >"$d/collected"
i=0; while [ $i -lt 100 ]; do echo "deleting '/nix/store/$i'" >&2; i=$((i + 1)); done
echo "100 store paths deleted"
exit "${FAKE_COLLECT:-0}"
EOS
chmod +x "$dir/bin/ps" "$dir/bin/codesign" "$dir/nix/nix-env" "$dir/nix/nix-store" "$dir/nix/nix-collect-garbage"

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}
run() { # name=value...
  rm -f "$dir/collected" "$dir/expired"
  status=0
  env "$@" HOME="$dir/home" PATH="$dir/bin:$PATH" bash "$repo/toolchain/shared/store-clean-up.sh" "$dir/state" "$dir/nix" ||
    status=$?
  [ ! -e "$dir/state/in-use" ] || fail "a run leaves its roots behind"
}

hash=0123456789abcdfghijklmnpqrsvwxyz
shell=/nix/store/$hash-shell-env
tool=/nix/store/$hash-tool-1.0
gone=/nix/store/$hash-gone
recipe=/nix/store/$hash-tool-1.0.drv
# Two dead apps: one signed by a registered developer, one not.
for app in developer adhoc; do mkdir -p "$dir/store/$app/Applications/A.app"; done
echo "TeamIdentifier=ABCDE12345" >"$dir/store/developer/Applications/A.app/signature"
echo "TeamIdentifier=not set" >"$dir/store/adhoc/Applications/A.app/signature"
printf '%s\n' "$dir/store/developer" "$dir/store/adhoc" "$recipe" "$gone" >"$dir/dead"
printf '%s\n' "$shell" "$tool" "$recipe" "$dir/store/developer" "$dir/store/adhoc" >"$dir/valid"
echo "bash NIX_GCROOT=$shell PATH=$tool/bin:/usr/bin:$gone/bin TOKEN=hidden drv=$recipe again=$tool" >"$dir/processes"

# Versions older than 30 days go, of the account's two profiles alone. What a process names, and an
# app macOS protects, is rooted while the collector runs, which gets no option: -d would remove
# every old version.
run
[ "$status" = 0 ] || fail "a run succeeds: $status"
[ "$(cat "$dir/collected")" = "$(echo "arguments: "; printf '%s\n' "$shell" "$tool" "$dir/store/developer" | sort)" ] ||
  fail "the collector gets no option, and a root for each path in use: $(cat "$dir/collected")"
[ "$(cat "$dir/expired")" = "-p $profiles/home-manager --delete-generations 30d
-p $profiles/profile --delete-generations 30d" ] || fail "versions over 30 days old go: $(cat "$dir/expired")"
log=$dir/state/clean-up.log
grep -qxF "100 store paths deleted" "$log" || fail "the log says what was freed: $(cat "$log")"
grep -q hidden "$log" && fail "the log holds nothing of an environment"

# The log stays small: it is the last run's alone, and not every path deleted.
run
[ "$(wc -l <"$log")" -le 21 ] || fail "the log holds one short run: $(wc -l <"$log") lines"

# A failed collector shows in the exit status and the log.
run FAKE_COLLECT=3
[ "$status" = 3 ] || fail "a failed collector fails the run: $status"

# Versions that can't be removed don't stop the collector, and the log says so.
run FAKE_EXPIRE=1
[ "$status" = 1 ] || fail "a failed removal of old versions fails the run: $status"
grep -q "removing old versions of profile failed" "$log" || fail "the log says what failed: $(cat "$log")"
[ -e "$dir/collected" ] || fail "the collector still runs after a failed removal of old versions"

# An account with no such profile has nothing to expire.
rm "$profiles/profile" "$profiles/home-manager"
run
[ "$status" = 0 ] && [ ! -e "$dir/expired" ] || fail "no profile is no fault: $status"

# The collector doesn't run when what is in use can't be told or kept.
for step in FAKE_PS FAKE_ROOT FAKE_DEAD; do
  run "$step=1"
  [ "$status" != 0 ] || fail "a run with $step fails"
  [ ! -e "$dir/collected" ] || fail "a run with $step deletes nothing"
done
echo "bash TOKEN=hidden" >"$dir/processes"
run
[ "$status" != 0 ] && [ ! -e "$dir/collected" ] || fail "a run that sees no path at all deletes nothing"

exit $((failures > 0))
