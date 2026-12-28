#!/bin/bash
# Makes the image of system.sh: Ubuntu as first boot leaves it, with Tailscale from its own
# repository at the version before the one that is pinned, and with packages that are behind.
#
# usage: system-setup.sh <the pinned version>
set -euo pipefail
new=$1
export DEBIAN_FRONTEND=noninteractive

# A container's image forbids packages to restart services; a server's does not.
rm -f /usr/sbin/policy-rc.d
apt-get -qq update
apt-get -qq install systemd systemd-sysv dbus-user-session libpam-systemd curl ca-certificates jq \
	unattended-upgrades nftables openssh-server >/dev/null 2>&1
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
# it, unless a file says that it is not with this version, or is not until tailscaled restarts.
cat >/opt/standins/tailscale <<'STANDIN'
#!/bin/sh
status=$(/usr/bin/tailscale status --json) || exit 1
version=$(echo "$status" | jq -r '.Version | split("-")[0]')
online=true
[ ! -e "/opt/tailnet/offline-$version" ] || online=false
[ ! -e /opt/tailnet/lost ] || online=false
echo "$status" | jq --argjson online "$online" '.BackendState = "Running" | .Self.Online = $online'
STANDIN
chmod 0755 /opt/standins/tailscale
for unit in drydock-system drydock-tailnet drydock-tailnet-late; do
	mkdir -p "/etc/systemd/system/$unit.service.d"
	printf '[Service]\nEnvironment=PATH=/opt/standins:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nEnvironment=DRYDOCK_TAILSCALE_CHECK_WAIT=%s\n' \
		"$([ "$unit" = drydock-system ] && echo 60 || echo 3)" >"/etc/systemd/system/$unit.service.d/standins.conf"
done
mkdir -p /etc/systemd/system/tailscaled.service.d
printf '[Service]\nExecStartPost=rm -f /opt/tailnet/lost\n' >/etc/systemd/system/tailscaled.service.d/lost.conf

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

# A package that keeps dpkg busy until /opt/released is there.
mkdir -p /tmp/slow/DEBIAN
printf 'Package: drydock-slow\nVersion: 1\nArchitecture: all\nMaintainer: nobody\nDescription: takes its time\n' >/tmp/slow/DEBIAN/control
printf '#!/bin/sh\ntouch /opt/busy\nuntil [ -e /opt/released ]; do sleep 0.2; done\n' >/tmp/slow/DEBIAN/postinst
chmod 0755 /tmp/slow/DEBIAN/postinst
dpkg-deb --build /tmp/slow /opt/slow.deb >/dev/null

# A package that depends on one that no repository has.
mkdir -p /tmp/unmet/DEBIAN
printf 'Package: drydock-unmet\nVersion: 1\nArchitecture: all\nMaintainer: nobody\nDepends: drydock-nowhere\nDescription: lacks something\n' >/tmp/unmet/DEBIAN/control
dpkg-deb --build /tmp/unmet /opt/unmet.deb >/dev/null

# A repository of one package, which the image has at version 1 and the repository at 2, each with
# its own version of a file that was edited here. With /opt/stick-unpack the next unpack of
# version 2 never comes to its end.
mkdir -p /opt/repository
for version in 1 2; do
	folder=/tmp/behind-$version
	mkdir -p "$folder/DEBIAN" "$folder/etc"
	printf 'Package: drydock-behind\nVersion: %s\nArchitecture: all\nMaintainer: nobody\nDescription: has an update\n' "$version" >"$folder/DEBIAN/control"
	echo /etc/drydock-behind.conf >"$folder/DEBIAN/conffiles"
	echo "from version $version" >"$folder/etc/drydock-behind.conf"
	cat >"$folder/DEBIAN/postrm" <<'SCRIPT'
#!/bin/sh
if [ -e /opt/stick-unpack ]; then
	rm /opt/stick-unpack
	touch /opt/stuck
	sleep 1000
fi
SCRIPT
	# What an upgrade of the firewall can do.
	printf '#!/bin/sh\ntouch /opt/tailnet/lost\n' >"$folder/DEBIAN/postinst"
	chmod 0755 "$folder/DEBIAN/postrm" "$folder/DEBIAN/postinst"
	dpkg-deb --build "$folder" "/opt/repository/drydock-behind_${version}_all.deb" >/dev/null
done
dpkg -i /opt/repository/drydock-behind_1_all.deb >/dev/null
echo edited >/etc/drydock-behind.conf
# built <name> <version> [<more lines of its control file>]: into the repository's folder.
built() {
	local folder=/tmp/$1-$2
	mkdir -p "$folder/DEBIAN"
	printf 'Package: %s\nVersion: %s\nArchitecture: all\nMaintainer: nobody\n%bDescription: for a test\n' "$1" "$2" "${3-}" >"$folder/DEBIAN/control"
	dpkg-deb --build "$folder" "/opt/repository/$1_$2_all.deb" >/dev/null
}
# entry <name> <version>: as the repository's list has it.
entry() {
	local file=$1_$2_all.deb
	dpkg-deb --field "/opt/repository/$file"
	printf 'Filename: ./%s\nSize: %s\nSHA256: %s\n\n' "$file" "$(stat -c %s "/opt/repository/$file")" \
		"$(sha256sum "/opt/repository/$file" | cut -d' ' -f1)"
}
# Each new version of these two conflicts with the other's old one.
built drydock-one 1
built drydock-two 1
built drydock-one 2 'Conflicts: drydock-two (<< 2)\n'
built drydock-two 2 'Conflicts: drydock-one (<< 2)\n'
# With the second list, the package with an update has one that takes another's place.
built drydock-replaced 1
built drydock-behind 3 'Conflicts: drydock-replaced\nReplaces: drydock-replaced\n'
{ entry drydock-one 2; entry drydock-two 2; entry drydock-behind 2; } >/opt/repository/Packages
entry drydock-behind 3 >/opt/replacing-list
echo 'deb [trusted=yes] file:/opt/repository ./' >/etc/apt/sources.list.d/behind.list

# What an apply needs beside the program: the accounts, a stage, and a stand-in for Nix, which
# would build the accounts' tools.
useradd -m admin
useradd -m drydock
mkdir -p /var/lib/systemd/linger && touch /var/lib/systemd/linger/drydock
printf '#!/usr/sbin/nft -f\nflush ruleset\ntable inet drydock {\n\tchain input {\n\t\ttype filter hook input priority 0; policy accept;\n\t}\n}\n' >/etc/nftables.conf
systemctl enable nftables >/dev/null 2>&1
mkdir -p /nix/var/nix/profiles/default/bin /opt/tools /opt/containers /var/lib/drydock/stage/tree
echo '{}' >/opt/containers/registries.conf
echo '{}' >/opt/containers/policy.json
cat >/nix/var/nix/profiles/default/bin/nix <<'STANDIN'
#!/bin/sh
for last; do :; done
case $last in
*'#drydock-app') while [ $# -gt 0 ]; do [ "$1" = --profile ] && ln -sfn /opt/tools "$2"; shift; done ;;
*'#drydock-containers') echo /opt/containers ;;
esac
STANDIN
mv /opt/units /var/lib/drydock/stage/tree/units
# 1Password: each Environment has one secret, named after it.
cat >/opt/standins/op <<'STANDIN'
#!/bin/sh
[ -n "$OP_SERVICE_ACCOUNT_TOKEN" ] || exit 1
case "$*" in
"service-account ratelimit") echo 'account    read_write    1000     0       1000         23 hours from now' ;;
"environment secret list "*) echo "[{\"name\":\"KEY\",\"value\":\"of-$4\",\"concealed\":true}]" ;;
*) exit 2 ;;
esac
STANDIN
chmod 0755 /opt/standins/op
cat >/var/lib/drydock/stage/tree/setup.sh <<'STANDIN'
#!/bin/sh
mkdir -p "$HOME/.nix-profile/bin"
cp /opt/standins/op "$HOME/.nix-profile/bin/op"
STANDIN
chmod 0755 /nix/var/nix/profiles/default/bin/nix /var/lib/drydock/stage/tree/setup.sh
echo 0123456789abcdef0123456789abcdef01234567 >/var/lib/drydock/stage/COMMIT
