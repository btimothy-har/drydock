#!/usr/bin/env bash
# The server program as a release carries it: a static musl build for one Linux CPU, named as a
# server downloads it. The container check and the release build both run this, so what is
# tested is what is released.
#
#   dev/build-server.sh <x86_64|aarch64> <folder>   build it into <folder>
#   dev/build-server.sh --asset <x86_64|aarch64>    print the file name only
set -euo pipefail

asset() {
  case "$1" in
    x86_64 | aarch64) echo "drydock-server-$1-linux" ;;
    *) echo "no server program for $1: x86_64 and aarch64 only" >&2; exit 2 ;;
  esac
}

if [ "${1:-}" = --asset ] && [ $# -eq 2 ]; then
  asset "$2"
  exit
fi
[ $# -eq 2 ] || { echo "usage: dev/build-server.sh <x86_64|aarch64> <folder> | --asset <cpu>" >&2; exit 2; }

cpu=$1
out=$2
name=$(asset "$cpu")
target="$cpu-unknown-linux-musl"
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

rustup target add "$target"
cargo build --release --locked --target "$target" --manifest-path "$root/crates/drydock-server/Cargo.toml"
mkdir -p "$out"
cp "$root/crates/drydock-server/target/$target/release/drydock-server" "$out/$name"
file "$out/$name" | grep -Eq "statically linked|static-pie linked"
