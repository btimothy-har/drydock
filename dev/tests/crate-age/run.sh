#!/usr/bin/env bash
# Runs dev/check-crate-age.sh against fake lock files and a stand-in curl. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

# The stand-in answers like crates.io for the crates in the table, with dates relative to now, and
# fails like curl -f (exit 22) for any other crate.
cat >"$dir/crates" <<'EOF'
old-crate/1.0.0 400 false
young-crate/0.3.0 4 false
fresh-enough-crate/1.2.0 6 false
yanked-crate/2.0.0 400 true
EOF
cat >"$dir/curl" <<'EOF'
#!/usr/bin/env bash
key=${*: -1}
key=${key##*/crates/}
row=$(awk -v key="$key" '$1 == key' "$(dirname "$0")/crates")
[ -n "$row" ] || exit 22
read -r _ days yanked <<<"$row"
jq -n --argjson days "$days" --arg yanked "$yanked" \
  '{version: {created_at: (now - $days * 86400 | floor | strftime("%Y-%m-%dT%H:%M:%S.123456+00:00")), yanked: ($yanked == "true")}}'
EOF
chmod +x "$dir/curl"

# Locks as Cargo writes them: its own version line, then a package after another. A lock of
# the given name/version crates from the registry, then a local package (no source) so a source
# leaking from the previous package would show.
registry_packages() {
  local crate
  printf 'version = 4\n\n'
  for crate in "$@"; do
    printf '[[package]]\nname = "%s"\nversion = "%s"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n\n' \
      "${crate%/*}" "${crate#*/}"
  done
}
local_package() { printf '[[package]]\nname = "drydock"\nversion = "0.1.0"\n'; }
write_lock() { { registry_packages "$@"; local_package; } >"$dir/Cargo.lock"; }

failures=0
check() { # description, expected exit code, expected output, crates...
  local description=$1 want_code=$2 want_output=$3 code=0 output
  shift 3
  write_lock "$@"
  output=$(CURL="$dir/curl" "$repo/dev/check-crate-age.sh" "$dir/Cargo.lock" 2>&1) || code=$?
  if [ "$code" != "$want_code" ] || [ "$output" != "$want_output" ]; then
    printf 'FAIL: %s\n  want exit %s, output: %s\n  got  exit %s, output: %s\n' \
      "$description" "$want_code" "$want_output" "$code" "$output" >&2
    failures=$((failures + 1))
  fi
}

check "an old crate passes silently" 0 "" old-crate/1.0.0
check "a crate created four days ago fails" 1 "crate young-crate 0.3.0 was created under 5 days ago" old-crate/1.0.0 young-crate/0.3.0
check "a crate created six days ago passes" 0 "" fresh-enough-crate/1.2.0
check "a crate that cannot be looked up fails" 1 "crate missing-crate 9.9.9 could not be checked" old-crate/1.0.0 missing-crate/9.9.9
check "a yanked crate fails" 1 "crate yanked-crate 2.0.0 is yanked" yanked-crate/2.0.0

# With no argument the script checks the lock of each of the three crates: a copy of it in a
# repository of its own. The first lock ends with a young registry crate, so a package must not
# run on into the lock after it; a yanked crate is in two locks and is reported once.
root=$dir/root
mkdir -p "$root/dev" "$root/crates/drydock-core" "$root/crates/drydock" "$root/crates/drydock-server"
cp "$repo/dev/check-crate-age.sh" "$root/dev/"
registry_packages old-crate/1.0.0 yanked-crate/2.0.0 young-crate/0.3.0 >"$root/crates/drydock-core/Cargo.lock"
{ registry_packages fresh-enough-crate/1.2.0 yanked-crate/2.0.0; local_package; } >"$root/crates/drydock/Cargo.lock"
{ registry_packages old-crate/1.0.0; local_package; } >"$root/crates/drydock-server/Cargo.lock"
code=0
output=$(CURL="$dir/curl" "$root/dev/check-crate-age.sh" 2>&1) || code=$?
want=$'crate yanked-crate 2.0.0 is yanked\ncrate young-crate 0.3.0 was created under 5 days ago'
if [ "$code" != 1 ] || [ "$output" != "$want" ]; then
  printf 'FAIL: with no argument the script checks the locks of all three crates\n  got exit %s, output: %s\n' "$code" "$output" >&2
  failures=$((failures + 1))
fi

exit $((failures > 0))
