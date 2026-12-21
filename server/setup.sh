#!/bin/bash
# Switches the profile of the user running it to what this tree describes. Run as `drydock` by
# `drydock-server apply`, with only HOME, USER, LOGNAME and PATH set.
set -euo pipefail

case "$(uname -sm)" in
  "Linux aarch64") system=aarch64-linux ;;
  "Linux x86_64") system=x86_64-linux ;;
  *) echo "setup.sh: a drydock server is Linux on aarch64 or x86_64, not $(uname -sm)" >&2; exit 1 ;;
esac

tree=$(cd "$(dirname "$0")" && pwd)
# The tree is read-only here and its lock is complete: a stale lock must fail, not be written.
nix run --no-update-lock-file "path:$tree#home-manager" -- switch --no-update-lock-file --flake "path:$tree#drydock@$system" -b backup
