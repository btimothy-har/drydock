#!/bin/bash
# The inside of move.sh: makes the image (`image`), attaches the disks at every boot (`disks`), and
# makes, watches and checks a server whose /data moves. Everything runs as root in the container.
#
# usage: move-guest.sh <function> [<argument>...]
#
# The functions are called by name, and some words are evaluated later.
# shellcheck disable=SC2016,SC2317,SC2329
set -euo pipefail

tool=/opt/tool/bin/drydock-server
disks=/disks-$(hostname)
# An app that is there, and one that was removed: its account is closed, its folder is kept.
app="app-alpha"
uid=20001
sub=200065536

fail() {
	echo "FAIL: $1" >&2
	shift
	[ $# -eq 0 ] || printf '%s\n' "$@" >&2
	journalctl -u drydock-move --no-pager -n 25 >&2 || true
	journalctl -u "user@$uid" --no-pager -n 40 >&2 || true
	"$tool" move status >&2 || true
	dmesg 2>/dev/null | grep DENIED | tail -n 5 >&2 || true
	exit 1
}
# same <what> <expected> <actual>
same() { [ "$2" = "$3" ] || fail "$1" "--- expected" "$2" "--- actual" "$3"; }
# wait_for <what> <seconds> <command...>
wait_for() {
	local what=$1 until=$((SECONDS + $2))
	shift 2
	until "$@" >/dev/null 2>&1; do
		[ "$SECONDS" -lt "$until" ] || fail "waited in vain for $what"
		sleep 0.2
	done
}
as_app() { runuser -u "$app" -- env -C / HOME="/home/$app" XDG_RUNTIME_DIR="/run/user/$uid" "$@"; }
disk() { echo "/dev/disk/by-id/virtio-$1"; }
field() { "$tool" move status | jq -r "$1"; }
stage_is() { [ "$(field .step.stage)" = "$1" ]; }
ended() { case $(field .step.stage) in moved | failed) ;; *) return 1 ;; esac; }
manager() { systemctl is-active "user@$uid" || true; }
# `failed` too is a manager that does not run: one that had to be killed at its end.
is_down() { case $(manager) in inactive | failed) ;; *) fail "the user manager runs $1" "$(manager)" ;; esac; }
at_data() { findmnt -no SOURCE --mountpoint /data; }
is_at_data() { [ "$(at_data)" = "$(readlink -f "$(disk "$1")")" ]; }

image() {
	mkdir -p /nix/store/a-drydock-server/bin /nix/var/nix/gcroots /nix/var/nix/profiles/drydock-app/bin /opt/standins /data
	mv /opt/drydock-server /nix/store/a-drydock-server/bin/
	chmod 0755 /nix/store/a-drydock-server/bin/drydock-server
	ln -s /nix/store/a-drydock-server /opt/tool
	ln -s /usr/bin/podman /nix/var/nix/profiles/drydock-app/bin/podman
	useradd -m -u "$uid" -s /bin/bash "$app"
	passwd -d "$app" >/dev/null
	useradd -m -u 20002 -s /usr/sbin/nologin -e 1 app-gone
	printf '%s:%s:65536\n' "$app" "$sub" >/etc/subuid
	cp /etc/subuid /etc/subgid
	mkdir -p /var/lib/systemd/linger
	touch "/var/lib/systemd/linger/$app"

	# Each writes down that it is called. At the call that /opt/cut names, it stops for good; a copy
	# is half done then.
	cat >/opt/standins/any <<'STANDIN'
#!/bin/sh
name=${0##*/}
real=$(PATH=/usr/sbin:/usr/bin:/sbin:/bin command -v "$name")
case "$name $*" in
*is-active*) exec "$real" "$@" ;;
esac
echo "$name $*" >>/opt/calls
if [ -e /opt/cut ] && [ "$(wc -l </opt/calls)" -ge "$(cat /opt/cut)" ]; then
	rm /opt/cut
	case "$name $*" in
	*--dry-run*) ;;
	rsync*) "$real" --max-size=9k "$@" ;;
	esac
	touch /opt/stuck
	sleep 1000
fi
# What a case has the call do.
[ ! -e "/opt/instead-$name" ] || . "/opt/instead-$name"
exec "$real" "$@"
STANDIN
	chmod 0755 /opt/standins/any
	for name in rsync mount umount mkfs.ext4 tune2fs systemctl systemd-run chattr sync; do
		ln -s any "/opt/standins/$name"
	done
	# As drydock's apply leaves it: the manager waits for /data, and has more than Ubuntu's 5 seconds.
	mkdir -p "/etc/systemd/system/user@$uid.service.d"
	printf '[Unit]\nAfter=data.mount\n\n[Service]\nTimeoutStopSec=5min\n' >"/etc/systemd/system/user@$uid.service.d/zz-drydock.conf"
	mkdir -p /etc/systemd/system/drydock-move.service.d
	printf '[Service]\nRestartSec=1\nEnvironment=DRYDOCK_MOVE_WAIT=20 PATH=/opt/standins:/usr/sbin:/usr/bin:/sbin:/bin\n' \
		>/etc/systemd/system/drydock-move.service.d/test.conf

	# On a server systemd shares its mounts, so that a service with mounts of its own lets go of
	# /data when it is unmounted; in a container it leaves them as they are.
	printf '[Unit]\nDefaultDependencies=no\nBefore=sysinit.target systemd-udevd.service systemd-journald.service\n[Service]\nType=oneshot\nExecStart=/usr/bin/mount --make-rshared /\n[Install]\nWantedBy=sysinit.target\n' \
		>/etc/systemd/system/test-shared.service
	printf '[Unit]\nDefaultDependencies=no\nAfter=systemd-udevd.service\nBefore=sysinit.target\n[Service]\nType=oneshot\nExecStart=/bin/bash /opt/guest.sh disks\n[Install]\nWantedBy=sysinit.target\n' \
		>/etc/systemd/system/test-disks.service
	printf '[Service]\nExecStart=/bin/bash /opt/guest.sh tell_systemd\n[Install]\nWantedBy=sysinit.target\n[Unit]\nDefaultDependencies=no\nAfter=test-disks.service\n' \
		>/etc/systemd/system/test-events.service
	# A service with mounts of its own that starts once /data is mounted has it among them.
	mkdir -p /etc/systemd/system/systemd-logind.service.d
	printf '[Unit]\nAfter=data.mount\n' >/etc/systemd/system/systemd-logind.service.d/test.conf
	systemctl enable test-shared.service test-disks.service test-events.service >/dev/null 2>&1

	# A server's podman and its helpers are Nix's. Ubuntu has an AppArmor profile for /usr/bin/pasta,
	# under which systemd may not kill it, and where the host has loaded it, it holds in here too.
	mkdir -p /opt/net /etc/containers/containers.conf.d
	mv /usr/bin/pasta* /opt/net/
	printf '[engine]\nhelper_binaries_dir = ["/opt/net", "/usr/libexec/podman", "/usr/lib/podman"]\n' >/etc/containers/containers.conf.d/pasta.conf

	# A program that writes all the time, one line after another, and says which signal ended it. Told
	# to take some seconds for its end, it says when they are over.
	cat >/opt/writer <<'WRITER'
#!/bin/sh
file=$1
for signal in TERM INT; do trap "echo $signal >>$file; [ -z '$2' ] || { sleep $2; echo ENDED >>$file; }; exit 0" $signal; done
n=$(grep -c '^[0-9]' "$file" 2>/dev/null)
while :; do
	n=$((n + 1))
	echo "$n" >>"$file"
	sleep 0.02
done
WRITER
	chmod 0755 /opt/writer
	printf '[Service]\nExecStart=/opt/writer /data/alpha/unit.log\n[Install]\nWantedBy=default.target\n' >/etc/systemd/user/writer.service
}

# The disks as virtio has them, by their serial. The links are not left to udev: every container's
# udev sees every loop device of the one kernel.
disks() {
	local n file
	for n in $(seq 0 127); do [ -e "/dev/loop$n" ] || mknod "/dev/loop$n" b 7 "$n"; done
	mkdir -p "$disks" /dev/disk/by-id
	for file in "$disks"/*; do
		[ ! -e "$file" ] || attach "$file"
	done
	udevadm trigger --subsystem-match=block
}
# Every container's udev works on every loop device of the one kernel, and a container's systemd then
# misses the event of a disk now and then, which a server's own does not. A reload has it read the
# disks from udev.
tell_systemd() {
	local serial link
	while sleep 1; do
		for serial in OLD NEW; do
			link=/dev/disk/by-uuid/$(blkid -p -s UUID -o value "$(disk "$serial")" 2>/dev/null) || continue
			if [ ! -e "$link" ]; then
				udevadm trigger "$(readlink -f "$(disk "$serial")")" || true
			elif ! systemctl is-active --quiet "$(systemd-escape -p --suffix=device "$link")"; then
				systemctl daemon-reload
			fi
		done
	done
}
mine() { losetup -nO NAME,BACK-FILE | awk -v d="$disks/" 'index($2, d) == 1'; }
attach() {
	local tries
	# By its name, and not with `losetup -j`, which after a restart takes the file for another: two
	# devices of one file have a cache each.
	for tries in 1 2 3 4 5 6 7 8; do
		! mine | awk '{ print $2 }' | grep -qxF "$1" || break
		# Another container can take the free device first.
		losetup -f "$1" 2>/dev/null || sleep "0.$tries"
	done
	mkdir -p /dev/disk/by-id
	ln -sfn "$(mine | awk -v file="$1" '$2 == file { print $1 }')" "$(disk "$(basename "$1")")"
}
# empty_disk <serial> <size>: on the same loop device each time, for one that is let go of still
# names its file until nobody looks at it any more.
empty_disk() {
	local file=$disks/$1
	truncate -s "$2" "$file"
	attach "$file"
	losetup -c "$(readlink -f "$(disk "$1")")"
	dd if=/dev/zero of="$(disk "$1")" bs="$2" count=1 conv=fsync status=none
}
detach_all() {
	local device
	for device in $(mine | awk '{ print $1 }'); do losetup -d "$device"; done
}

# begin <size of OLD> <size of NEW>: a server with its volume OLD at /data, with what an app and its
# containers leave there, and an empty disk NEW beside it.
begin() {
	local serial uuid
	same "how mounts are shared" shared "$(findmnt -no PROPAGATION /)"
	systemctl stop drydock-move "user@$uid" 2>/dev/null || true
	for at in /run/drydock-move/* /data; do while mountpoint -q "$at"; do umount "$at"; done; done
	rm -rf /opt/cut /opt/stuck /opt/calls /opt/instead-* /run/drydock-move /var/lib/drydock
	chattr -i /data
	rm -f /data/no-volume-is-mounted-here
	empty_disk OLD "$1"
	empty_disk NEW "$2"
	udevadm settle
	mkfs.ext4 -q "$(disk OLD)" 2>/dev/null
	uuid=$(blkid -p -s UUID -o value "$(disk OLD)")
	printf '[Unit]\nDescription=drydock volume\n\n[Mount]\nWhat=/dev/disk/by-uuid/%s\nWhere=/data\nType=ext4\nOptions=noatime,nofail,nosuid,nodev\n\n[Install]\nWantedBy=local-fs.target\n' \
		"$uuid" >/etc/systemd/system/data.mount
	systemctl daemon-reload
	# Each case has a new server, but systemd counts the starts of them all: five in 10 seconds.
	systemctl reset-failed data.mount "user@$uid" 2>/dev/null || true
	systemctl enable --now data.mount || fail "/data was not mounted at first" "$(systemctl status data.mount)"
	fill
	systemctl start "user@$uid"
	wait_for "the app's user manager" 90 as_app systemctl --user is-active default.target
	as_app systemctl --user enable writer.service 2>/dev/null
	as_app systemctl --user restart writer.service
	wait_for "the writer" 90 test -s /data/alpha/unit.log
	parts /data >/opt/before
}
fill() {
	mkdir -m 0700 /data/alpha /data/gone
	(
		cd /data/alpha
		echo plain >plain
		head -c 300000 /dev/urandom >large
		# Of a container's account, and with ids that the server has no names for.
		mkdir -m 0750 container
		echo theirs >container/file
		chown -R $((sub + 998)):$((sub + 997)) container
		chmod 4755 container/file
		ln plain hard
		ln -s ../nowhere/there soft
		echo listed >acl
		setfacl -m "u:$((sub + 70)):rw,g:$uid:r" acl
		setfacl -d -m "u:$((sub + 70)):rwx" container
		setfattr -n user.note -v kept plain
		setfattr -n trusted.overlay.opaque -v y container
		setcap cap_net_bind_service=ep large
		# More than the volumes of most cases hold: a copy that fills the hole does not fit.
		truncate -s 128M sparse
		echo end >>sparse
		mkfifo fifo
		mknod whiteout c 0 0
		touch -h -d '2001-02-03 04:05:06.123456789' soft
		touch -d '2001-02-03 04:05:06.987654321' plain acl
		echo odd >$'a name\nof two lines'
		touch -d '2002-02-03 04:05:06.5' container
	)
	chown "$uid:$uid" /data/alpha /data/alpha/plain
	echo old >/data/gone/file
	chown "$((uid + 1))" /data/gone/file
}

# parts <folder>: everything the files have, but for what a writer still writes.
parts() {
	(
		cd "$1"
		find . -path ./lost+found -prune -o ! -name '*.log' ! -name '.*.tmp' \
			-printf '%p %y %#m %U:%G %T@ %n %l' \( -type d -printf '\n' -o -printf ' %s\n' \) | sort
		find . -path ./lost+found -prune -o -type f ! -name '*.log' -print0 | sort -z | xargs -0 sha256sum
		find . -path ./lost+found -prune -o ! -type l ! -name '*.log' -print0 | sort -z | xargs -0 getfacl -np --skip-base
		find . -path ./lost+found -prune -o ! -name '*.log' -print0 | sort -z | xargs -0 getfattr -hd -m -
		stat -c 'one file: %h' alpha/plain alpha/hard
		[ alpha/plain -ef alpha/hard ] && echo linked
		[ "$(du -k alpha/sparse | cut -f1)" -lt 1000 ] && echo sparse
	)
}

start() { flock -n /run/drydock-stage.lock "$tool" move start old OLD new NEW; }

# whole_at <volume>: the volume that the unit of /data names, which has to hold everything.
named() {
	local uuid volume
	uuid=$(sed -n 's,^What=/dev/disk/by-uuid/,,p' /etc/systemd/system/data.mount)
	for volume in OLD NEW; do
		if [ "$(blkid -p -s UUID -o value "$(disk "$volume")" 2>/dev/null || true)" = "$uuid" ]; then echo "$volume"; fi
	done
}
# Looked at read-only, wherever it is mounted meanwhile.
named_is_whole() {
	local at=/run/look volume
	volume=$(named)
	[ -n "$volume" ] || fail "the unit of /data names no volume"
	mkdir -p "$at"
	mount -o ro "$(disk "$volume")" "$at" 2>/dev/null || mount "$(disk "$volume")" "$at"
	same "what volume $volume holds, which the unit names" "$(cat /opt/before)" "$(parts "$at")"
	umount "$at"
}

# lines <file>: 1, 2, 3 and so on with none left out, and no more than the signals between.
lines() {
	grep -v '[A-Z]' "$1" | awk '$1 != NR && !bad { bad = NR } END { print bad ? "a gap at " bad : "whole" }'
	grep -n . "$1" | awk -F: '$2 != last + 1 && $2 !~ /[A-Z]/ { print "line " $1 ": " $2 " after " last } $2 !~ /[A-Z]/ { last = $2 }' >&2
}
is_moved() {
	wait_for "the end of the move" 180 ended
	same "the end" "moved null" "$(field .step.stage) $(field .step.why)"
	is_at_data NEW || fail "the new volume is not at /data" "$(findmnt /data)"
	same "what the new volume holds" "$(cat /opt/before)" "$(parts /data)"
	same "the old volume may leave" true "$(field .old_may_leave)"
	same "the label of the new volume" "" "$(blkid -p -s LABEL -o value "$(disk NEW)" || true)"
	same "the user manager" active "$(manager)"
	leaves_nothing
	writes_on
	# The old one has all that was written until the switch, and nothing after.
	mkdir -p /run/look
	mount -o ro "$(disk OLD)" /run/look
	same "what the old volume holds" "$(cat /opt/before)" "$(parts /run/look)"
	cmp -n "$(stat -c %s /run/look/alpha/unit.log)" /run/look/alpha/unit.log /data/alpha/unit.log ||
		fail "the log of the new volume does not go on from the old one's"
	umount /run/look
}
writes_on() {
	local lines_now
	wait_for "the app" 90 as_app systemctl --user is-active writer.service
	lines_now=$(wc -l </data/alpha/unit.log)
	sleep 0.3
	[ "$(wc -l </data/alpha/unit.log)" -gt "$lines_now" ] || fail "the app does not write to /data"
	same "the log" whole "$(lines /data/alpha/unit.log)"
}
leaves_nothing() {
	same "what the move leaves mounted" "" "$(findmnt -rno TARGET | grep drydock-move || true)"
	same "what the move leaves in /run" "" "$(find /run/drydock-move /run/systemd/system/user@* -type f 2>/dev/null)"
}
is_given_up() {
	wait_for "the end of the move" 180 ended
	same "the end" failed "$(field .step.stage)"
	is_at_data OLD || fail "the old volume is not at /data" "$(findmnt /data)"
	same "the old volume may leave" false "$(field .old_may_leave)"
	same "the unit of /data" OLD "$(named)"
	same "what the old volume holds" "$(cat /opt/before)" "$(parts /data)"
	same "the user manager" active "$(manager)"
	leaves_nothing
	writes_on
}

stuck() { [ -e /opt/stuck ]; }
# cut_at <call>: the move runs up to that call, or to its end when it has no more.
cut_at() {
	begin 48M 64M
	echo "$1" >/opt/cut
	start >/dev/null
	wait_for "call $1" 180 eval 'stuck || ended'
	stuck || return 0
	tail -n 1 /opt/calls
	named_is_whole
}
after_a_restart() {
	wait_for "the volume at /data" 90 mountpoint -q /data
	wait_for "the end of the move" 180 ended
	is_moved
}
# kill_at <signal> <call>
kill_at() {
	cut_at "$2"
	! stuck || systemctl kill -s "$1" --kill-whom=main drydock-move
	is_moved
}

# The storage-release of a drydock that knows no moves, just when the program ends.
released_at() {
	cut_at "$1"
	systemctl stop "user@$uid" data.mount
	! stuck || systemctl kill -s KILL --kill-whom=main drydock-move
	is_moved
}

# An apply of a drydock that knows no moves, between the end of the program and its next start, takes
# the unfinished copy for a volume with data and mounts it at /data.
taken_for_a_volume() {
	local call
	cut_at 1000
	call=$(awk '/^systemctl stop user@/ { stopped = 1 } stopped && /^rsync/ { print NR; exit }' /opt/calls)
	cut_at "$call"
	same "the stage" last-copy "$(field .step.stage)"
	if cmp -s /run/drydock-move/new/alpha/large /run/drydock-move/old/alpha/large; then
		: >/run/drydock-move/new/alpha/large
	fi
	sed -i "s,^What=.*,What=/dev/disk/by-uuid/$(blkid -p -s UUID -o value "$(disk NEW)")," /etc/systemd/system/data.mount
	systemctl daemon-reload
	mount "$(disk NEW)" /data
	systemctl kill -s KILL --kill-whom=main drydock-move
	is_moved
}

# The containers of the app: one that a unit runs, which takes longer to end than Ubuntu gives a
# manager, and one that nothing starts by itself.
containers() {
	mkdir -p /tmp/root/bin
	cp /bin/busybox /tmp/root/bin/
	cp /opt/writer /tmp/root/bin/writer
	for name in sh sleep grep echo; do ln -sf busybox "/tmp/root/bin/$name"; done
	tar -C /tmp/root -c . | as_app podman import -q --change 'STOPSIGNAL SIGINT' - localhost/writer >/dev/null
	mkdir /data/alpha/shared
	chown "$uid:$uid" /data/alpha/shared
	cat >/etc/systemd/user/contained.service <<'UNIT'
[Service]
ExecStart=/usr/bin/podman run --rm --replace --name contained --stop-timeout 60 -v /data/alpha/shared:/shared localhost/writer writer /shared/contained.log 8
ExecStop=/usr/bin/podman stop contained
TimeoutStopSec=90
Restart=on-failure
RestartSec=10
[Install]
WantedBy=default.target
UNIT
	as_app systemctl --user daemon-reload
	as_app systemctl --user enable --now contained.service 2>/dev/null
	as_app podman run -d --name byhand -v /data/alpha/shared:/shared localhost/writer writer /shared/byhand.log >/dev/null
	wait_for "the containers" 90 test -s /data/alpha/shared/contained.log -a -s /data/alpha/shared/byhand.log
}
runs() { as_app podman ps --format '{{.Names}}' | sort | xargs; }
signals() { grep '[A-Z]' "/data/alpha/shared/$1.log" | sort -u | xargs; }

whole() {
	begin 300M 400M
	containers
	same "the containers before" "byhand contained" "$(runs)"
	parts /data >/opt/before
	# It stands still at the comparison, with the apps stopped.
	printf 'case "$*" in *--dry-run*) touch /opt/comparing; until [ -e /opt/go-on ]; do sleep 0.1; done ;; esac\n' >/opt/instead-rsync
	start >/dev/null
	wait_for "the comparison" 180 test -e /opt/comparing
	same "the stage" comparing "$(field .step.stage)"
	same "the old volume may leave" false "$(field .old_may_leave)"
	[ "$(field .progress.of)" -gt 300000 ] || fail "no progress is told" "$(field .)"
	is_down "during the comparison"
	if start 2>/dev/null; then fail "the move does not hold the server's lock"; fi
	# A deploy that logs in now.
	mkdir -p /run/sshd /root/.ssh "/home/$app/.ssh"
	ssh-keygen -q -t ed25519 -N '' -f /root/.ssh/id
	cp /root/.ssh/id.pub "/home/$app/.ssh/authorized_keys"
	chown -R "$uid" "/home/$app/.ssh"
	systemctl start ssh
	same "a login while the apps are stopped" "in, and /data is closed" "$(ssh -i /root/.ssh/id -o StrictHostKeyChecking=no -o LogLevel=ERROR "$app@localhost" \
		'systemctl --user start writer 2>/dev/null; (echo x >/data/alpha/unit.log) 2>/dev/null || echo in, and /data is closed')"
	systemctl start "user@$uid" "user@$uid"
	is_down "after a login"
	if (echo x >/data/x) 2>/dev/null; then fail "/data is open to writing without its volume"; fi
	touch /opt/go-on
	wait_for "the apps' start" 180 stage_is starting
	if start 2>/dev/null; then fail "the move lets go of the server's lock before its end"; fi
	is_moved
	wait_for "the container with a unit" 90 eval '[ "$(runs)" = contained ]'
	same "what does not run again" '[{"app":"alpha","name":"byhand"}]' "$(field '.step.not_back | tojson')"
	same "the signals of the container with a unit, and its end" "ENDED INT" "$(signals contained)"
	[[ $(signals byhand) == INT* ]] || fail "the container without a unit had no signal of its own" "$(signals byhand)"
	for name in contained byhand; do same "the log of $name" whole "$(lines "/data/alpha/shared/$name.log")"; done
	if grep -qE 'podman.* (stop|start|run|restart|kill)' /opt/calls; then fail "drydock starts or stops a container" "$(cat /opt/calls)"; fi
	same "the move again" "move: already done" "$(start)"
	is_moved
	# What an older drydock finds when it has unmounted the volume: a folder that is not empty.
	systemctl stop "user@$uid" data.mount
	same "the folder without its volume" no-volume-is-mounted-here "$(ls -A /data)"
}

in_use() {
	local pid
	begin 48M 64M
	(cd /data/alpha && exec sleep 1000) &
	pid=$!
	start >/dev/null
	is_given_up
	same "why" "storage: /data is still in use with the apps stopped: sleep (process $pid of root)" "$(field .step.why)"
	kill "$pid"
	# A mount namespace of its own still has the volume after it is gone from /data.
	unshare -m --propagation private sleep 1000 &
	pid=$!
	wait_for "the namespace" 10 eval "[ \"\$(readlink /proc/$pid/ns/mnt)\" != \"\$(readlink /proc/self/ns/mnt)\" ]"
	start >/dev/null
	is_given_up
	same "why" "storage: /data is still in use with the apps stopped: sleep (process $pid of root)" "$(field .step.why)"
	kill "$pid"
	start >/dev/null
	is_moved
	same "how often the new volume was formatted" 1 "$(grep -c ^mkfs /opt/calls)"
}

# A container that no unit starts is down after a try that gave up: that try names it, and so does
# the one that moves the data, which found it down.
left_down() {
	local pid
	begin 300M 400M
	containers
	parts /data >/opt/before
	(cd /data/alpha && exec sleep 1000) &
	pid=$!
	start >/dev/null
	is_given_up
	same "what does not run after the move gave up" '[{"app":"alpha","name":"byhand"}]' "$(field '.step.not_back | tojson')"
	kill "$pid"
	start >/dev/null
	is_moved
	same "what does not run after the move" '[{"app":"alpha","name":"byhand"}]' "$(field '.step.not_back | tojson')"
}

# is_refused <why>: before anything is changed.
is_refused() {
	local said
	if said=$(start 2>&1); then fail "the move starts" "$said"; fi
	same "why it is refused" "drydock-server: storage: $1" "$said"
	same "what is written down" null "$(field .step)"
	same "the user manager" active "$(manager)"
	is_at_data OLD || fail "the old volume is not at /data"
}
refused() {
	begin 64M 64M
	mkfs.ext4 -q "$(disk NEW)" 2>/dev/null
	is_refused "volume new is not empty: a move needs a new volume, from storage new"
	begin 64M 64M
	echo data | dd of="$(disk NEW)" conv=notrunc status=none
	is_refused "volume new cannot be used for a move: the disk has data in its first MiB and no signature: drydock formats only a disk that shows no data at all and mounts only ext4; if nothing was ever written to this volume, storage destroy then storage new"
	begin 200M 32M
	head -c 60M /dev/zero >/data/alpha/zeros
	parts /data >/opt/before
	is_refused "/data holds 61 MB and volume new has room for 32 MB: it needs a volume of 130 MB or more"
	# As large as what /data holds, and too small once it has a filesystem.
	begin 200M 64M
	head -c 60M /dev/zero >/data/alpha/zeros
	parts /data >/opt/before
	start >/dev/null
	is_given_up
	[[ $(field .step.why) == "storage: /data holds 61 MB and volume new has room for "*" MB: it needs a volume of 130 MB or more" ]] ||
		fail "why" "$(field .step.why)"
	same "the MB that /data needs" 130 "$((($(field .needs) + 1048575) / 1048576))"
	if grep -q ^rsync /opt/calls; then fail "something was copied"; fi
}

differs() {
	begin 48M 64M
	# The same size and time, and another content: only the content tells.
	cat >/opt/instead-rsync <<'INSTEAD'
case "$*" in
*--dry-run*)
	at=/run/drydock-move/new
	/usr/bin/mount -o remount,rw "$at"
	time=$(stat -c %y "$at/alpha/large")
	# Long enough that the random content cannot be the same already.
	printf 'another content' | dd of="$at/alpha/large" bs=1 seek=1000 conv=notrunc status=none
	touch -d "$time" "$at/alpha/large"
	/usr/bin/mount -o remount,ro "$at"
	[ ! -e /opt/once ] || rm /opt/instead-rsync
	;;
esac
INSTEAD
	start >/dev/null
	is_given_up
	[[ $(field .step.why) == "storage: the copy still differs from /data after 3 tries, in 1 places, the first being >fc"*" alpha/large" ]] ||
		fail "why" "$(field .step.why)"
	touch /opt/once
	start >/dev/null
	is_moved
}

# Every way in which a copy can differ is seen by the comparison, as the move itself calls it.
sees() {
	local compare
	begin 48M 64M
	start >/dev/null
	is_moved
	read -ra compare <<<"$(grep -- --dry-run /opt/calls | tail -n 1 | sed 's/ --out-format.*//')"
	[ "${compare[0]}" = rsync ] || fail "the move does not compare" "$(cat /opt/calls)"
	systemctl stop "user@$uid"
	# The old volume is a copy; each change is made to it and taken back.
	mount "$(disk OLD)" /run/look
	seen() {
		rsync -aHAXS --numeric-ids --modify-window=-1 --checksum --delete --exclude=/lost+found /data/ /run/look/
		same "the comparison of a copy" "" "$("${compare[@]}" --out-format=%i%n /data/ /run/look/)"
		(
			cd /run/look
			eval "$2"
			# What the change did to the times of the folders is not what is to be seen.
			[[ $1 == *folder* ]] || for at in alpha gone .; do touch -r "/data/$at" "$at"; done
		)
		[ -n "$("${compare[@]}" --out-format=%i%n /data/ /run/look/)" ] || fail "the comparison does not see: $1"
	}
	seen "the time of the topmost folder, in the same second" 'touch -d "@$(stat -c %Y .).000000001" .'
	seen "the time of a folder" 'touch -d "2002-02-03 04:05:06.4" alpha/container'
	seen "the time of a file, by a nanosecond" 'touch -d "2001-02-03 04:05:06.987654322" alpha/acl'
	seen "the time of a link" 'touch -h -d "2001-02-03 04:05:06.1" alpha/soft'
	seen "the target of a link" 'ln -sfn x alpha/soft; touch -h -r /data/alpha/soft alpha/soft'
	seen "a mode" 'chmod 700 alpha/container/file'
	seen "an owner" 'chown 5 alpha/plain'
	seen "a group" 'chgrp 5 alpha/container'
	seen "an ACL" 'setfacl -x "u:$((sub + 70))" alpha/acl'
	seen "a default ACL" 'setfacl -k alpha/container'
	seen "an extended attribute" 'setfattr -n user.note -v other alpha/plain'
	seen "an attribute of root" 'setfattr -x trusted.overlay.opaque alpha/container'
	seen "a capability" 'setcap -r alpha/large'
	seen "a hard link that is a file of its own" 'cp -a alpha/hard x; mv x alpha/hard'
	seen "the number of a device" 'rm alpha/whiteout; mknod alpha/whiteout c 0 1; touch -r /data/alpha/whiteout alpha/whiteout'
	seen "a file too many" 'touch alpha/more'
	seen "a file too few" 'rm gone/file'
	seen "a content, with the same size and time" 'printf "another content" | dd of=alpha/large bs=1 seek=9 conv=notrunc status=none; setcap cap_net_bind_service=ep alpha/large; touch -r /data/alpha/large alpha/large'
	seen "a content in a hole" 'printf x | dd of=alpha/sparse bs=1 seek=5000000 conv=notrunc status=none; touch -r /data/alpha/sparse alpha/sparse'
	umount /run/look
}

does_not_mount() {
	begin 48M 64M
	printf 'case "$*" in "enable --now data.mount") echo "it does not mount" >&2; exit 1 ;; esac\n' >/opt/instead-systemctl
	start >/dev/null
	is_given_up
	same "why" "storage: volume new was not mounted at /data: it does not mount" "$(field .step.why)"
	rm /opt/instead-systemctl
	start >/dev/null
	is_moved
}

"$@"
