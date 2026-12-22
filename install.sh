#!/bin/sh
# Installs the newest release of drydock, a pre-release too, for a Mac with Apple silicon into ~/.local/bin:
#   curl -fsSL https://raw.githubusercontent.com/btimothy-har/drydock/main/install.sh | sh
# The program is checked against the release's SHA256SUMS before it is put in place, and a
# download that does not match installs nothing.
set -eu

# GitHub's "latest" release skips pre-releases, so the newest one is read from the list.
releases='https://api.github.com/repos/btimothy-har/drydock/releases?per_page=1'
asset=drydock-aarch64-macos

die() {
  echo "drydock install: $1" >&2
  exit 1
}

if [ "$(uname -s)" != Darwin ] || [ "$(uname -m)" != arm64 ]; then
  die "the release is for a Mac with Apple silicon only; on any other machine, build it from a clone of the repository"
fi

json=$(curl -fsSL --proto '=https' --tlsv1.2 "$releases") ||
  die "could not ask GitHub for the newest release of drydock (it may be limiting requests: try again later, or build it from a clone of the repository)"
tag=$(printf '%s' "$json" | grep -o '"tag_name" *: *"[^"]*"' | head -n 1 | sed 's/.*: *"\(.*\)"/\1/')
[ -n "$tag" ] || die "no release of drydock was found: build it from a clone of the repository"
printf '%s' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || die "the newest release has a tag of an unexpected form: nothing was installed"
base=https://github.com/btimothy-har/drydock/releases/download/$tag

tmp=$(mktemp -d) || die "could not make a scratch folder"
trap 'rm -rf "$tmp"' EXIT

for file in "$asset" SHA256SUMS; do
  curl -fsSL --proto '=https' --tlsv1.2 -o "$tmp/$file" "$base/$file" ||
    die "could not download $base/$file"
done

want=$(awk -v file="$asset" '$2 == file { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || die "SHA256SUMS has no line for $asset: nothing was installed"
got=$(shasum -a 256 "$tmp/$asset" | awk '{ print $1 }')
[ "$got" = "$want" ] || die "the download does not match its checksum in SHA256SUMS: nothing was installed"

dest=$HOME/.local/bin
mkdir -p "$dest"
# Moved into place whole, so a program that is running is never half replaced.
install -m 755 "$tmp/$asset" "$dest/.drydock.new"
mv -f "$dest/.drydock.new" "$dest/drydock"
echo "Installed drydock $tag to $dest/drydock"

case ":$PATH:" in
  *":$dest:"*) ;;
  *) echo "$dest is not on your PATH: add it to your shell's startup file to run drydock by name" ;;
esac
