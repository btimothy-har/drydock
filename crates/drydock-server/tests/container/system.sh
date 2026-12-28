#!/bin/bash
# The update of the system under a real systemd, with the real packages and machines that are cut
# off: only what the tailnet answers is a stand-in. Each case is a container, and eight run side by side.
#
# usage: system.sh <a static drydock-server>    (needs podman, jq and the network)
#
# The cases, and what they use, are called by name.
# shellcheck disable=SC2317,SC2329
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <a static drydock-server>" >&2; exit 2; }
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# In the first, packages are behind; in the second only Tailscale is.
behind=localhost/drydock-system-behind
image_name=localhost/drydock-system-scenario
prefix=drydock-system-$$
work=$(mktemp -d)
# The program in the image.
tool=/opt/tool/bin/drydock-server

# The version drydock pins; the image has the one before it in Tailscale's repository.
new=$(jq -r '.[] | select(.name == "tailscale_package") | .version' "$here/../../../../recipe/server/pins.json")
ubuntu=$(sed -n 's/^image=//p' "$here/run.sh")

cleanup() {
	podman ps -aq --filter "name=^$prefix-" | xargs podman rm -f -t 0 >/dev/null 2>&1 || true
	rm -rf "$work"
}
trap cleanup EXIT

cp "$1" "$work/drydock-server"
cp "$here/system-setup.sh" "$work/setup.sh"
cp -R "$here/../../../../server/units" "$work/units"
printf 'FROM %s\nCOPY drydock-server setup.sh /opt/\nCOPY units /opt/units\nRUN bash /opt/setup.sh %s\nCMD ["/sbin/init"]\n' "$ubuntu" "$new" \
	>"$work/Containerfile"
podman build -q -t "$behind" -f "$work/Containerfile" "$work" >/dev/null
printf 'FROM %s\nRUN apt-get -qq update && DEBIAN_FRONTEND=noninteractive apt-get -qq -y --with-new-pkgs -o DPkg::Options::=--force-confold upgrade >/dev/null 2>&1\n' "$behind" \
	>"$work/Containerfile"
podman build -q -t "$image_name" -f "$work/Containerfile" "$work" >/dev/null
old=$(podman run --rm "$image_name" cat /opt/old-version)
older=$(podman run --rm "$image_name" cat /opt/older-version)

# podman, again when it could not be reached: on a Mac it is a login to a virtual machine, which
# refuses some of many at once. 125 is podman's own failure, not the command's.
pod() {
	local tries status
	for tries in 1 2 3 4 5; do
		status=0
		podman "$@" || status=$?
		[ "$status" = 125 ] || return "$status"
		sleep "$tries"
	done
	return "$status"
}
fail() {
	echo "FAIL: $name: $1" >&2
	shift
	[ $# -eq 0 ] || printf '%s\n' "$@" >&2
	pod exec "$box" journalctl -u drydock-system --no-pager -n 30 >&2 || true
	# Whether the server hangs, or the machine is slow.
	pod exec "$box" sh -c 'cat /proc/loadavg /proc/pressure/io; ps -eo etime,stat,args | grep -E "dpkg|apt|drydock-server"' >&2 || true
	exit 1
}
# same <what> <expected> <actual>
same() { [ "$2" = "$3" ] || fail "$1" "--- expected" "$2" "--- actual" "$3"; }
inside() { pod exec "$box" "$@"; }
# As drydock's own call over ssh: root, under the server's lock.
start_step() { inside flock -n -E 99 /run/drydock-stage.lock "$tool" system start "$1" >/dev/null; }
keep() { inside "$tool" system keep "$1"; }
# refused <version> <why>: a word for it is not taken, the server says why, and the step stands
# where it stood.
refused() {
	local before said
	before=$(field stage)
	if said=$(keep "$1" 2>&1); then fail "the word for $1 is taken" "$said"; fi
	same "what the server says to the word for $1" "drydock-server: tailscale $1 is not kept: $2" "$(grep ^drydock-server: <<<"$said")"
	same "the step after a word that does not count" "$before" "$(field stage)"
}
field() { inside "$tool" system status | jq -r ".tailscale.$1"; }
packages_field() { inside "$tool" system status | jq -r ".ubuntu.$1"; }
# wait_for <what> <seconds> <command...>
wait_for() {
	local what=$1 until=$((SECONDS + $2))
	shift 2
	until "$@" >/dev/null 2>&1; do
		[ "$SECONDS" -lt "$until" ] || fail "waited in vain for $what" "$(inside "$tool" system status || true)"
		sleep 1
	done
}
update_until_it_waits() {
	start_step "$new"
	wait_for "the wait for the word" 240 stage_is waiting
}
why_names() { [[ $(field why) == "Tailscale $1 could not be downloaded:"* ]]; }
stage_is() { [ "$(field stage)" = "$1" ]; }
ended() { case $(field stage) in updated | unchanged | newer | restored | failed) ;; *) return 1 ;; esac; }
unit_quiet() { ! inside systemctl is-active --quiet drydock-system.service; }
boot() {
	pod start "$box" >/dev/null
	wait_for "systemd" 60 inside systemctl is-active multi-user.target
}
cut_off() { pod kill -s KILL "$box" >/dev/null; }
# waits <check> <word>: what the check and the wait for the word may take, in seconds.
waits() {
	inside sh -c "printf '[Service]\nEnvironment=DRYDOCK_TAILSCALE_CHECK_WAIT=$1 DRYDOCK_TAILSCALE_WORD_WAIT=$2\n' >/etc/systemd/system/drydock-system.service.d/waits.conf; systemctl daemon-reload"
}
no_repository() { inside sh -c 'echo "127.0.0.1 pkgs.tailscale.com" >>/etc/hosts'; }
# The next install stops for good in the middle: unpacked, and not configured.
stick_next_install() { inside touch /opt/stick; }
stuck() { inside test -e /opt/stuck; }
# package <name>: its status and version, as dpkg has them.
package() { inside dpkg-query --show "--showformat=\${db:Status-Status} \${Version}" "$1"; }
running() { inside /usr/bin/tailscale status --json | jq -r '.Version | split("-")[0]'; }
# is <stage> <version>: the step ended so, dpkg has the version whole and held, and it runs.
is() {
	wait_for "the end of the step" 240 ended
	wait_for "the end of the unit" 20 unit_quiet
	same "the end" "$1 installed $2 tailscale $2" "$(field stage) $(package tailscale) $(inside apt-mark showhold) $(running)"
	same "dpkg has nothing half done" "" "$(inside dpkg --audit)"
	same "no package is left behind" "no" "$(inside sh -c '[ -e /var/lib/drydock/system/packages ] && echo yes || echo no')"
}
no_word="drydock did not log in again within"

case_word() {
	update_until_it_waits
	refused "$older" "the server updates it to $new"
	same "a restart while the server waits finds the lock taken" 99 "$(restart_machine || echo $?)"
	keep "$new" >/dev/null
	is updated "$new"
	same "from which version" "$old" "$(field from)"
	start_step "$new"
	wait_for "the second step" 60 stage_is unchanged
	is unchanged "$new"
}

# As drydock's own call over ssh: root, under the server's lock.
restart_machine() { inside flock -n -E 99 /run/drydock-stage.lock systemctl reboot; }
due() { inside "$tool" system status | jq -c '[.restart.due, .restart.packages]'; }
as_alpha() {
	# shellcheck disable=SC2016 # The variables are the inner shell's.
	inside sh -c 'exec runuser -u app-alpha -- env HOME=/home/app-alpha XDG_RUNTIME_DIR=/run/user/$(id -u app-alpha) "$@"' sh "$@"
}
# What the app's service, up since this start, read of its secrets.
served() { [ "$(as_alpha cat /run/user/"$(inside id -u app-alpha)"/served 2>/dev/null)" = "KEY=of-envalpha" ]; }

case_restart() {
	apply '{"alpha":{"login_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIalphaalphaalphaalphaalphaalphaalphaalpha alpha","port":18080,"private":null,"environment":"envalpha","environment_token":"made-up-token"}}'
	wait_for "the app's own systemd" 60 as_alpha systemctl --user is-active default.target
	pod exec -i "$box" tee /etc/systemd/user/web.service >/dev/null <<'UNIT'
[Unit]
Description=an app
[Service]
ExecStart=sh -c 'until cp /run/drydock/secrets/app-alpha/secrets.env %t/served; do sleep 1; done; exec sleep infinity'
[Install]
WantedBy=default.target
UNIT
	as_alpha systemctl --user daemon-reload
	as_alpha systemctl --user enable --now web.service 2>/dev/null
	wait_for "the app with its secrets" 60 served
	same "no restart is due" '[false,[]]' "$(due)"
	# As the packages do that need one.
	inside sh -c 'echo "*** System restart required ***" >/run/reboot-required; echo libc6 >/run/reboot-required.pkgs'
	same "the restart is due" '[true,["libc6"]]' "$(due)"
	restart_machine || true
	timeout 90 podman wait "$box" >/dev/null || fail "the machine did not go down"
	boot
	same "no restart is due after it" '[false,[]]' "$(due)"
	wait_for "the app with its secrets after the restart" 60 served
	same "the app's service" active "$(as_alpha systemctl --user is-active web.service)"
}

# The caller dies at once, and nobody comes back.
case_no_word() {
	waits 60 8
	inside sh -c "flock -n /run/drydock-stage.lock $tool system start $new; kill -9 \$\$" >/dev/null 2>&1 || true
	wait_for "the wait for the word" 240 stage_is waiting
	no_repository
	is restored "$old"
	same "why" "$no_word 8 seconds" "$(field why)"
	refused "$new" "the version before it is put back"
	is restored "$old"
}

case_off_the_tailnet() {
	waits 25 60
	inside touch "/opt/tailnet/offline-$new"
	start_step "$new"
	wait_for "the check" 240 stage_is checking
	no_repository
	refused "$new" "the server does not wait for the word yet"
	is restored "$old"
	same "why" "the server was not back on the tailnet with $new within 25 seconds: tailscaled says it is offline" "$(field why)"
}

case_cut_in_the_install() {
	stick_next_install
	start_step "$new"
	wait_for "the install" 240 stuck
	same "the cut finds the new version half installed" "half-configured $new" "$(package tailscale)"
	no_repository
	cut_off
	boot
	is restored "$old"
	same "why" "the server stopped during the install" "$(field why)"
}

case_cut_in_the_check() {
	waits 15 60
	inside touch "/opt/tailnet/offline-$new"
	start_step "$new"
	wait_for "the check" 240 stage_is checking
	cut_off
	boot
	is restored "$old"
}

case_cut_in_the_wait() {
	waits 60 40
	update_until_it_waits
	cut_off
	boot
	same "the server goes on waiting after its start" "waiting" "$(field stage)"
	is restored "$old"
	same "why" "$no_word 40 seconds" "$(field why)"
}

case_cut_while_the_old_one_is_put_back() {
	waits 60 20
	update_until_it_waits
	stick_next_install
	wait_for "the install of the old version" 60 stuck
	cut_off
	boot
	is restored "$old"
	same "why" "$no_word 20 seconds" "$(field why)"
}

# Another dpkg that holds the lock until `release`: it installs a package whose script waits.
busy_dpkg() {
	inside rm -f /opt/busy /opt/released
	pod exec -d "$box" dpkg -i /opt/slow.deb >/dev/null
	wait_for "the other dpkg" 20 inside test -e /opt/busy
}
release() { inside touch /opt/released; }

case_taken_lock() {
	waits 60 20
	busy_dpkg
	start_step "$new"
	sleep 4
	same "the step waits for the lock before the update" "preparing" "$(field stage)"
	release
	wait_for "the wait for the word" 240 stage_is waiting
	busy_dpkg
	wait_for "the way back" 60 stage_is restoring
	sleep 3
	same "the new version is there while the lock is taken" "restoring installed $new" "$(field stage) $(package tailscale)"
	release
	is restored "$old"
}

case_dpkg_cut_off_before() {
	busy_dpkg
	cut_off
	boot
	same "another package is half installed" "half-configured 1" "$(package drydock-slow)"
	release
	update_until_it_waits
	keep "$new" >/dev/null
	is updated "$new"
	same "the other package is whole" "installed 1" "$(package drydock-slow)"
}

case_nothing_touched() {
	local started
	waits 8 60
	started=$(tailscaled_started)
	start_step "$older"
	is newer "$old"
	start_step 999.0.0
	is failed "$old"
	same "why, without the new package" "Tailscale 999.0.0 could not be downloaded" "$(field why | cut -d: -f1)"
	no_repository
	start_step "$new"
	wait_for "the step without the repository" 60 why_names "$old"
	is failed "$old"
	same "tailscaled ran on all the while" "$started" "$(tailscaled_started)"
}

# With no rights of its own.
list() { inside runuser -u admin -- "$tool" system packages; }
apt_files() { inside sh -c 'find /var/lib/apt /var/lib/dpkg /var/cache/apt -type f -exec sha256sum {} + | sort | sha256sum; ls -A /tmp'; }
settings() { inside sh -c 'set -e; sha256sum /etc/nftables.conf /etc/ssh/sshd_config.d/10-drydock.conf; cat /etc/drydock-behind.conf'; }
names() { inside dpkg-query --show "--showformat=\${binary:Package}\n" | sort; }
# apply [<the apps>]
apply() {
	local said apps='{}'
	[ $# -eq 0 ] || apps=$1
	said=$(pod exec -i "$box" "$tool" apply --stage /var/lib/drydock/stage <<<"{\"version\":1,\"apps\":$apps,\"tunnel_token\":null,\"storage\":null}")
	same "nothing of the apply failed" "null" "$(jq .failed <<<"$said")" "$said"
}
packages_are() {
	wait_for "the end of the update" 240 ended
	same "the end of the packages" "$1 null" "$(packages_field stage) $(packages_field why)"
	same "nothing is left to update or repair" '[] false null' "$(list | jq -c '.packages, .unfinished, .stale' | paste -sd' ' -)"
	same "the package from the test's repository" "installed 2" "$(package drydock-behind)"
	same "dpkg has nothing half done" "" "$(inside dpkg --audit)"
}

case_packages_behind() {
	local before files names started
	waits 10 60
	apply
	files=$(apt_files)
	same "the list names what is behind, from fresh lists" '{"name":"drydock-behind","from":"1","to":"2"} false null' \
		"$(list | jq -c '(.packages[] | select(.name == "drydock-behind")), .unfinished, .stale' | paste -sd' ' -)"
	[ "$(list | jq '.packages | length')" -gt 1 ] || fail "none of Ubuntu's own packages is behind"
	same "root, as whom drydock asks, gets the same list" "$(list)" "$(inside "$tool" system packages)"
	same "a list changes no file of apt or dpkg and leaves none" "$files" "$(apt_files)"
	before=$(settings)
	names=$(names)
	started=$(tailscaled_started)
	start_step "$old"
	packages_are updated
	same "the server is on the tailnet again, which the packages took it off" "yes" "$(inside sh -c '[ -e /opt/tailnet/lost ] || echo yes')"
	[ "$(tailscaled_started)" -gt "$started" ] || fail "tailscaled is not restarted after the packages"
	same "drydock's settings, and a file edited on the server" "$before" "$(settings)"
	same "no package was removed" "" "$(comm -23 <(echo "$names") <(names))"
	start_step "$old"
	packages_are unchanged
	is unchanged "$old"
}

case_packages_cut_in_an_unpack() {
	waits 10 60
	inside touch /opt/stick-unpack
	start_step "$old"
	wait_for "the unpack" 240 stuck
	same "the cut finds a package half unpacked" "half-installed 1" "$(package drydock-behind)"
	cut_off
	boot
	packages_are updated
}

# After the cut, the repository has a version that takes another package's place.
case_packages_cut_and_replaced() {
	waits 10 60
	inside dpkg -i /opt/repository/drydock-replaced_1_all.deb >/dev/null
	inside touch /opt/stick-unpack
	start_step "$old"
	wait_for "the unpack" 240 stuck
	inside cp /opt/replacing-list /opt/repository/Packages
	cut_off
	boot
	wait_for "the end of the update" 240 ended
	wait_for "the end of the unit" 20 unit_quiet
	same "the end of the packages" "failed no package was updated, for the repair of drydock-behind, which was cut off in its unpack, would remove drydock-replaced" \
		"$(packages_field stage) $(packages_field why)"
	same "the other package is there" "installed 1" "$(package drydock-replaced)"
	inside dpkg --remove drydock-replaced >/dev/null
	start_step "$old"
	wait_for "the second update" 240 ended
	same "the end without the other package" "updated installed 3" "$(packages_field stage) $(package drydock-behind)"
}

# apt could update these two only by taking one out for a moment.
case_packages_in_conflict() {
	local blocking
	waits 10 60
	inside dpkg -i /opt/repository/drydock-one_1_all.deb /opt/repository/drydock-two_1_all.deb >/dev/null
	blocking=$(list | jq -r '.blocked_by | join(", ")')
	[[ $blocking =~ ^drydock-(one|two)$ ]] || fail "the list names none of the two" "$blocking"
	same "the list has nothing to update" "[]" "$(list | jq -c .packages)"
	start_step "$old"
	wait_for "the end of the update" 240 ended
	wait_for "the end of the unit" 20 unit_quiet
	same "the end of the packages" "failed no package was updated, for apt would have to remove $blocking, for good or for a moment" \
		"$(packages_field stage) $(packages_field why)"
	same "every package is as it was" "installed 1, installed 1, installed 1" \
		"$(package drydock-one), $(package drydock-two), $(package drydock-behind)"
}

# unmet_is <status>: with drydock-unmet in this state, an update removes and updates nothing.
unmet_is() {
	local before
	same "the package that lacks something" "$1 1" "$(package drydock-unmet)"
	same "the list names it" '["drydock-unmet"] []' "$(list | jq -c '.blocked_by, .packages' | paste -sd' ' -)"
	start_step "$old"
	wait_for "the end of the update" 240 ended
	wait_for "the end of the unit" 20 unit_quiet
	same "the end of the packages" "failed no package was updated, for apt would have to remove drydock-unmet, for good or for a moment" \
		"$(packages_field stage) $(packages_field why)"
	same "both packages are as they were" "$1 1, installed 1" "$(package drydock-unmet), $(package drydock-behind)"
	same "the status names it" '["drydock-unmet"]' "$(inside runuser -u admin -- "$tool" system status | jq -c .unmet)"
	before=$(inside dpkg-query --show)
	if inside unattended-upgrade >/dev/null 2>&1; then fail "Ubuntu's own daily run ends well"; fi
	same "Ubuntu's own daily run installs nothing" "$before" "$(inside dpkg-query --show)"
}

case_packages_unmet() {
	waits 10 60
	inside dpkg --force-depends -i /opt/unmet.deb >/dev/null 2>&1
	unmet_is installed
	if inside dpkg -i /opt/unmet.deb >/dev/null 2>&1; then fail "dpkg configures a package that lacks something"; fi
	unmet_is unpacked
	inside dpkg --remove drydock-unmet >/dev/null
	same "the status names none, and the Tailscale there is" "[] $old" "$(inside "$tool" system status | jq -r '"\(.unmet) \(.tailscale_version)"')"
	start_step "$old"
	packages_are updated
}

# take_lock <file> <name>: as apt and dpkg take theirs, until /opt/<name> is there.
take_lock() {
	inside rm -f /opt/busy
	# shellcheck disable=SC2016 # The variables are Perl's.
	pod exec -d "$box" perl -MFcntl -e '
		open(my $file, ">>", $ARGV[0]) or die;
		my $lock = pack("s s x4 q q i x4", F_WRLCK, 0, 0, 0, 0);
		fcntl($file, F_SETLK, $lock) or die;
		open(my $busy, ">", "/opt/busy"); sleep 1 until -e $ARGV[1]' "$1" "/opt/$2" >/dev/null
	wait_for "the lock" 20 inside test -e /opt/busy
}

case_packages_locks() {
	waits 10 60
	take_lock /var/lib/apt/lists/lock lists-released
	if inside apt-get -qq update 2>/dev/null; then fail "the lock of the lists is not taken"; fi
	start_step "$old"
	sleep 4
	same "the update waits for the lock of the lists" "updating installed 1" "$(packages_field stage) $(package drydock-behind)"
	take_lock /var/lib/dpkg/lock-frontend dpkg-released
	inside touch /opt/lists-released
	sleep 12
	same "the update waits for dpkg's lock" "updating installed 1" "$(packages_field stage) $(package drydock-behind)"
	inside touch /opt/dpkg-released
	packages_are updated
}

tailscaled_started() { inside systemctl show -p ActiveEnterTimestampMonotonic --value tailscaled; }
looked() { [ "$(inside systemctl show -p ExecMainExitTimestampMonotonic --value drydock-tailnet)" -gt "$1" ]; }
# Ubuntu's own daily run, and drydock's look after it.
daily() {
	local before
	before=$(inside systemctl show -p ExecMainExitTimestampMonotonic --value drydock-tailnet)
	inside systemctl start apt-daily-upgrade.service
	wait_for "the look at the tailnet" 60 looked "${before:-0}"
}

case_daily_upgrade() {
	local started
	apply
	started=$(tailscaled_started)
	daily
	same "an online server keeps its tailscaled" "$started" "$(tailscaled_started)"
	inside touch /opt/tailnet/lost
	daily
	[ "$(tailscaled_started)" -gt "$started" ] || fail "tailscaled of an offline server is not restarted"
	started=$(tailscaled_started)
	inside systemctl restart nftables
	daily
	[ "$(tailscaled_started)" -gt "$started" ] || fail "tailscaled is not restarted after the firewall"
	started=$(tailscaled_started)
	daily
	same "a look that finds nothing wrong again" "$started" "$(tailscaled_started)"
}

one() {
	name=${1#case_}
	box=$prefix-$name
	local image=$image_name
	[[ $name != packages_* ]] || image=$behind
	# The firewall is the container's own.
	pod create --name "$box" --systemd=always --cap-add NET_ADMIN "$image" >/dev/null
	boot
	"$1"
	echo "ok: $name"
}

echo "scenario: Tailscale $old to $new, on $(podman run --rm "$image_name" sed -n 's/^PRETTY_NAME="\(.*\)"/\1/p' /etc/os-release)"
pids=()
for scenario in $(declare -F | sed -n 's/^declare -f \(case_.*\)/\1/p'); do
	# All at once can be too much for a CI machine.
	while [ "$(jobs -rp | wc -l)" -ge 8 ]; do sleep 1; done
	(
		trap - EXIT
		one "$scenario"
	) &
	pids+=($!)
done
result=0
for pid in "${pids[@]}"; do wait "$pid" || result=1; done
[ "$result" != 0 ] || echo "scenario passed"
exit "$result"
