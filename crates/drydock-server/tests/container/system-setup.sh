#!/bin/bash
# Makes the image of system.sh: Ubuntu with systemd and Tailscale, installed from its own
# repository and held as first boot does it, at the version before the one that is pinned.
#
# usage: system-setup.sh <the pinned version>
set -euo pipefail
new=$1
export DEBIAN_FRONTEND=noninteractive

# A container's image forbids packages to restart services; a server's does not.
rm -f /usr/sbin/policy-rc.d
apt-get -qq update
apt-get -qq install systemd systemd-sysv dbus curl ca-certificates jq >/dev/null 2>&1
# The container's own name service and network stay.
systemctl mask systemd-resolved systemd-networkd >/dev/null 2>&1
# shellcheck source=/dev/null
. /etc/os-release
from=https://pkgs.tailscale.com/stable/ubuntu/$VERSION_CODENAME
curl -fsSL "$from.noarmor.gpg" -o /usr/share/keyrings/tailscale-archive-keyring.gpg
curl -fsSL "$from.tailscale-keyring.list" -o /etc/apt/sources.list.d/tailscale.list
apt-get -qq update
apt-cache madison tailscale | awk '{ print $3 }' >/tmp/versions
grep -x -A1 "$new" /tmp/versions | tail -1 >/opt/old-version
grep -x -A2 "$new" /tmp/versions | tail -1 >/opt/older-version
apt-get -qq install "tailscale=$(cat /opt/old-version)" >/dev/null 2>&1
apt-mark hold tailscale
# No device, and nothing sent to Tailscale: this one never logs in.
sed -i 's/^FLAGS=.*/FLAGS="--tun=userspace-networking --no-logs-no-support"/' /etc/default/tailscaled

mkdir -p /nix/store/a-drydock-server/bin /nix/var/nix/gcroots /opt/tailnet /opt/standins
mv /opt/drydock-server /nix/store/a-drydock-server/bin/
chmod 0755 /nix/store/a-drydock-server/bin/drydock-server
ln -s /nix/store/a-drydock-server /opt/tool

# What the running tailscaled says, its version above all, but for the tailnet: the server is on
# it, unless a file says that it is not with this version.
cat >/opt/standins/tailscale <<'STANDIN'
#!/bin/sh
status=$(/usr/bin/tailscale status --json) || exit 1
version=$(echo "$status" | jq -r '.Version | split("-")[0]')
online=true
[ ! -e "/opt/tailnet/offline-$version" ] || online=false
echo "$status" | jq --argjson online "$online" '.BackendState = "Running" | .Self.Online = $online'
STANDIN
chmod 0755 /opt/standins/tailscale
mkdir -p /etc/systemd/system/drydock-system.service.d
printf '[Service]\nEnvironment=PATH=/opt/standins:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n' \
	>/etc/systemd/system/drydock-system.service.d/standins.conf

# Tailscale's package calls this to restart tailscaled, once it is unpacked. With /opt/stick it
# never comes back, once.
mv /usr/bin/deb-systemd-invoke /usr/bin/deb-systemd-invoke.real
cat >/usr/bin/deb-systemd-invoke <<'STANDIN'
#!/bin/sh
if [ -e /opt/stick ]; then
	rm /opt/stick
	touch /opt/stuck
	sleep 1000
fi
exec /usr/bin/deb-systemd-invoke.real "$@"
STANDIN
chmod 0755 /usr/bin/deb-systemd-invoke

# A package that keeps dpkg busy for a while.
mkdir -p /tmp/slow/DEBIAN
printf 'Package: drydock-slow\nVersion: 1\nArchitecture: all\nMaintainer: nobody\nDescription: takes its time\n' >/tmp/slow/DEBIAN/control
printf '#!/bin/sh\ntouch /opt/busy\nsleep 12\n' >/tmp/slow/DEBIAN/postinst
chmod 0755 /tmp/slow/DEBIAN/postinst
dpkg-deb --build /tmp/slow /opt/slow.deb >/dev/null
