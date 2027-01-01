#!/bin/bash
# The compose file and its systemd user unit from docs/apps.md, as they are written there, under
# a real systemd with the podman and podman-compose that the apps of a server get. Two services, of
# which one needs 30 seconds to end.
#
# usage: compose.sh <the built drydock-app> <the built drydock-containers>    (as root: needs podman,
#        the network, and a kernel that lets an account make a user namespace)
#
# In the container it runs itself: compose.sh inside <drydock-app>.
# The conditions that eval reads later are in single quotes.
# shellcheck disable=SC2016
set -euo pipefail

uid=20001
secrets=/run/drydock/secrets/app-web/secrets.env
unit=/home/app-web/.config/systemd/user/web.service
compose=/home/app-web/web/compose.yaml
log=/data/web/db/log

fail() {
	echo "FAIL: $1" >&2
	shift
	[ $# -eq 0 ] || printf '%s\n' "$@" >&2
	journalctl "_UID=$uid" --no-pager -n 60 >&2 || true
	exit 1
}
same() { [ "$2" = "$3" ] || fail "$1" "--- expected" "$2" "--- actual" "$3"; }
# wait_for <what> <seconds> <command...>
wait_for() {
	local what=$1 until=$((SECONDS + $2))
	shift 2
	until "$@" >/dev/null 2>&1; do
		[ "$SECONDS" -lt "$until" ] || fail "waited in vain for $what"
		sleep 0.5
	done
}
shell() {
	runuser -u app-web -- env -C /home/app-web HOME=/home/app-web XDG_RUNTIME_DIR="/run/user/$uid" \
		DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" PATH=/nix/var/nix/profiles/drydock-app/bin:/usr/bin:/bin "$@"
}
# Run by the app's systemd, as the unit is: podman exec sets a container's limits again, which a
# shell with lower ones than systemd's may not.
as_app() { shell systemd-run --user --quiet --pipe --wait --collect --working-directory=/home/app-web -- "$@"; }
user_unit() { shell systemctl --user "$@"; }
runs() { as_app podman ps --format '{{.Names}}' | sort | xargs; }
both_run() { [ "$(runs)" = "web_db_1 web_web_1" ] && user_unit is-active web.service; }
secret_in() { as_app podman exec "$1" sh -c 'printf %s "$SECRET"'; }
state_of() { as_app podman inspect --format '{{.State.Status}} {{.State.ExitCode}}' "$1"; }
restarts_of() { as_app podman inspect --format '{{.RestartCount}}' "$1"; }
pid_of() { as_app podman inspect --format '{{.State.Pid}}' "$1"; }
crash_web() { as_app podman exec web_web_1 touch /tmp/crash; }
# The starts and ends of the slow service. It can get the signal from more than one side.
db_did() { uniq "$log" | xargs; }

# The account and the server's setup for it, as drydock makes them.
account() {
	ln -s "$1" /nix/var/nix/profiles/drydock-app
	useradd -m -u "$uid" -s /bin/bash app-web
	printf 'app-web:200065536:65536\n' >/etc/subuid
	cp /etc/subuid /etc/subgid
	mkdir -p /var/lib/systemd/linger "/etc/systemd/system/user@$uid.service.d" /etc/environment.d /etc/containers
	touch /var/lib/systemd/linger/app-web
	printf '[Service]\nTimeoutStopSec=5min\n' >"/etc/systemd/system/user@$uid.service.d/zz-drydock.conf"
	# shellcheck disable=SC2016 # $PATH is for systemd to expand.
	printf 'PATH=/nix/var/nix/profiles/drydock-app/bin:$PATH\n' >/etc/environment.d/99-zz-drydock.conf
	cp /opt/containers/registries.conf /opt/containers/policy.json /etc/containers/
	install -d -o app-web -g app-web /data/web "$(dirname "$unit")" "$(dirname "$compose")"
	install -d -o app-web -g app-web /home/app-web/.config /home/app-web/.config/systemd
	install -o app-web -g app-web -m 0644 /opt/web.service "$unit"
	install -o app-web -g app-web -m 0644 /opt/compose.yaml "$compose"
	# As the guide says.
	shell mkdir -p /data/web/db
	systemctl daemon-reload
	systemctl start "user@$uid"
	wait_for "the app's systemd" 60 user_unit is-active default.target
}

# The images of the compose file, made here: a program that says when it starts and ends, takes the
# given seconds for its end, and ends with an error when it is told to.
images() {
	local name seconds
	mkdir -p /tmp/root/bin /tmp/root/tmp
	cp /bin/busybox /tmp/root/bin/
	for name in sh sleep date rm touch mkdir; do ln -sf busybox "/tmp/root/bin/$name"; done
	cat >/tmp/root/bin/app <<'APP'
#!/bin/sh
mkdir -p /var/lib/db
log=/var/lib/db/log
echo START >>$log
trap 'echo TERM >>$log; end=$(($(date +%s) + '"$1"')); while [ $(date +%s) -lt $end ]; do sleep 1; done; echo ENDED >>$log; exit 0' TERM
while :; do
	[ ! -e /tmp/crash ] || { rm /tmp/crash; exit 3; }
	sleep 0.2
done
APP
	chmod 0755 /tmp/root/bin/app
	for name in web:0 db:30; do
		seconds=${name#*:}
		tar -C /tmp/root -c . |
			as_app podman import -q --change "CMD [\"/bin/app\", \"$seconds\"]" - "ghcr.io/example/${name%:*}" >/dev/null
	done
}

set_secret() {
	install -d -o root -g app-web -m 0750 "$(dirname "$secrets")"
	printf 'SECRET=%s\n' "$1" >"$secrets"
	chown root:app-web "$secrets"
	chmod 0640 "$secrets"
}

tried_again() { [ "$(user_unit show -p NRestarts --value web.service)" -ge 2 ]; }

inside() {
	# shellcheck disable=SC2016 # Nothing here is for a shell to expand.
	local first='pa$$w${HOME} "quoted" #not a comment a\b' second="changed 'too'"
	account "$1"
	images
	as_app podman-compose --version 2>/dev/null
	user_unit daemon-reload
	user_unit enable web.service
	user_unit start --no-block web.service
	wait_for "another try without the secrets" 60 tried_again
	same "the containers without the secrets" "" "$(runs)"
	set_secret "$first"
	wait_for "the containers, once the secrets are there" 90 both_run
	same "the secret in web" "$first" "$(secret_in web_web_1)"
	same "the secret in db" "$first" "$(secret_in web_db_1)"
	echo "ok: the unit waits for the secrets"

	crash_web
	wait_for "web, started again" 60 eval '[ "$(restarts_of web_web_1)" = 1 ] && both_run'
	echo "ok: restart: on-failure brings a container back"

	# As drydock does for a restart of the server and a move of its data.
	local began=$SECONDS
	systemctl stop "user@$uid"
	local took=$((SECONDS - began))
	echo "the app's systemd stopped after $took seconds"
	# The slow service takes 30. The unit's own 150 are for what would hang.
	[ "$took" -lt 90 ] || fail "the app's systemd took $took seconds to stop"
	same "how the app's systemd ended" success "$(systemctl show -p Result --value "user@$uid")"
	same "the slow service" "START TERM ENDED" "$(db_did)"
	systemctl start "user@$uid"
	wait_for "both services, after the account's systemd started" 90 both_run
	wait_for "the slow service's start" 30 eval '[ "$(db_did)" = "START TERM ENDED START" ]'
	echo "ok: both end cleanly with the account's systemd and come back"

	# A container beside the compose file's, on a network of its own, which the unit must leave
	# alone.
	as_app podman network create beside >/dev/null
	# From a shell, as from a login: podman keeps the watcher of a container in the service that
	# starts it, and it would end with that.
	shell podman run -d --name other --network beside ghcr.io/example/web >/dev/null
	local other
	other=$(pid_of other)
	set_secret "$second"
	user_unit stop web.service
	same "the other container, after the unit's stop" "other $other" "$(runs) $(pid_of other)"
	user_unit start web.service
	user_unit restart web.service
	same "the other container, after the unit's restart" "$other" "$(pid_of other)"
	as_app podman exec other sh -c true || fail "podman exec in the other container fails"
	as_app podman run --rm --network beside ghcr.io/example/web sh -c true || fail "podman starts no container any more"
	as_app podman rm -f -t 0 other >/dev/null
	wait_for "both services, after the unit's restart" 90 both_run
	same "the changed secret in web" "$second" "$(secret_in web_web_1)"
	same "the changed secret in db" "$second" "$(secret_in web_db_1)"
	wait_for "the slow service's start" 30 eval '[ "$(db_did)" = "START TERM ENDED START TERM ENDED START TERM ENDED START" ]'
	echo "ok: a restart of the unit brings the changed secret"

	sed -i '/restart:/d' "$compose"
	user_unit restart web.service
	wait_for "both services, without restart:" 90 both_run
	crash_web
	wait_for "the end of web" 30 eval '[ "$(state_of web_web_1)" = "exited 3" ]'
	# Longer than the unit's RestartSec.
	sleep 15
	same "web without restart:" "exited 3" "$(state_of web_web_1)"
	same "the unit" active "$(user_unit is-active web.service)"
	echo "ok: without restart: a container stays down, and the unit active"
	# A stop of the unit must not kill what watches the containers, which podman keeps in it.
	! journalctl "_UID=$uid" --no-pager | grep -q "conmon exited prematurely" || fail "the unit's stop killed a container's conmon"
	user_unit disable --now web.service # TRIAL
	printf '[Unit]\nStartLimitIntervalSec=0\n[Service]\nExecStart=/usr/bin/env podman run --rm --replace --name one --stop-timeout 120 --env-file %s ghcr.io/example/db\nExecStop=/usr/bin/env podman stop one\nRestart=on-failure\nRestartSec=10\nTimeoutStopSec=150\nKillMode=process\n[Install]\nWantedBy=default.target\n' "$secrets" >/home/app-web/.config/systemd/user/one.service # TRIAL
	user_unit daemon-reload # TRIAL
	user_unit enable --now one.service # TRIAL
	sleep 10 # TRIAL
	began=$SECONDS # TRIAL
	systemctl stop "user@$uid" # TRIAL
	echo "LIMITS one container: stopped after $((SECONDS - began))" # TRIAL
	journalctl "_UID=$uid" --no-pager --since "-$((SECONDS - began + 2)) seconds" | grep -E "timed out|Killing|Failed|pause" | cut -c1-220 | sed "s/^/STOP /" # TRIAL
	echo "LIMITS log $(cat "$log" | tail -3 | xargs)" # TRIAL
	systemctl start "user@$uid"; sleep 20 # TRIAL
	echo "LIMITS after start: $(runs) / $(user_unit is-active one.service) / $(as_app podman ps -a --format '{{.Names}}:{{.Status}}' | xargs)" # TRIAL
}

if [ "${1-}" = inside ]; then
	inside "$2"
	exit
fi

[ $# -eq 2 ] || { echo "usage: $0 <the built drydock-app> <the built drydock-containers>" >&2; exit 2; }
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
app=$(readlink -f "$1")
containers=$(readlink -f "$2")
ubuntu=$(sed -n 's/^image=//p' "$here/run.sh")
box=drydock-compose-$$
work=$(mktemp -d)
trap 'podman rm -f -v -t 0 "$box" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

# The first block of a kind in the guide's section.
from_guide() {
	awk -v start="^\`\`\`$1\$" '/^## A compose file$/ { here = 1 } here && $0 ~ start { on = 1; next } on && /^```$/ { exit } on' \
		"$here/../../../../docs/apps.md"
}
from_guide ini >"$work/web.service"
from_guide yaml >"$work/compose.yaml"
if ! grep -q '^ExecStart=.*podman-compose' "$work/web.service" || ! grep -q '^services:' "$work/compose.yaml"; then
	echo "$0: docs/apps.md has another compose example" >&2
	exit 1
fi
cp "$here/compose.sh" "$work/"
cp -RL "$containers" "$work/containers"

# The services that set the kernel's settings are masked: a privileged container's kernel is that
# of the machine it runs on.
cat >"$work/Containerfile" <<IMAGE
FROM $ubuntu
ENV DEBIAN_FRONTEND=noninteractive
RUN rm -f /usr/sbin/policy-rc.d; apt-get -qq update && apt-get -qq install systemd systemd-sysv dbus-user-session libpam-systemd uidmap busybox-static >/dev/null 2>&1
RUN systemctl mask systemd-resolved systemd-networkd systemd-sysctl systemd-modules-load systemd-binfmt >/dev/null 2>&1
COPY . /opt/
CMD ["/sbin/init"]
IMAGE
podman build -q -t localhost/drydock-compose-scenario "$work" >/dev/null
# The host's store, for the tools; the profiles folder is the container's own.
podman create --name "$box" --privileged --systemd=always -v /nix:/nix:ro --tmpfs /nix/var/nix/profiles \
	-v /home -v /var/tmp localhost/drydock-compose-scenario >/dev/null
podman start "$box" >/dev/null
until=$((SECONDS + 180))
until podman exec "$box" systemctl is-active --quiet multi-user.target 2>/dev/null; do
	[ "$SECONDS" -lt "$until" ] || { echo "$0: systemd did not start" >&2; exit 1; }
	sleep 0.5
done
podman exec "$box" bash /opt/compose.sh inside "$app"
echo "scenario passed"
