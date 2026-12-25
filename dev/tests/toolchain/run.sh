#!/usr/bin/env bash
# Runs toolchain/toolchain.sh with stand-ins for nix, nix-store, uname and sudo. No real store is
# touched, and nothing runs as root.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
tree=$repo/toolchain
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

mkdir -p "$dir/bin" "$dir/nix"
# The nix stand-ins sit off PATH, where only DRYDOCK_NIX finds them. Each writes the program and
# its arguments, one per [ ], to calls, and what it reads from standard input, one per <;
# FAKE_<STEP> sets the exit status of a step, FAKE_QUERY_FAILS names the link or path whose closure
# query fails, and the closures, referrers and dead paths come from files the case writes; a path
# with no referrers file is its own referrers closure. A step prints the file says-<step> to
# standard error, when the case writes one. The switch writes the nix that Home Manager's own calls
# find on PATH, and the NIX_CONFIG they get, to switch-env; the expiry writes the links of the
# account's own folder it would remove, older than 30 days, to expired, and removes the links the
# file removes names.
cat >"$dir/nix/nix" <<'EOF'
#!/bin/sh
d=${0%/*}/..
say() { [ ! -f "$d/says-$1" ] || cat "$d/says-$1" >&2; }
{ printf '%s' "$0"; printf ' [%s]' "$@"; case "$*" in *--stdin*) printf ' <%s' $(cat) ;; esac; echo; } >>"$d/calls"
case "$*" in
  *" -- switch "*) echo "$(command -v nix)|$NIX_CONFIG" >"$d/switch-env"; exit "${FAKE_SWITCH:-0}" ;;
  *" -- expire-generations "*)
    p=${XDG_STATE_HOME:-$HOME/.local/state}/nix/profiles
    [ ! -d "$p" ] || find "$p" -name 'home-manager-*-link' -mmin +43200 -exec basename {} \; | sort >"$d/expired"
    [ ! -f "$d/removes" ] || (cd "$p" && xargs rm <"$d/removes")
    say expire
    exit "${FAKE_EXPIRE:-0}" ;;
  *" store delete "*) say delete; exit "${FAKE_DELETE:-0}" ;;
esac
EOF
cat >"$dir/nix/nix-store" <<'EOF'
#!/bin/sh
d=${0%/*}/..
say() { [ ! -f "$d/says-$1" ] || cat "$d/says-$1" >&2; }
{ printf '%s' "$0"; printf ' [%s]' "$@"; echo; } >>"$d/calls"
case $1 in
  -qR)
    shift
    for p; do
      [ "${p##*/}" != "${FAKE_QUERY_FAILS:-}" ] || { say closure; exit 1; }
      cat "$d/closures/${p##*/}"
    done ;;
  -q)
    shift 2
    for p; do cat "$d/referrers/${p##*/}" 2>/dev/null || echo "$p"; done
    say referrers
    exit "${FAKE_REFERRERS:-0}" ;;
  --gc) cat "$d/dead"; exit "${FAKE_DEAD:-0}" ;;
esac
EOF
cat >"$dir/bin/uname" <<'EOF'
#!/bin/sh
echo "$FAKE_UNAME"
EOF
# What sudo is asked to run, without the script's text; the files it would install are there.
cat >"$dir/bin/sudo" <<'EOF'
#!/bin/sh
d=${0%/*}/..
[ -f "$6/store-clean-up.sh" ] && [ -f "$6/drydock-store-clean-up.service" ] &&
  [ -f "$6/drydock-store-clean-up.timer" ] || exit 9
echo "$1 $2 $3 $5 $6" >>"$d/sudo-calls"
[ -z "${FAKE_SUDO:-}" ] || { echo "sudo: a password is required" >&2; exit "$FAKE_SUDO"; }
EOF
chmod +x "$dir/nix/nix" "$dir/nix/nix-store" "$dir/bin/uname" "$dir/bin/sudo"

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

home=$dir/home
default_profiles=$home/.local/state/nix/profiles
nix_flags="[--extra-experimental-features] [nix-command flakes]"
hm="$dir/nix/nix $nix_flags [run] [--no-update-lock-file] [path:$tree#home-manager] [--]"
switch() { echo "$hm [switch] [--no-update-lock-file] [--flake] [path:$tree#toolchain@$1] [-b] [backup]"; }
expire="$hm [expire-generations] [-30 days]"
query() { echo "$dir/nix/nix-store [-qR] [$nix_profiles/home-manager-$1-link]"; }
dead="$dir/nix/nix-store [--gc] [--print-dead]"
referrers() { printf '%s' "$dir/nix/nix-store [-q] [--referrers-closure]"; printf ' [%s]' "$@"; echo; }
closure() { printf '%s' "$dir/nix/nix-store [-qR]"; printf ' [%s]' "$@"; echo; }
delete() { printf '%s' "$dir/nix/nix $nix_flags [store] [delete] [--stdin]"; printf ' <%s' "$@"; echo; }

# A fresh home with no profile folder, nothing dead, and every step succeeding.
fresh() {
  rm -rf "$home" "$dir/xdg" "$dir/calls" "$dir/sudo-calls" "$dir/closures" "$dir/referrers" "$dir/switch-env" "$dir/expired" \
    "$dir/removes" "$dir"/says-*
  mkdir -p "$home" "$dir/closures" "$dir/referrers"
  : >"$dir/dead"
  unset FAKE_SWITCH FAKE_EXPIRE FAKE_DELETE FAKE_DEAD FAKE_REFERRERS FAKE_QUERY_FAILS FAKE_SUDO xdg nixstate
  nix_profiles=$default_profiles
}
# Sets a link's own time to N days ago; N may be a fraction.
age() { # days link...
  local stamp
  stamp=$(perl -MPOSIX -e 'print strftime("%Y%m%d%H%M", localtime(time - $ARGV[0] * 86400))' "$1")
  shift
  touch -h -t "$stamp" "$@"
}
# Generation links 1 and 2 are 40 and 30.1 days old; 3 is the current one, a day old.
generations() { # closure-of-1 closure-of-2
  mkdir -p "$nix_profiles"
  ln -s /nix/store/gen1 "$nix_profiles/home-manager-1-link"
  ln -s /nix/store/gen2 "$nix_profiles/home-manager-2-link"
  ln -s /nix/store/gen3 "$nix_profiles/home-manager-3-link"
  ln -s home-manager-3-link "$nix_profiles/home-manager"
  age 40 "$nix_profiles/home-manager-1-link"
  age 30.1 "$nix_profiles/home-manager-2-link"
  age 1 "$nix_profiles/home-manager-3-link"
  printf '%s\n' "$1" | tr ' ' '\n' >"$dir/closures/home-manager-1-link"
  printf '%s\n' "$2" | tr ' ' '\n' >"$dir/closures/home-manager-2-link"
}
# Runs the script from / on the machine uname names, with XDG_STATE_HOME set only when `xdg` is
# and NIX_STATE_DIR only when `nixstate` is;
# sets `code`, `stdout`, `output` (standard error) and `calls`.
run() {
  code=0
  stdout=$(cd / && env -u XDG_STATE_HOME -u NIX_STATE_DIR ${xdg:+XDG_STATE_HOME="$xdg"} \
    ${nixstate:+NIX_STATE_DIR="$nixstate"} HOME="$home" USER=check \
    PATH="$dir/bin:$PATH" DRYDOCK_NIX="$dir/nix/nix" FAKE_UNAME="${1:-Linux x86_64}" \
    sh "$tree/toolchain.sh" 2>"$dir/stderr") || code=$?
  output=$(cat "$dir/stderr")
  calls=$(cat "$dir/calls" 2>/dev/null || true)
}
expect_quiet() { # name
  [ -z "$stdout$output" ] || fail "$1 prints nothing: $stdout$output"
}
expect_calls() { # name expected-lines...
  local name=$1
  shift
  [ "$calls" = "$(printf '%s\n' "$@")" ] || fail "$name: the calls were
$calls"
}

# Each machine switches to its own toolchain, with the tree being the script's folder, and prints
# nothing.
for row in "Linux x86_64|x86_64-linux" "Linux aarch64|aarch64-linux" "Darwin arm64|aarch64-darwin"; do
  fresh
  run "${row%%|*}"
  [ "$code" = 0 ] || fail "${row%%|*} exits 0, not $code: $output"
  expect_quiet "${row%%|*}"
  expect_calls "${row%%|*}" "$(switch "${row##*|}")" "$expire"
  # A server gets its weekly clean-up of the store, as root and without a question; a Mac has its own.
  asked=$(cat "$dir/sudo-calls" 2>/dev/null || true)
  case $row in Linux*) want="-n sh -c sh $tree/server" ;; *) want= ;; esac
  [ "$asked" = "$want" ] || fail "${row%%|*} asks sudo for '$want': $asked"
done

# A server whose clean-up can't be set up has switched all the same, and says why.
fresh
export FAKE_SUDO=1
run
[ "$code" = 0 ] || fail "a failed set-up of the clean-up exits 0, not $code"
[ "$output" = "toolchain.sh: warning: setting up the weekly clean-up of the Nix store failed; the switch is done
toolchain.sh: warning: sudo: a password is required" ] || fail "a failed set-up of the clean-up warns: $output"
# A failed switch sets nothing up.
fresh
export FAKE_SWITCH=1
run
[ ! -e "$dir/sudo-calls" ] || fail "a failed switch sets up no clean-up"

fresh
run "Darwin x86_64"
[ "$code" = 1 ] || fail "an unknown machine exits 1, not $code"
[ "$output" = "toolchain.sh: no toolchain for Darwin x86_64" ] || fail "an unknown machine says so on standard error: $output"
[ -z "$stdout" ] || fail "an unknown machine prints nothing on standard output: $stdout"
[ -z "$calls" ] || fail "an unknown machine runs no nix: $calls"

# Home Manager's own nix calls find the same nix on PATH, with flakes on.
fresh
run
[ "$(cat "$dir/switch-env")" = "$dir/nix/nix|extra-experimental-features = nix-command flakes" ] ||
  fail "the switch gets nix on PATH and flakes on: $(cat "$dir/switch-env")"

# Old generations: their closures are taken before the switch, and only what they held that the
# store reports dead is deleted, in one call. The current one is never a candidate, however old.
# What the steps print on standard error while they succeed is not shown.
fresh
generations "/nix/store/a /nix/store/s" "/nix/store/s /nix/store/b"
age 50 "$nix_profiles/home-manager-3-link"
printf '/nix/store/z\n/nix/store/b\n/nix/store/a\n' >"$dir/dead"
echo "No generation with ID 7" >"$dir/says-expire"
run
[ "$code" = 0 ] || fail "a clean-up exits 0, not $code: $output"
expect_quiet "a clean-up"
expect_calls "a clean-up" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead" \
  "$(referrers /nix/store/a /nix/store/b)" "$(delete /nix/store/a /nix/store/b)"

# A dead path outside the list that refers to a candidate keeps it and all it refers to: Nix
# refuses the whole delete over one such path.
fresh
generations "/nix/store/a /nix/store/b /nix/store/c" "/nix/store/a"
printf '/nix/store/a\n/nix/store/b\n/nix/store/c\n/nix/store/x\n' >"$dir/dead"
printf '/nix/store/b\n/nix/store/x\n' >"$dir/referrers/b"
printf '/nix/store/x\n/nix/store/b\n' >"$dir/closures/x"
run
[ "$code" = 0 ] || fail "a dead referrer outside the list exits 0, not $code: $output"
expect_quiet "a dead referrer outside the list"
expect_calls "a dead referrer outside the list" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" \
  "$dead" "$(referrers /nix/store/a /nix/store/b /nix/store/c)" "$(closure /nix/store/x)" \
  "$(delete /nix/store/a /nix/store/c)"

# When the referrers keep every candidate, nothing is deleted.
fresh
generations "/nix/store/b" "/nix/store/b"
printf '/nix/store/b\n/nix/store/x\n' >"$dir/dead"
printf '/nix/store/b\n/nix/store/x\n' >"$dir/referrers/b"
printf '/nix/store/x\n/nix/store/b\n' >"$dir/closures/x"
run
[ "$code" = 0 ] || fail "every candidate kept exits 0, not $code: $output"
expect_quiet "every candidate kept"
expect_calls "every candidate kept" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead" \
  "$(referrers /nix/store/b)" "$(closure /nix/store/x)"

# After the expiry, the old generation links Home Manager skips because their store paths are gone
# are removed: only those, never the link current until the switch, and none it removed itself.
fresh
mkdir -p "$nix_profiles"
: >"$dir/target"
ln -s /nix/store/gone1 "$nix_profiles/home-manager-1-link"
ln -s "$dir/target" "$nix_profiles/home-manager-2-link"
ln -s /nix/store/gone3 "$nix_profiles/home-manager-3-link"
ln -s /nix/store/gone4 "$nix_profiles/home-manager-4-link"
ln -s /nix/store/gone5 "$nix_profiles/profile-1-link"
ln -s /nix/store/gone6 "$nix_profiles/home-manager-backup-link"
ln -s "$dir/target" "$nix_profiles/home-manager-5-link"
ln -s home-manager-3-link "$nix_profiles/home-manager"
echo home-manager-5-link >"$dir/removes"
age 40 "$nix_profiles/home-manager-1-link" "$nix_profiles/home-manager-2-link" "$nix_profiles/profile-1-link" \
  "$nix_profiles/home-manager-5-link" "$nix_profiles/home-manager-backup-link"
age 50 "$nix_profiles/home-manager-3-link"
age 29.9 "$nix_profiles/home-manager-4-link"
: >"$dir/closures/home-manager-1-link"
: >"$dir/closures/home-manager-2-link"
: >"$dir/closures/home-manager-5-link"
run
[ "$code" = 0 ] || fail "dangling old links exit 0, not $code: $output"
expect_quiet "dangling old links"
[ "$(ls "$nix_profiles")" = "$(printf '%s\n' home-manager home-manager-2-link home-manager-3-link \
  home-manager-4-link home-manager-backup-link profile-1-link)" ] ||
  fail "only the dangling old link is removed: $(ls "$nix_profiles")"

# A removal that fails is a failed clean-up: it warns with rm's error and goes no further.
fresh
mkdir -p "$nix_profiles"
ln -s /nix/store/gone1 "$nix_profiles/home-manager-1-link"
age 40 "$nix_profiles/home-manager-1-link"
echo /nix/store/a >"$dir/closures/home-manager-1-link"
echo /nix/store/a >"$dir/dead"
chmod a-w "$nix_profiles"
run
chmod u+w "$nix_profiles"
[ "$code" = 0 ] || fail "a failed removal exits 0, not $code: $output"
case $output in
  "toolchain.sh: warning: removing old generations failed; the switch is done
toolchain.sh: warning: rm: "*home-manager-1-link*) ;;
  *) fail "a failed removal warns with rm's error: $output" ;;
esac
expect_calls "a failed removal" "$(query 1)" "$(switch x86_64-linux)" "$expire"

# Home Manager's folder of generations: under XDG_STATE_HOME when it is set; without the account's
# own folder, Nix's per-user folder of an older setup, under NIX_STATE_DIR.
for row in xdg nixstate; do
  fresh
  case $row in
    xdg) xdg=$dir/xdg; nix_profiles=$xdg/nix/profiles ;;
    nixstate) nixstate=$dir/nixstate; nix_profiles=$nixstate/profiles/per-user/check ;;
  esac
  generations "/nix/store/a" "/nix/store/b"
  printf '/nix/store/a\n' >"$dir/dead"
  run
  [ "$code" = 0 ] || fail "generations under $row exit 0, not $code: $output"
  expect_calls "generations under $row" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" \
    "$dead" "$(referrers /nix/store/a)" "$(delete /nix/store/a)"
done

# The generation current until the switch is kept for 30 days from it, however long it was
# current: its link gets the switch's time before Home Manager's expiry, which goes by it, and
# the older generations keep theirs. A failed touch only warns: the switch goes on.
for row in touched failed; do
  fresh
  generations "/nix/store/a" "/nix/store/b"
  age 50 "$nix_profiles/home-manager-3-link"
  [ "$row" = touched ] || printf '#!/bin/sh\nexit 1\n' >"$dir/bin/touch"
  [ "$row" = touched ] || chmod +x "$dir/bin/touch"
  run
  rm -f "$dir/bin/touch"
  [ "$code" = 0 ] || fail "$row: exits 0, not $code: $output"
  case $row in
    touched)
      [ "$(cat "$dir/expired")" = "$(printf 'home-manager-1-link\nhome-manager-2-link')" ] ||
        fail "the expiry finds only the older generations old: $(cat "$dir/expired")" ;;
    failed)
      [ "$output" = "toolchain.sh: warning: the generation current until now may be removed in less than 30 days" ] ||
        fail "a failed touch warns: $output"
      expect_calls "a failed touch" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead" ;;
  esac
done

# A failed closure query, or no current link, only means less is removed.
fresh
generations "/nix/store/a" "/nix/store/b"
printf '/nix/store/a\n/nix/store/b\n' >"$dir/dead"
FAKE_QUERY_FAILS="home-manager-1-link"
export FAKE_QUERY_FAILS
run
[ "$code" = 0 ] || fail "a failed closure query exits 0, not $code: $output"
expect_quiet "a failed closure query"
expect_calls "a failed closure query" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead" \
  "$(referrers /nix/store/b)" "$(delete /nix/store/b)"

fresh
generations "/nix/store/a" "/nix/store/b"
rm "$nix_profiles/home-manager"
run
[ "$code" = 0 ] || fail "no current link exits 0, not $code: $output"
expect_quiet "no current link"
expect_calls "no current link" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead"

fresh
generations "/nix/store/a" "/nix/store/b"
FAKE_SWITCH=3
export FAKE_SWITCH
run
[ "$code" = 3 ] || fail "a failed switch exits with its status, not $code"
expect_calls "a failed switch" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)"

fresh
generations "/nix/store/a" "/nix/store/b"
age 29.9 "$nix_profiles/home-manager-1-link" "$nix_profiles/home-manager-2-link"
run
[ "$code" = 0 ] || fail "generations under 30 days old exit 0, not $code"
expect_quiet "generations under 30 days old"
expect_calls "generations under 30 days old" "$(switch x86_64-linux)" "$expire"

fresh
generations "/nix/store/a" "/nix/store/b"
printf '/nix/store/z\n' >"$dir/dead"
run
[ "$code" = 0 ] || fail "nothing dead to delete exits 0, not $code"
expect_quiet "nothing dead to delete"
expect_calls "nothing dead to delete" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead"

# A failed step of the clean-up stops it, leaves the exit status 0 and warns with the last three
# lines the clean-up wrote to standard error, so the note says why. Of the candidates a and b, b
# has a dead referrer x outside the list, so only a is deleted.
warned="toolchain.sh: warning: removing old generations failed; the switch is done"
for row in expire dead referrers closure delete; do
  fresh
  generations "/nix/store/a" "/nix/store/b"
  printf '/nix/store/a\n/nix/store/b\n/nix/store/x\n' >"$dir/dead"
  printf '/nix/store/b\n/nix/store/x\n' >"$dir/referrers/b"
  printf '/nix/store/x\n/nix/store/b\n' >"$dir/closures/x"
  case $row in
    expire) export FAKE_EXPIRE=1; printf 'l1\nl2\nl3\nl4\nl5\n' >"$dir/says-expire" ;;
    dead) export FAKE_DEAD=1 ;;
    referrers) export FAKE_REFERRERS=1; echo "error: x" >"$dir/says-referrers" ;;
    closure) export FAKE_QUERY_FAILS=x; echo "error: x" >"$dir/says-closure" ;;
    delete)
      export FAKE_DELETE=1
      echo "No generation with ID 7" >"$dir/says-expire"
      printf '%s\n' "error: Cannot delete path '/nix/store/a' since it is still alive." \
        "1 store paths deleted, 0.1 KiB freed" >"$dir/says-delete" ;;
  esac
  run
  [ "$code" = 0 ] || fail "a failed $row exits 0, not $code"
  [ -z "$stdout" ] || fail "a failed $row prints nothing on standard output: $stdout"
  before=$(printf '%s\n' "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire")
  case $row in
    expire) said="$warned
toolchain.sh: warning: l3
toolchain.sh: warning: l4
toolchain.sh: warning: l5"
      expect_calls "a failed expiry" "$before"
      [ -L "$nix_profiles/home-manager-1-link" ] && [ -L "$nix_profiles/home-manager-2-link" ] ||
        fail "a failed expiry leaves the old links: $(ls "$nix_profiles")" ;;
    dead) said=$warned; expect_calls "a failed dead-path list" "$before" "$dead" ;;
    referrers) said="$warned
toolchain.sh: warning: error: x"
      expect_calls "a failed referrers query" "$before" "$dead" "$(referrers /nix/store/a /nix/store/b)" ;;
    closure) said="$warned
toolchain.sh: warning: error: x"
      expect_calls "a failed closure query of the referrers" "$before" "$dead" \
        "$(referrers /nix/store/a /nix/store/b)" "$(closure /nix/store/x)" ;;
    delete) said="$warned
toolchain.sh: warning: No generation with ID 7
toolchain.sh: warning: error: Cannot delete path '/nix/store/a' since it is still alive.
toolchain.sh: warning: 1 store paths deleted, 0.1 KiB freed"
      expect_calls "a failed delete" "$before" "$dead" "$(referrers /nix/store/a /nix/store/b)" \
        "$(closure /nix/store/x)" "$(delete /nix/store/a)" ;;
  esac
  [ "$output" = "$said" ] || fail "a failed $row warns with its last lines: $output"
done

exit $((failures > 0))
