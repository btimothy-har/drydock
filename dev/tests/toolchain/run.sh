#!/usr/bin/env bash
# Runs toolchain/toolchain.sh with stand-ins for nix, nix-store and uname. No real store is touched.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
tree=$repo/toolchain
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

mkdir -p "$dir/bin" "$dir/nix"
# The nix stand-ins sit off PATH, where only DRYDOCK_NIX finds them. Each writes the program and
# its arguments, one per [ ], to calls, and what it reads from standard input, one per <;
# FAKE_<STEP> sets the exit status of a step, FAKE_QUERY_FAILS names the link whose closure query
# fails, and the closures and dead paths come from files the case writes. The switch writes the
# nix that Home Manager's own calls find on PATH, and the NIX_CONFIG they get, to switch-env; the
# expiry writes the links of the account's own folder it would remove, older than 30 days, to expired.
cat >"$dir/nix/nix" <<'EOF'
#!/bin/sh
d=${0%/*}/..
{ printf '%s' "$0"; printf ' [%s]' "$@"; case "$*" in *--stdin*) printf ' <%s' $(cat) ;; esac; echo; } >>"$d/calls"
case "$*" in
  *" -- switch "*) echo "$(command -v nix)|$NIX_CONFIG" >"$d/switch-env"; exit "${FAKE_SWITCH:-0}" ;;
  *" -- expire-generations "*)
    p=${XDG_STATE_HOME:-$HOME/.local/state}/nix/profiles
    [ ! -d "$p" ] || find "$p" -name 'home-manager-*-link' -mmin +43200 -exec basename {} \; | sort >"$d/expired"
    exit "${FAKE_EXPIRE:-0}" ;;
  *" store delete "*) exit "${FAKE_DELETE:-0}" ;;
esac
EOF
cat >"$dir/nix/nix-store" <<'EOF'
#!/bin/sh
d=${0%/*}/..
{ printf '%s' "$0"; printf ' [%s]' "$@"; echo; } >>"$d/calls"
case $1 in
  -qR) [ "${2##*/}" != "${FAKE_QUERY_FAILS:-}" ] || exit 1; cat "$d/closures/${2##*/}" ;;
  --gc) cat "$d/dead"; exit "${FAKE_DEAD:-0}" ;;
esac
EOF
cat >"$dir/bin/uname" <<'EOF'
#!/bin/sh
echo "$FAKE_UNAME"
EOF
chmod +x "$dir/nix/nix" "$dir/nix/nix-store" "$dir/bin/uname"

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
delete() { printf '%s' "$dir/nix/nix $nix_flags [store] [delete] [--stdin]"; printf ' <%s' "$@"; echo; }

# A fresh home with no profile folder, nothing dead, and every step succeeding.
fresh() {
  rm -rf "$home" "$dir/xdg" "$dir/calls" "$dir/closures" "$dir/switch-env" "$dir/expired"
  mkdir -p "$home" "$dir/closures"
  : >"$dir/dead"
  unset FAKE_SWITCH FAKE_EXPIRE FAKE_DELETE FAKE_DEAD FAKE_QUERY_FAILS xdg nixstate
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
done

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
fresh
generations "/nix/store/a /nix/store/s" "/nix/store/s /nix/store/b"
age 50 "$nix_profiles/home-manager-3-link"
printf '/nix/store/z\n/nix/store/b\n/nix/store/a\n' >"$dir/dead"
run
[ "$code" = 0 ] || fail "a clean-up exits 0, not $code: $output"
expect_quiet "a clean-up"
expect_calls "a clean-up" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead" \
  "$(delete /nix/store/a /nix/store/b)"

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
    "$dead" "$(delete /nix/store/a)"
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
  "$(delete /nix/store/b)"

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

# A failed step of the clean-up warns, stops the clean-up and leaves the exit status 0.
clean_up_fails() { # FAKE_<STEP>
  fresh
  generations "/nix/store/a" "/nix/store/b"
  printf '/nix/store/a\n' >"$dir/dead"
  export "$1=1"
  run
  [ "$code" = 0 ] || fail "$1 exits 0, not $code"
  [ "$output" = "toolchain.sh: warning: removing old generations failed; the switch is done" ] || fail "$1 warns on standard error: $output"
  [ -z "$stdout" ] || fail "$1 prints nothing on standard output: $stdout"
}
clean_up_fails FAKE_EXPIRE
expect_calls "a failed expiry" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire"
clean_up_fails FAKE_DEAD
expect_calls "a failed dead-path list" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead"
clean_up_fails FAKE_DELETE
expect_calls "a failed delete" "$(query 1)" "$(query 2)" "$(switch x86_64-linux)" "$expire" "$dead" "$(delete /nix/store/a)"

exit $((failures > 0))
