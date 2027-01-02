#!/usr/bin/env bash
# Shows what the mocked tests cannot, with the real Vultr provider against a stand-in for Vultr's
# API inside a container: a server made when the network was looked up by description alone has
# no change planned once its region is looked at too, with one network of that description or two,
# and a server in each region joins that region's network. Run it by hand after a change of the
# lookup or of the provider. It needs podman or docker, and the network for OpenTofu and the
# providers; it reaches no account.
set -euo pipefail

if [[ ${1:-} != --inside ]]; then
  engine=$(command -v podman || command -v docker) || { echo "$0: needs podman or docker" >&2; exit 2; }
  here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
  # Ubuntu 26.04, by digest so every run has the same image.
  image=docker.io/library/ubuntu@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd
  exec "$engine" run --rm --add-host api.vultr.com:127.0.0.1 --volume "$here/../../..:/recipe:ro" \
    "$image" /recipe/server/tests/lookup/run.sh --inside
fi

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq >/dev/null
apt-get install -qq -y ca-certificates curl openssl python3 unzip >/dev/null 2>&1
version=1.13.10
asset=tofu_${version}_linux_$(dpkg --print-architecture).zip
releases=https://github.com/opentofu/opentofu/releases/download/v$version
cd /tmp
curl -fsSL -O "$releases/$asset" -O "$releases/tofu_${version}_SHA256SUMS"
grep " $asset\$" "tofu_${version}_SHA256SUMS" | sha256sum -c - >/dev/null
unzip -q "$asset" tofu -d /usr/local/bin

# The server's description without what touches no lookup: the tailnet key and the user data.
mkdir server
cp /recipe/server/{versions.tf,variables.tf,pins.json,.terraform.lock.hcl} server/
python3 - <<'PY'
text = open("/recipe/server/main.tf").read()
start = text.index('# One use, joins pre-authorized')
end = text.index('resource "vultr_instance"')
text = text[:start] + text[end:text.index('  # user_data only matters')] + "}\n"
open("server/main.tf", "w").write(text)
PY
cd server
tofu init -input=false -no-color >/dev/null

openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=api.vultr.com \
  -addext subjectAltName=DNS:api.vultr.com -keyout /tmp/key.pem -out /tmp/cert.pem 2>/dev/null
export SSL_CERT_FILE=/tmp/cert.pem VULTR_API_KEY=example
export TF_VAR_server_name=test1 TF_VAR_plan=vc2-1c-2gb TF_VAR_os_name="Example OS"
export TF_VAR_network_description=servers TF_VAR_tailscale_tag=tag:example
export TF_VAR_admin_ssh_public_key="ssh-ed25519 AAAAexample admin@example"

vultr=
serve() {
  [[ -z $vultr ]] || { kill "$vultr" && wait "$vultr" 2>/dev/null || true; }
  python3 /recipe/server/tests/lookup/fake_vultr.py "$@" >>/tmp/vultr.log &
  vultr=$!
  for _ in $(seq 50); do
    curl -s --cacert /tmp/cert.pem https://api.vultr.com/v2/os >/dev/null && return
    sleep 0.2
  done
  echo "the stand-in for Vultr did not start" >&2
  exit 1
}
fail() {
  echo "FAIL: $1" >&2
  cat /tmp/vultr.log >&2
  exit 1
}
unchanged() { tofu plan -detailed-exitcode -input=false -no-color -var region=sgp >/tmp/plan.log || { cat /tmp/plan.log >&2; fail "$1"; }; }

serve sgp
tofu apply -auto-approve -input=false -no-color -var region=sgp -var network_by_region=false >/dev/null
grep -qx "server in sgp on net-sgp" /tmp/vultr.log || fail "the server was not made on the network"
unchanged "a change is planned for a server that exists, with one network"
serve sgp ewr
unchanged "a change is planned for a server that exists, with two networks"
echo "ok: no change for a server that exists"
if tofu plan -input=false -no-color -var region=sgp -var network_by_region=false >/tmp/plan.log 2>&1; then
  fail "two networks were not told apart by the region alone"
fi
grep -q "too many results" /tmp/plan.log || fail "the description alone failed for another reason"

rm terraform.tfstate
tofu apply -auto-approve -input=false -no-color -var region=ewr >/dev/null
grep -qx "server in ewr on net-ewr" /tmp/vultr.log || fail "the server in ewr did not join ewr's network"
echo "ok: a server in each region joins its own network"
