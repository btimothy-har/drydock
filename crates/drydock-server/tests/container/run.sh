#!/bin/bash
# Runs scenario.sh as root in a clean Ubuntu container with no network, against the built
# drydock-server given as the first argument (e.g. result/bin/drydock-server) and the built openssh
# as the second (its sshd is asked what it reads). The host's /nix is mounted read-only so the
# tools run from their store paths; the folders Nix keeps its garbage-collector roots and its
# profiles in are fresh ones, so the host's are never touched (the scenario puts a stand-in
# nix in the default profile).
set -euo pipefail

# Ubuntu 26.04, by digest so every run has the same image.
image=docker.io/library/ubuntu@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd

[ $# -eq 2 ] || { echo "usage: $0 <the built drydock-server> <the built openssh>" >&2; exit 2; }
engine=$(command -v docker || command -v podman) || { echo "$0: needs docker or podman" >&2; exit 2; }
server=$(readlink -f "$1")
openssh=$(readlink -f "$2")
case $server in
/nix/store/*/bin/drydock-server) ;;
*) echo "$0: $1 is not a drydock-server in /nix/store" >&2; exit 2 ;;
esac
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)

exec "$engine" run --rm --network none \
	--volume /nix:/nix:ro \
	--tmpfs /nix/var/nix/gcroots:rw,mode=755 \
	--tmpfs /nix/var/nix/profiles:rw,mode=755 \
	--volume "$repo:/src:ro" \
	"$image" /src/crates/drydock-server/tests/container/scenario.sh "$server" "$openssh"
