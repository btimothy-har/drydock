#!/bin/bash
# The move of /data to another volume under a real systemd: ext4 on loop devices, with the real
# rsync, mount and rootless podman. The cases run side by side, each in a container of its own. One
# cuts the move before every program that it starts.
#
# usage: move.sh <a static drydock-server> [<case>...]               (as root: needs podman and the network)
#        move.sh <a static drydock-server> --part <part>/<parts>     one part of the cases
#        move.sh --cases [<part>/<parts>]                            only print their names
#
# The cases, and what they use, are called by name.
# shellcheck disable=SC2317,SC2329
set -euo pipefail

[ $# -ge 1 ] || { echo "usage: $0 <a static drydock-server> [<case>... | --part <part>/<parts>] | --cases [<part>/<parts>]" >&2; exit 2; }
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
image_name=localhost/drydock-move-scenario
prefix=drydock-move-$$
packages="systemd systemd-sysv dbus-user-session libpam-systemd udev podman uidmap passt busybox-static openssh-server rsync e2fsprogs acl attr jq"
ubuntu=$(sed -n 's/^image=//p' "$here/run.sh")

cleanup() {
	local box
	for box in $(podman ps -q --filter "name=^$prefix-"); do
		podman exec "$box" bash -c 'systemctl stop drydock-move "user@*"; umount /run/drydock-move/* /run/look /data; bash /opt/guest.sh detach_all' >/dev/null 2>&1 || true
	done
	podman ps -aq --filter "name=^$prefix-" | xargs podman rm -f -v -t 0 >/dev/null 2>&1 || true
	rm -rf "$work"
}

# What a systemd in a privileged container could change of the machine: the settings that the
# image's own files name, the binary formats and the AppArmor profiles.
machine() {
	podman run --rm --privileged "$image_name" bash -c '
		sed -n "s/^-\{0,1\}\([a-z][a-z0-9_.]*\) *=.*/\1/p" /usr/lib/sysctl.d/*.conf | grep -v "^net" | sort -u | xargs sysctl -e
		mount -t binfmt_misc none /mnt && ls /mnt && umount /mnt
		mount -t securityfs none /mnt && sort /mnt/apparmor/profiles
		true' 2>/dev/null
}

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
inside() { pod exec "$box" "$@"; }
guest() { inside bash /opt/guest.sh "$@"; }
fail() {
	echo "FAIL: $name: $1" >&2
	exit 1
}
boot() {
	local until=$((SECONDS + 180))
	pod start "$box" >/dev/null
	until inside systemctl is-active --quiet multi-user.target 2>/dev/null; do
		[ "$SECONDS" -lt "$until" ] || fail "systemd did not start"
		sleep 0.5
	done
}

case_whole() { guest whole; }
case_in_use() { guest in_use; }
case_left_down() { guest left_down; }
case_refused() { guest refused; }
case_differs() { guest differs; }
case_taken_for_a_volume() { guest taken_for_a_volume; }
case_sees() { guest sees; }
case_does_not_mount() { guest does_not_mount; }

# Which calls a move makes, that the cuts are made at.
calls() {
	guest cut_at 1000
	inside sh -c 'wc -l </opt/calls'
}
# Each of `workers` takes every so many-th call.
workers=4
cuts() {
	local how=$1 call=$2 last made=
	last=$(calls) || fail "the calls of a move were not counted"
	[ "$last" -gt 20 ] || fail "a move makes only $last calls"
	for (( ; call <= last; call += workers)); do
		"$how" "$call" >"$work/$name" 2>&1 || {
			cat "$work/$name" >&2
			fail "cut at call $call of $last"
		}
		made+=" $call"
	done
	echo "cuts: $how at$made of $last"
}
killed() { guest kill_at KILL "$1"; }
released() { guest released_at "$1"; }
# As `kill` sends it, which systemd takes for a clean end.
ended_by_term() { guest kill_at TERM "$1"; }
restarted() {
	guest cut_at "$1"
	pod kill -s KILL "$box" >/dev/null
	boot
	guest after_a_restart
}
case_killed_1() { cuts killed 1; }
case_killed_2() { cuts killed 2; }
case_killed_3() { cuts killed 3; }
case_killed_4() { cuts killed 4; }
case_released_1() { cuts released 1; }
case_released_2() { cuts released 2; }
case_released_3() { cuts released 3; }
case_released_4() { cuts released 4; }
case_restarted_1() { cuts restarted 1; }
case_restarted_2() { cuts restarted 2; }
case_restarted_3() { cuts restarted 3; }
case_restarted_4() { cuts restarted 4; }
case_ended_by_term() {
	workers=9
	cuts ended_by_term 4
}

one() {
	name=$1
	box=$prefix-$name
	# An overlay on the container's own is no place for podman's images.
	pod create --name "$box" --hostname "$box" --privileged --systemd=always -v /home -v /var/tmp "$image_name" >/dev/null
	boot
	"case_$name"
	echo "ok: $name"
}

# part_of <part>/<parts> <names>: every so many-th of the names, so that each is in one part. A part
# without a case is a mistake of who asks.
part_of() {
	local part=${1%/*} parts=${1#*/} names
	if ! [[ $1 =~ ^[1-9][0-9]*/[1-9][0-9]*$ ]] || [ "$part" -gt "$parts" ]; then
		echo "$0: there is no part $1" >&2
		return 2
	fi
	names=$(awk -v part="$part" -v parts="$parts" '(NR - part) % parts == 0' <<<"$2")
	[ -n "$names" ] || { echo "$0: part $1 has no case" >&2; return 2; }
	echo "$names"
}
cases=$(declare -F | sed -n 's/^declare -f case_//p')
if [ "$1" = --cases ]; then
	[ $# -eq 1 ] || cases=$(part_of "$2" "$cases")
	echo "$cases"
	exit
fi
program=$1
shift
if [ "${1-}" = --part ]; then
	cases=$(part_of "${2-}" "$cases")
elif [ $# -gt 0 ]; then
	for name in "$@"; do
		grep -qxF -- "$name" <<<"$cases" || { echo "$0: there is no case $name" >&2; exit 2; }
	done
	cases=$(printf '%s\n' "$@" | sort -u)
fi

work=$(mktemp -d)
trap cleanup EXIT
cp "$program" "$work/drydock-server"
cp "$here/move-guest.sh" "$work/guest.sh"
# The packages first, in a layer that a new program or script leaves as it is.
# Without the services that set the kernel's settings, modules and binary formats: a privileged
# container's kernel is that of the machine it runs on.
cat >"$work/Containerfile" <<IMAGE
FROM $ubuntu
ENV DEBIAN_FRONTEND=noninteractive
RUN rm -f /usr/sbin/policy-rc.d; apt-get -qq update && apt-get -qq install $packages >/dev/null 2>&1
RUN systemctl mask systemd-resolved systemd-networkd systemd-sysctl systemd-modules-load systemd-binfmt >/dev/null 2>&1
COPY drydock-server guest.sh /opt/
RUN bash /opt/guest.sh image
CMD ["/sbin/init"]
IMAGE
podman build -q -t "$image_name" "$work" >/dev/null

before=$(machine)
[[ $before == *fs.protected_regular* ]] || { echo "FAIL: the settings of the machine were not read" >&2; exit 1; }

pids=()
for scenario in $cases; do
	# All at once can be too much for a CI machine.
	while [ "$(jobs -rp | wc -l)" -ge 8 ]; do sleep 1; done
	(
		trap 'status=$?; [ "$status" = 0 ] || echo "FAIL: $scenario ended with $status" >&2' EXIT
		one "$scenario"
	) &
	pids+=($!)
done
result=0
for pid in "${pids[@]}"; do wait "$pid" || result=1; done
after=$(machine)
[ "$before" = "$after" ] || {
	echo "FAIL: the machine is not as it was" >&2
	diff <(echo "$before") <(echo "$after") >&2 || true
	result=1
}
[ "$result" != 0 ] || echo "scenario passed"
exit "$result"
