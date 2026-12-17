#!/usr/bin/env bash
# Proves provision/ without an account: validates, tests with mocked providers, and checks
# the cloud-init template. Needs tofu, cloud-init, jq and nix-instantiate on PATH and the public
# plugin registry; creates nothing and calls no provider API.
set -euo pipefail
cd "$(dirname "$0")"

./check-pins.sh

# The pin check must refuse a pin released today.
young=$(mktemp)
rendered=$(mktemp)
scratch=$(mktemp -d)
trap 'rm -rf "$young" "$rendered" "$scratch"' EXIT
jq --arg today "$(date -u +%F)" '.[0].released = $today' pins.json >"$young"
if ./check-pins.sh "$young" 2>/dev/null; then
  echo "check-pins.sh accepted a pin released today" >&2
  exit 1
fi
# ...and a provider that versions.tf uses without a pin.
jq 'map(select(.name != "vultr"))' pins.json >"$young"
if ./check-pins.sh "$young" 2>/dev/null; then
  echo "check-pins.sh accepted a provider with no pin" >&2
  exit 1
fi
# ...whatever form its source takes (a hyphen, a registry host): the script reads versions.tf
# beside itself, so run a copy next to a versions.tf that adds such a provider.
cp check-pins.sh pins.json "$scratch/"
{ cat versions.tf; echo 'source = "registry.opentofu.org/hashicorp/google-beta"'; } >"$scratch/versions.tf"
if "$scratch/check-pins.sh" 2>/dev/null; then
  echo "check-pins.sh missed a provider with a registry host and a hyphen in its source" >&2
  exit 1
fi

# The state encryption needs a passphrase to load the configuration; this one protects nothing.
export TF_VAR_state_passphrase="check-only-passphrase"

tofu init -backend=false -input=false
tofu validate
tofu test

# Data sources (the network, the image, the Cloudflare zones and the tunnel token) are only looked up: the managed resources are exactly these six.
managed=$(tofu graph | grep -o '"\[root\] [a-z_0-9]*\.[a-z_0-9]*' | sed 's/^"\[root\] //' | grep -Ev '^(local|output|var|data|provider)\.' | LC_ALL=C sort -u || true)
expected=$'cloudflare_dns_record.public\ncloudflare_zero_trust_tunnel_cloudflared.public\ncloudflare_zero_trust_tunnel_cloudflared_config.public\ntailscale_service.private\ntailscale_tailnet_key.join\nvultr_instance.server'
if [ "$managed" != "$expected" ]; then
  echo "managed resources differ from the expected six:" >&2
  echo "$managed" >&2
  exit 1
fi

# cloud-init: render with a fixture, check it against the schema, and look at what it holds.
echo 'jsonencode(templatefile("cloud-init.yaml.tftpl", jsondecode(file("tests/cloud-init-args.json"))))' |
  tofu console -no-color | jq -r . | jq -r . >"$rendered"
cloud-init schema --config-file "$rendered"
if [ "$(grep -c 'tskey-' "$rendered")" != 1 ]; then
  echo "user_data must hold the Tailscale key once and no other secret" >&2
  exit 1
fi
if grep -Eiq 'passphrase|api[_-]?(key|token)|OP_SERVICE_ACCOUNT_TOKEN|tunnel[_-]?(token|secret)' "$rendered"; then
  echo "user_data mentions a secret it must not hold" >&2
  exit 1
fi
# Comments excluded: they say what the file leaves out. Captured first, so an early-exiting
# grep cannot kill the one before it under pipefail.
code=$(grep -v '^ *#' "$rendered" || true)
if grep -Eiq 'podman|sysctl|apparmor' <<<"$code"; then
  echo "cloud-init must leave the distribution's Podman, sysctl and AppArmor alone" >&2
  exit 1
fi
if ! grep -q 'policy drop;' "$rendered" || [ "$(grep -c 'iifname' "$rendered")" != 1 ] || ! grep -q 'iifname "tailscale0" accept' "$rendered"; then
  echo "the firewall must default to drop and admit only the tailnet interface" >&2
  exit 1
fi
if ! grep -q '^ssh_pwauth: false$' "$rendered" || ! grep -q '^disable_root: true$' "$rendered" ||
  ! grep -q '^ *PermitRootLogin no$' "$rendered" || ! grep -q '^ *PasswordAuthentication no$' "$rendered"; then
  echo "the server must refuse SSH passwords and root login, in cloud-init and in sshd" >&2
  exit 1
fi
if ! grep -q 'apt-mark hold tailscale' <<<"$code"; then
  echo "the pinned Tailscale package must be held against upgrades" >&2
  exit 1
fi
# The local.nix staged for `drydock`: it must parse and give the platform user the server role.
staged=$scratch/local.nix
awk '/path: \/etc\/drydock\/local.nix.staged/ {f=1; next} f && /content: \|/ {c=1; next} c && /^      / {sub(/^      /, ""); print; next} c {exit}' "$rendered" >"$staged"
nix-instantiate --parse "$staged" >/dev/null
if ! grep -q '^  drydock\.roles = \[ "server" \];$' "$staged"; then
  echo "the staged local.nix must give drydock the server role" >&2
  exit 1
fi
