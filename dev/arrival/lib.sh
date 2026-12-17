# shellcheck shell=bash
# Shared by arrival-copy and arrival-check. Sourced, not run.
#
# A manifest (manifests/<name>.list) names every file of one arrival:
#   pin <commit>                the source commit the arrival is cut from
#   copy <src> [<dst>]          dst must equal rename(src at the pin), byte for byte
#   changed <src> [<dst>]       dst starts as that copy and is edited; the check shows the diff
#   new <path>                  a file with no source
# <dst> defaults to rename -p of <src>. Manifests apply in name order: an arrival is the files
# of its own manifest and of the ones before it.

ARRIVAL_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck disable=SC2034 # read by the scripts that source this file
ROOT=$(cd "$ARRIVAL_DIR/../.." && pwd)

die() {
  echo "$(basename "$0"): $*" >&2
  exit 2
}

rename() { perl "$ARRIVAL_DIR/rename.pl" "$@"; }

# The entries of one manifest as lines: kind, source, destination, pin, tab-separated.
entries() {
  local kind a b pin=''
  while read -r kind a b _; do
    case "$kind" in
      '' | '#'*) ;;
      pin) pin=$a ;;
      copy | changed)
        [ -n "$pin" ] || die "$1: no pin before the first $kind"
        printf '%s\t%s\t%s\t%s\n' "$kind" "$a" "${b:-$(printf %s "$a" | rename -p)}" "$pin"
        ;;
      new) printf 'new\t-\t%s\t-\n' "$a" ;;
      *) die "$1: unknown word \"$kind\"" ;;
    esac
  done <"$1"
}

# The entries of every manifest up to and including $1, a later one replacing an earlier one
# that names the same file: the files of an arrival are those of all the arrivals before it.
effective() {
  local list
  for list in "$ARRIVAL_DIR"/manifests/*.list; do
    entries "$list"
    [ "$list" = "$1" ] && break
  done | awk -F'\t' '{ line[$3] = $0; if (!($3 in seen)) { seen[$3] = 1; order[++n] = $3 } }
    END { for (i = 1; i <= n; i++) print line[order[i]] }'
}

source_repo() {
  [ -n "${ARRIVAL_SOURCE:-}" ] || die "set ARRIVAL_SOURCE to a checkout of the source repository"
  printf '%s' "$ARRIVAL_SOURCE"
}

# The source file at a commit, renamed.
renamed_blob() { # pin src
  git -C "$(source_repo)" show "$1:$2" | rename
}

is_executable_in_source() { # pin src
  [ "$(git -C "$(source_repo)" ls-tree "$1" -- "$2" | cut -c1-6)" = 100755 ]
}

manifest_path() { # name
  local m="$ARRIVAL_DIR/manifests/$1.list"
  [ -f "$m" ] || die "no manifest $1"
  printf '%s' "$m"
}
