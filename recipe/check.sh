#!/usr/bin/env bash
# Proves recipe/server/ and recipe/volume/ without an account: validates, tests with mocked
# providers, and checks the cloud-init template. Needs tofu, cloud-init and jq on PATH and the public
# plugin registry; creates nothing and calls no provider API.
set -euo pipefail
cd "$(dirname "$0")"

./check-pins.sh

# The pin check must refuse a pin released today.
young=$(mktemp)
rendered=$(mktemp)
scratch=$(mktemp -d)
trap 'rm -rf "$young" "$rendered" "$scratch"' EXIT
jq --arg today "$(date -u +%F)" '.[0].released = $today' server/pins.json >"$young"
if ./check-pins.sh "$young" 2>/dev/null; then
  echo "check-pins.sh accepted a pin released today" >&2
  exit 1
fi
# ...and a provider that versions.tf uses without a pin.
jq 'map(select(.name != "vultr"))' server/pins.json >"$young"
if ./check-pins.sh "$young" 2>/dev/null; then
  echo "check-pins.sh accepted a provider with no pin" >&2
  exit 1
fi
# ...whatever form its source takes (a hyphen, a registry host): the script reads server/versions.tf
# beside itself, so run a copy next to a versions.tf that adds such a provider.
mkdir "$scratch/server"
cp check-pins.sh "$scratch/"
cp server/pins.json "$scratch/server/"
{ cat server/versions.tf; echo 'source = "registry.opentofu.org/hashicorp/google-beta"'; } >"$scratch/server/versions.tf"
if "$scratch/check-pins.sh" 2>/dev/null; then
  echo "check-pins.sh missed a provider with a registry host and a hyphen in its source" >&2
  exit 1
fi

# The volume's description is held to the same pins: its own, refused when young or missing.
volume=$PWD/volume
./check-pins.sh "$volume/pins.json" "$volume/versions.tf"
jq --arg today "$(date -u +%F)" '.[0].released = $today' "$volume/pins.json" >"$young"
if ./check-pins.sh "$young" "$volume/versions.tf" 2>/dev/null; then
  echo "check-pins.sh accepted a volume pin released today" >&2
  exit 1
fi
jq '.[0].name = "other"' "$volume/pins.json" >"$young"
if ./check-pins.sh "$young" "$volume/versions.tf" 2>/dev/null; then
  echo "check-pins.sh accepted a volume provider with no pin" >&2
  exit 1
fi

cd server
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

# The volume's description: valid, tested with the provider mocked, and one managed resource.
(
  cd "$volume"
  tofu init -backend=false -input=false
  tofu validate
  tofu test
  managed=$(tofu graph | grep -o '"\[root\] [a-z_0-9]*\.[a-z_0-9]*' | sed 's/^"\[root\] //' | grep -Ev '^(local|output|var|data|provider)\.' | LC_ALL=C sort -u || true)
  if [ "$managed" != "vultr_block_storage.volume" ]; then
    echo "the volume's managed resources differ from the one expected" >&2
    exit 1
  fi
)

# cloud-init: render with a fixture, check it against the schema, and look at what it holds.
echo 'jsonencode(templatefile("cloud-init.yaml.tftpl", jsondecode(file("tests/cloud-init-args.json"))))' |
  tofu console -no-color | jq -r . | jq -r . >"$rendered"
cloud-init schema --config-file "$rendered"
if [ "$(grep -c 'tskey-' "$rendered")" != 1 ]; then
  echo "user_data must hold the Tailscale key once and no other secret" >&2
  exit 1
fi
if grep -Eiq 'api[_-]?(key|token)|OP_SERVICE_ACCOUNT_TOKEN|tunnel[_-]?(token|secret)' "$rendered"; then
  echo "user_data mentions a secret it must not hold" >&2
  exit 1
fi
# Comments excluded, so that a word in one cannot satisfy a check. Captured first, so an
# early-exiting grep cannot kill the one before it under pipefail.
code=$(grep -v '^ *#' "$rendered" || true)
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
# The tailnet connection must be opened after the firewall is up: a connection opened before its
# rules is dropped by them, and tailscaled does not redial it. The check itself is shown to refuse
# the code without the restart and with the restart before the firewall.
restart_follows_firewall() {
  awk '/systemctl enable --now nftables$/ { up = 1 } /systemctl restart tailscaled$/ && up { found = 1 } END { exit !found }' <<<"$1"
}
if ! restart_follows_firewall "$code"; then
  echo "tailscaled must be restarted after the firewall is up" >&2
  exit 1
fi
without=$(grep -v 'systemctl restart tailscaled' <<<"$code")
first=$({ grep 'systemctl restart tailscaled' <<<"$code"; echo "$without"; })
if restart_follows_firewall "$without" || restart_follows_firewall "$first"; then
  echo "the restart check accepted code with no restart, or a restart before the firewall" >&2
  exit 1
fi
