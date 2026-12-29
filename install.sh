#!/bin/sh
# Installs the newest release of drydock, a pre-release too, for a Mac with Apple silicon into ~/.local/bin:
#   curl -fsSL https://raw.githubusercontent.com/btimothy-har/drydock/main/install.sh | sh
# The program is checked against the release's SHA256SUMS before it is put in place, and a
# download that does not match installs nothing.
#
# drydock carries this script too, and `drydock update` runs that copy with three arguments:
#   <the program to replace> <its version> <the curl to use>
# It then replaces that program, and only with a newer release.
set -eu

# GitHub's "latest" release skips pre-releases, so the newest one is read from the list.
releases='https://api.github.com/repos/btimothy-har/drydock/releases?per_page=1'
asset=drydock-aarch64-macos

program=${1:-}
current=${2:-}
curl=${3:-curl}
me="drydock install"
[ -z "$program" ] || me="drydock update"

die() {
  echo "$me: $1" >&2
  exit 1
}

if [ "$(uname -s)" != Darwin ] || [ "$(uname -m)" != arm64 ]; then
  die "the release is for a Mac with Apple silicon only; on any other machine, build it from a clone of the repository"
fi

json=$("$curl" -fsSL --proto '=https' --tlsv1.2 "$releases") ||
  die "could not ask GitHub for the newest release of drydock (it may be limiting requests: try again later, or build it from a clone of the repository)"
tag=$(printf '%s' "$json" | grep -o '"tag_name" *: *"[^"]*"' | head -n 1 | sed 's/.*: *"\(.*\)"/\1/')
[ -n "$tag" ] || die "no release of drydock was found: build it from a clone of the repository"
printf '%s' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || die "the newest release has a tag of an unexpected form: nothing was installed"
base=https://github.com/btimothy-har/drydock/releases/download/$tag

if [ -n "$program" ]; then
  newest=${tag#v}
  echo "You have drydock $current; the newest release is $newest."
  if [ "$newest" = "$current" ]; then
    echo "Nothing to change."
    exit 0
  fi
  # Number by number: 0.10.0 is newer than 0.9.0.
  if ! awk -v a="$newest" -v b="$current" 'BEGIN {
    split(a, x, "."); split(b, y, ".")
    for (i = 1; i <= 3; i++) if (x[i] + 0 != y[i] + 0) exit !(x[i] + 0 > y[i] + 0)
    exit 1
  }'; then
    echo "Yours is newer than that release, and drydock never goes to an older one: nothing to change."
    exit 0
  fi
  dest=${program%/*}
  [ -w "$dest" ] ||
    die "cannot write to $dest, where drydock is, so nothing was changed: run this as a user who can write there, or delete that drydock and run install.sh, which installs into ~/.local/bin"
else
  dest=$HOME/.local/bin
  program=$dest/drydock
fi

tmp=$(mktemp -d) || die "could not make a scratch folder"
staged=
trap 'rm -rf "$tmp"; [ -z "$staged" ] || rm -f "$staged"' EXIT
# A stop by a signal ends through the same clean-up.
trap 'exit 130' HUP INT TERM

for file in "$asset" SHA256SUMS; do
  "$curl" -fsSL --proto '=https' --tlsv1.2 -o "$tmp/$file" "$base/$file" ||
    die "could not download $base/$file"
done

want=$(awk -v file="$asset" '$2 == file { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || die "SHA256SUMS has no line for $asset: nothing was installed"
got=$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')
[ "$got" = "$want" ] || die "the download does not match its checksum in SHA256SUMS: nothing was installed"

mkdir -p "$dest"
# Moved into place whole, so a program that is running is never half replaced. The name it
# waits under ends in this run's process id, so two runs at once never touch one file. What
# a run that has ended left waiting, because it was killed, is removed.
for left in "$dest"/.drydock.new*; do
  [ -e "$left" ] || continue
  # An ending that is not all digits names no run: some shells' `kill -0` accepts such a word.
  case ${left##*.} in
    *[!0-9]*) rm -f "$left" || : ;;
    *) kill -0 "${left##*.}" 2>/dev/null || rm -f "$left" || : ;;
  esac
done
staged=$dest/.drydock.new.$$
install -m 755 "$tmp/$asset" "$staged" || die "could not write to $dest: nothing was installed"
mv -f "$staged" "$program" || die "could not replace $program: nothing was installed"

if [ -n "$current" ]; then
  echo "Updated $program to drydock ${tag#v}."
  echo "Servers get what is new with \`u\` on the screen, or \`drydock server update <name>\`."
  exit 0
fi
echo "Installed drydock $tag to $program"

case ":$PATH:" in
  *":$dest:"*) ;;
  *) echo "$dest is not on your PATH: add it to your shell's startup file to run drydock by name" ;;
esac
