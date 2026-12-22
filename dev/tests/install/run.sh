#!/usr/bin/env bash
# Runs install.sh against a fake release folder with stand-ins for curl and uname. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

mkdir -p "$dir/stubs" "$dir/release"
# curl copies the file the URL names from the release folder (exit 22 as `curl -f` does when it
# is not there) and keeps what it was asked for; uname answers what the case says.
cat >"$dir/stubs/curl" <<'EOF'
#!/bin/sh
d=${0%/*}/..
for a in "$@"; do [ "$prev" = -o ] && out=$a; prev=$a; done
echo "$a" >>"$d/curl.urls"
# The list of releases is printed; a file is copied to where -o says.
case $a in
  *releases\?per_page=1) cat "$d/list.json" 2>/dev/null || exit 22 ;;
  *) cp "$d/release/${a##*/}" "$out" 2>/dev/null || exit 22 ;;
esac
EOF
cat >"$dir/stubs/uname" <<'EOF'
#!/bin/sh
case $1 in -s) echo "$FAKE_OS" ;; -m) echo "$FAKE_CPU" ;; esac
EOF
chmod +x "$dir/stubs/curl" "$dir/stubs/uname"

printf '[{"tag_name": "v0.1.0", "prerelease": true, "assets": []}]\n' >"$dir/list.json"
printf 'the new program\n' >"$dir/release/drydock-aarch64-macos"
sum=$(shasum -a 256 "$dir/release/drydock-aarch64-macos" | cut -d' ' -f1)
printf '%s  drydock-aarch64-macos\n%s  drydock-server-x86_64-linux\n' "$sum" "$(printf '0%.0s' $(seq 64))" >"$dir/release/SHA256SUMS"
good_sums=$(<"$dir/release/SHA256SUMS")

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

# Runs the script with a home of its own, a PATH that has the stand-ins and (when told) the
# install folder; sets `code`, `output` and `home`.
run() { # os cpu path-has-dest
  local os=$1 cpu=$2 on_path=$3 path="$dir/stubs:$PATH"
  home="$dir/home"
  [ "$on_path" = yes ] && path="$home/.local/bin:$path"
  code=0
  output=$(HOME="$home" PATH="$path" FAKE_OS="$os" FAKE_CPU="$cpu" sh "$repo/install.sh" 2>&1) || code=$?
}
fresh() { rm -rf "${dir:?}/home" "$dir/curl.urls"; mkdir -p "$dir/home"; }

fresh
run Darwin arm64 no
[ "$code" = 0 ] || fail "a good download: exit $code: $output"
[ "$(<"$home/.local/bin/drydock")" = "the new program" ] || fail "a good download is installed"
[ -x "$home/.local/bin/drydock" ] || fail "the installed program is executable"
[ "$(wc -l <"$dir/curl.urls")" -eq 3 ] || fail "three requests, the release list, the program and its sums"
case $(<"$dir/curl.urls") in *"/releases/download/v0.1.0/drydock-aarch64-macos"*) ;; *) fail "it asks for the newest release's Mac program by its version: $(<"$dir/curl.urls")" ;; esac
case $output in *"Installed drydock v0.1.0 to $home/.local/bin/drydock"*) ;; *) fail "it says what and where it installed: $output" ;; esac
case $output in *"is not on your PATH"*) ;; *) fail "it says when the folder is not on PATH: $output" ;; esac
[ "$(find "$home/.local/bin" | wc -l)" -eq 2 ] || fail "nothing but the program is left in the folder"

fresh
run Darwin arm64 yes
case $output in *"not on your PATH"*) fail "no PATH line when the folder is on it: $output" ;; esac

# A program that is already installed is replaced.
fresh
mkdir -p "$home/.local/bin"
printf 'the old program\n' >"$home/.local/bin/drydock"
run Darwin arm64 yes
[ "$(<"$home/.local/bin/drydock")" = "the new program" ] || fail "an existing program is replaced"

# A download that does not match installs nothing, and leaves a program that is there alone.
fresh
mkdir -p "$home/.local/bin"
printf 'the old program\n' >"$home/.local/bin/drydock"
printf 'not what the sums name\n' >"$dir/release/drydock-aarch64-macos"
run Darwin arm64 yes
[ "$code" = 1 ] || fail "a wrong sum exits 1, not $code"
case $output in *"does not match its checksum"*"nothing was installed"*) ;; *) fail "a wrong sum says so: $output" ;; esac
[ "$(<"$home/.local/bin/drydock")" = "the old program" ] || fail "a wrong sum leaves the installed program"
fresh
run Darwin arm64 no
[ ! -e "$home/.local/bin" ] || fail "a wrong sum installs nothing, not even the folder"
printf 'the new program\n' >"$dir/release/drydock-aarch64-macos"

# No line for the program, no program in the release.
fresh
printf '%s\n' "${good_sums#*$'\n'}" >"$dir/release/SHA256SUMS"
run Darwin arm64 no
case $output in *"has no line for drydock-aarch64-macos"*) ;; *) fail "sums without the program's line: $output" ;; esac
printf '%s\n' "$good_sums" >"$dir/release/SHA256SUMS"
fresh
mv "$dir/release/drydock-aarch64-macos" "$dir/program"
run Darwin arm64 no
mv "$dir/program" "$dir/release/drydock-aarch64-macos"
[ "$code" = 1 ] || fail "a release with no program exits 1, not $code"
case $output in *"could not download"*"drydock-aarch64-macos"*) ;; *) fail "a release with no program says so: $output" ;; esac
[ ! -e "$home/.local/bin" ] || fail "a release with no program installs nothing"

# Another machine stops before it downloads anything.
for machine in "Darwin x86_64" "Linux x86_64" "Linux aarch64"; do
  fresh
  # shellcheck disable=SC2086 # the two words of the case
  run $machine no
  [ "$code" = 1 ] || fail "$machine exits 1, not $code"
  case $output in "drydock install: the release is for a Mac with Apple silicon only; "*) ;; *) fail "$machine: $output" ;; esac
  [ ! -e "$dir/curl.urls" ] || fail "$machine downloads nothing"
  [ ! -e "$home/.local" ] || fail "$machine installs nothing"
done

# No release found, or a tag of the wrong form, stops with a plain line and installs nothing.
for row in "empty list|[]|no release of drydock was found" \
  "wrong tag|[{\"tag_name\": \"latest\"}]|unexpected form" \
  "tag of two numbers|[{\"tag_name\": \"v1.2\"}]|unexpected form" \
  "tag with a suffix|[{\"tag_name\": \"v1.2.3-rc1\"}]|unexpected form" \
  "tag with a prefix|[{\"tag_name\": \"release-v1.2.3\"}]|unexpected form" \
  "failed call||could not ask GitHub"; do
  IFS='|' read -r name list want <<<"$row"
  if [ -n "$list" ]; then printf '%s\n' "$list" >"$dir/list.json"; else rm "$dir/list.json"; fi
  fresh
  run Darwin arm64 no
  [ "$code" = 1 ] || fail "$name exits 1, not $code"
  case $output in "drydock install: "*"$want"*) ;; *) fail "$name: $output" ;; esac
  [ ! -e "$home/.local" ] || fail "$name installs nothing"
done
exit $((failures > 0))
