#!/bin/bash
# What a scratch-root test cannot show about drydock-server: owners, modes, the real `runuser`,
# what the real sshd reads, and that a link planted by `drydock` moves no write of root's. Runs as
# root in a clean container (run.sh); `systemctl`, `systemd-tmpfiles`, `tailscale`, `loginctl`,
# `nix` and `op` are stand-ins, and no Nix runs: the tools just have to live in /nix/store.
#
# usage: scenario.sh <the built drydock-server, in /nix/store> <the built openssh, in /nix/store>
set -euo pipefail
set -o errtrace
trap 'echo "FAIL: line $LINENO: $BASH_COMMAND" >&2' ERR
export LC_ALL=C
umask 022
cd /

[ $# -eq 2 ] || { echo "usage: $0 <the built drydock-server> <the built openssh>" >&2; exit 2; }

ok() { echo "ok: $*"; }

fail() {
	local what=$1
	shift
	echo "FAIL: $what" >&2
	[ $# -eq 0 ] || printf '%s\n' "$@" >&2
	exit 1
}

# same <what> <expected> <actual>
same() {
	[ "$2" = "$3" ] || fail "$1" "--- expected" "$2" "--- actual" "$3"
	ok "$1"
}

bin=$(readlink -f "$1")
case $bin in
/nix/store/*/bin/drydock-server) ;;
*) fail "the tool is not in /nix/store" "$bin" ;;
esac
tool=${bin%/bin/drydock-server}
ssh_dir=$(readlink -f "$2")
case $ssh_dir in
/nix/store/*) ;;
*) fail "openssh is not in /nix/store" "$ssh_dir" ;;
esac
[ "$(id -u)" = 0 ] || fail "the scenario must run as root"

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
unit_source=$here/../../../../server/units/drydock-secrets.service
standins=/opt/standins # the stand-in scripts write to /opt/standins/log: keep the two in step
stage=/var/lib/drydock/stage
app_profile=/nix/var/nix/profiles/drydock-app
bundle=/usr/local/lib/drydock
home=/home/drydock
drydock_dir=$home/.config/drydock
token='scenario-token-8f3a.Zk29_q=+/Lm'
next_token='scenario-token-77d1.Bw04_r=+/Xn'
refused_token='scenario-token-refused' # the one the stand-in `op` refuses
secret='scenario-value-5e90'
tunnel_token='tunnel-token-value-4c1e'
for name in alpha hearth admin planted; do
	"$ssh_dir/bin/ssh-keygen" -q -t ed25519 -N '' -C "$name" -f "/tmp/key-$name"
done
key_a=$(cat /tmp/key-alpha.pub)
key_h=$(cat /tmp/key-hearth.pub)
hash=sha256:ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12
commit=0123456789abcdef0123456789abcdef01234567
next_commit=89abcdef0123456789abcdef0123456789abcdef

as_drydock() { runuser -u drydock -- "$@"; }

# Writes standard input as an executable.
script() {
	cat >"$1"
	chmod 0755 "$1"
}

# drydock-server as `sudo` runs it: root, a clean environment, the stand-ins first on PATH.
server() {
	env -i PATH="$standins/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" HOME=/root \
		"$bin" "$@" --stage "$stage"
}

# The commands that take no stage, as `sudo` runs them.
admin() {
	status=0
	output=$(env -i PATH="$standins/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" HOME=/root \
		"$bin" "$@" </dev/null 2>&1) || status=$?
}

# request [<app token> [<tunnel token>]]: the request for the apps `desired` last set, as JSON.
# Every app is given the same app token, as apps that share a service account are.
request() {
	local app_token=null tunnel_token_json=null
	[ -z "${1:-}" ] || app_token="\"$1\""
	[ -z "${2:-}" ] || tunnel_token_json="\"$2\""
	printf '{"version":1,"apps":{%s},"tunnel_token":%s,"storage":null}' \
		"${apps_json//@token@/$app_token}" "$tunnel_token_json"
}
apps_json=''

# run <request> <command>: sets $status and $output (the standard output: the document) and
# keeps the standard error in /tmp/run.err. A plan or apply writes nothing on standard error
# and never a token there, whatever the document says.
run() {
	local input=$1
	shift
	status=0
	output=$(server "$@" <<<"$input" 2>/tmp/run.err) || status=$?
	case $1 in
	plan | apply)
		[ ! -s /tmp/run.err ] || fail "$1 wrote on standard error" "$(cat /tmp/run.err)"
		! grep -qF -e "$token" -e "$next_token" -e "$refused_token" -e "$secret" -e "$tunnel_token" /tmp/run.err ||
			fail "$1 wrote a token or a secret on standard error"
		;;
	esac
}

empty='{"version":1,"steps":[],"notes":[],"failed":null}'
tunnel_note='tunnel: no run token placed and the request carries none, so the tunnel is left alone'

# The folders drydock-server writes, as a sorted listing of kind, mode, owner and link target (no
# times) and the hash of each file.
snapshot() {
	local roots=("$bundle" /var/lib/drydock "$home" /nix/var/nix/gcroots /etc/ssh)
	find "${roots[@]}" -printf '%p %m %U %G %y %l\n' | sort
	find "${roots[@]}" -type f -exec sha256sum {} + | sort -k2
}

# What the stand-ins wrote down.
records() { cat "$standins"/log/* | sha256sum; }

echo "scenario: $(sed -n 's/^PRETTY_NAME="\(.*\)"/\1/p' /etc/os-release), $(runuser --version), tool $tool"

useradd -m drydock
useradd -m admin
install -d -m 0755 /etc/ssh
uid=$(id -u drydock)

install -d -m 0755 "$standins/bin"
install -d -m 1777 "$standins/log"
echo "$secret" >"$standins/secret" # what the stand-in `op` answers with

script "$standins/bin/op" <<'EOF'
#!/bin/sh
# Records its arguments and whether it got the token (a hash of it, never the value).
log=/opt/standins/log
echo "op args=[$*] user=$(id -un)" >>"$log/op"
echo "token present=${OP_SERVICE_ACCOUNT_TOKEN:+yes} sha256=$(printf %s "${OP_SERVICE_ACCOUNT_TOKEN-}" | sha256sum | cut -d' ' -f1)" >>"$log/op"
if [ "${OP_SERVICE_ACCOUNT_TOKEN-}" = scenario-token-refused ]; then
	echo "op: unauthorized" >&2
	exit 1
fi
case "$*" in
"service-account ratelimit")
	echo 'TYPE       ACTION        LIMIT    USED    REMAINING    RESET'
	echo 'token      write         100      0       100          N/A'
	echo 'token      read          1000     0       1000         N/A'
	echo 'account    read_write    1000     0       1000         23 hours from now'
	;;
"environment secret list env"*" --reveal --format json")
	echo "[{\"name\":\"FROM\",\"value\":\"$4\",\"concealed\":false},{\"name\":\"KEY\",\"value\":\"$(cat /opt/standins/secret)\",\"concealed\":true}]"
	;;
*)
	echo "op: unexpected arguments: $*" >&2
	exit 2
	;;
esac
EOF

script "$standins/bin/systemctl" <<'EOF'
#!/bin/sh
# Records the call, then does what `systemctl --user` does for the calls drydock-server makes.
# Ubuntu's own timers are on, and asking after them is no step: it is not recorded.
case "$*" in
"is-enabled --quiet apt-daily"*.timer | "is-active --quiet apt-daily"*.timer) exit 0 ;;
"is-enabled --quiet drydock-tailnet.service") [ -e /opt/standins/tailnet-unit ]; exit ;;
daemon-reload | "enable drydock-tailnet.service") : >/opt/standins/tailnet-unit; exit 0 ;;
# A removed app's user manager is stopped, and the ones that run are reloaded; there is none here.
"stop user@"* | "list-units "*) exit 0 ;;
esac
log=/opt/standins/log
echo "systemctl args=[$*] user=$(id -un) HOME=$HOME XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" >>"$log/systemctl"
env >>"$log/systemctl.env"
if [ "$*" = "reload ssh" ]; then
	[ ! -e /opt/standins/reload-fails ] || exit 1
	# The reload is the step the test kills the run in; drydock-server is this script's parent.
	[ ! -e /opt/standins/kill-on-reload ] || { rm /opt/standins/kill-on-reload; kill -9 $PPID; }
	exit 0
fi
if [ "$1" != --user ]; then
	echo "systemctl: only --user is supported" >&2
	exit 2
fi
shift
case "$1" in
daemon-reload | restart) ;;
enable)
	name=${2##*/}
	dir=$HOME/.config/systemd/user
	mkdir -p "$dir/default.target.wants"
	ln -sfn "$2" "$dir/$name"
	ln -sfn "$2" "$dir/default.target.wants/$name"
	: >"$log/enabled-$name"
	;;
is-enabled | is-active) [ -e "$log/enabled-$2" ] ;;
start)
	# Runs the unit's own command with the unit's own PATH, as the user manager would.
	unit=$HOME/.config/systemd/user/$2
	path=$(sed -n 's/^Environment=PATH=//p' "$unit" | sed "s#%h#$HOME#g")
	command=$(sed -n 's/^ExecStart=//p' "$unit")
	status=0
	env -i HOME="$HOME" PATH="$path" $command >>"$log/unit" 2>&1 || status=$?
	echo "$status" >"$log/main-status"
	[ "$status" = 0 ]
	;;
show) cat "$log/main-status" 	;;
*)
	echo "systemctl: unexpected command: $*" >&2
	exit 2
	;;
esac
EOF

# The shared tools are built by Nix, which is not run here: the stand-in links the profile to
# a folder and prints the folder of the registry files.
install -d -m 0755 "$standins/app" "$standins/containers" /nix/var/nix/profiles/default/bin
echo '{}' >"$standins/containers/registries.conf"
echo '{}' >"$standins/containers/policy.json"
script "$standins/bin/nix" <<'EOF'
#!/bin/sh
echo "nix args=[$*]" >>/opt/standins/log/nix
for last; do :; done
case $last in
*'#drydock-app') while [ $# -gt 0 ]; do [ "$1" = --profile ] && ln -sfn /opt/standins/app "$2"; shift; done ;;
*'#drydock-containers') echo /opt/standins/containers ;;
esac
EOF
# Found by its path, which says Nix is installed.
cp "$standins/bin/nix" /nix/var/nix/profiles/default/bin/nix
# These two run on every apply by design, so they record nothing: the check that a second apply
# starts no stand-in is about the steps that must be skipped.
script "$standins/bin/systemd-tmpfiles" <<'EOF'
#!/bin/sh
# `--create <file>` makes the folder of each `d` line, as systemd-tmpfiles does at boot.
[ "$1" = --create ] || exit 0
while read -r type path mode user group _; do
	[ "$type" = d ] || continue
	install -d -m "$mode" -o "$user" -g "$group" "$path"
done <"$2"
EOF
script "$standins/bin/tailscale" <<'EOF'
#!/bin/sh
echo '{}'
EOF
# A server with AppArmor has this folder; the stand-in for its loader records the call.
install -d -m 0755 /etc/apparmor.d
script "$standins/bin/apparmor_parser" <<'EOF'
#!/bin/sh
echo "apparmor_parser args=[$*]" >>/opt/standins/log/apparmor_parser
EOF
# The package that installs the security updates; it is asked after on every apply.
script "$standins/bin/dpkg-query" <<'EOF'
#!/bin/sh
printf installed
EOF
# There is no systemd as init here, and the accounts' sessions are not the subject.
script "$standins/bin/loginctl" <<'EOF'
#!/bin/sh
EOF

install -d -m 0755 "$stage/tree/units"
echo '[Service]' >"$stage/tree/units/drydock-tunnel.service"
script "$stage/tree/setup.sh" <<'EOF'
#!/bin/sh
# Stands in for the Home Manager switch: records who it ran as, then puts `op` in the profile.
log=/opt/standins/log
echo "setup.sh args=[$*] user=$(id -un) HOME=$HOME USER=$USER LOGNAME=$LOGNAME" >>"$log/setup"
env >>"$log/setup.env"
mkdir -p "$HOME/.nix-profile/bin"
cp /opt/standins/bin/op "$HOME/.nix-profile/bin/op"
printf '#!/bin/sh\n' >"$HOME/.nix-profile/bin/cloudflared"
chmod +x "$HOME/.nix-profile/bin/cloudflared"
EOF
install -m 0644 "$unit_source" "$stage/tree/units/drydock-secrets.service"
echo "$commit" >"$stage/COMMIT"
# What a stage can hold that the bundle must not keep: special bits, write for group or other,
# and another owner.
install -m 4755 /dev/null "$stage/tree/setuid-file"
install -m 2755 /dev/null "$stage/tree/setgid-file"
install -d -m 1777 "$stage/tree/sticky-folder"
install -m 0666 /dev/null "$stage/tree/world-writable-file"
install -o drydock -g drydock -m 0644 /dev/null "$stage/tree/drydocks-file"
# A Nix install has this folder; the tool is kept alive by a link in it.
install -d -m 0755 /nix/var/nix/gcroots

# An image that has the daily security updates off, beside what this one brings of its own.
cat >/etc/apt/apt.conf.d/20auto-upgrades <<'EOF'
APT::Periodic::Update-Package-Lists "0";
APT::Periodic::Unattended-Upgrade "0";
EOF
cat >/etc/apt/apt.conf.d/50unattended-upgrades <<'EOF'
Unattended-Upgrade::Automatic-Reboot "true";
EOF

run "$(request)" plan
same "the plan of an empty machine lists every step in order, in one document, and leaves the tunnel alone" \
	"exit 0 {\"version\":1,\"steps\":[{\"step\":\"bundle\",\"did\":\"changed\"},{\"step\":\"tool\",\"did\":\"changed\"},{\"step\":\"profile\",\"did\":\"changed\"},{\"step\":\"units\",\"did\":\"changed\"},{\"step\":\"tools\",\"did\":\"changed\"},{\"step\":\"sshd\",\"did\":\"changed\"},{\"step\":\"security-updates\",\"did\":\"changed\"}],\"notes\":[\"$tunnel_note\"],\"failed\":null}" \
	"exit $status $output"
plan_output="exit $status $output"

run "$(request)" apply
same "the first apply exits 0, prints one document of the steps it did, and says the same about the tunnel" \
	"$plan_output" "exit $status $output"
same "the first apply leaves no journal" "" \
	"$(cd /var/lib/drydock && ls -d journal 2>/dev/null || true)"

same "the bundle folder is root's and not writable by anyone else" "root:root 755" "$(stat -c '%U:%G %a' "$bundle")"
not_root=$(find "$bundle" -not \( -user root -group root \) -printf '%p %u:%g\n')
same "nothing in the bundle belongs to anyone but root" "" "$not_root"
# 7022 is setuid, setgid, sticky and write for group or other; a link's own mode is always 0777.
loose=$(find "$bundle" -not -type l -perm /7022 -printf '%p %m\n')
same "nothing in the bundle is setuid, setgid, sticky or writable by group or other" "" "$loose"
same "the planted files are in the bundle, root's and without special bits or group and other write" \
	"setuid-file root:root 755
setgid-file root:root 755
sticky-folder root:root 755
world-writable-file root:root 644
drydocks-file root:root 644" \
	"$(cd "$bundle" && stat -c '%n %U:%G %a' setuid-file setgid-file sticky-folder world-writable-file drydocks-file)"
same "the bundle holds the commit" "$commit" "$(cat "$bundle/COMMIT")"
same "the bundle has the made-up tree's script and unit" \
	"755 644" "$(stat -c %a "$bundle/setup.sh") $(stat -c %a "$bundle/units/drydock-secrets.service")"

same "the tool link points at the tool's store folder" "$tool" "$(readlink /var/lib/drydock/server)"
same "the garbage-collector root points at the tool's store folder" "$tool" "$(readlink /nix/var/nix/gcroots/drydock-server)"

same "the profile marker is drydock's, 0600, in a 0700 folder" "drydock:drydock 600 drydock:drydock 700" \
	"$(stat -c '%U:%G %a' "$drydock_dir/applied-commit") $(stat -c '%U:%G %a' "$drydock_dir")"
same "the profile marker holds the commit" "$commit" "$(cat "$drydock_dir/applied-commit")"
same "nobody else can write the bundle" "denied" \
	"$(runuser -u admin -- touch "$bundle/x" 2>/dev/null && echo wrote || echo denied)"

systemctl_line="user=drydock HOME=$home XDG_RUNTIME_DIR=/run/user/$uid"
same "the unit was reloaded and enabled as drydock, with its runtime folder" \
	"systemctl args=[--user daemon-reload] $systemctl_line
systemctl args=[--user enable $bundle/units/drydock-secrets.service] $systemctl_line
systemctl args=[reload ssh] user=root HOME=/root XDG_RUNTIME_DIR=" \
	"$(cat "$standins/log/systemctl")"
as_drydock env PATH="$standins/bin:/usr/bin:/bin" systemctl --user is-enabled drydock-secrets.service ||
	fail "the unit is enabled for drydock"
ok "the unit is enabled for drydock"
same "the AppArmor profile for Nix's podman is root's, 0644, and was loaded" \
	"root 644 apparmor_parser args=[-r /etc/apparmor.d/drydock-podman]" \
	"$(stat -c '%U %a' /etc/apparmor.d/drydock-podman) $(cat "$standins/log/apparmor_parser")"
same "setup.sh ran as drydock with its home, user and login name set" \
	"setup.sh args=[] user=drydock HOME=$home USER=drydock LOGNAME=drydock" "$(cat "$standins/log/setup")"
same "op was not run: no app has secrets" "no" "$([ -e "$standins/log/op" ] && echo yes || echo no)"

# What the real apt makes of the settings, over an image whose own files say otherwise.
setting() { apt-config dump --format '%v%n' "$1"; }
same "the daily lists and security updates are on, and no update restarts the server" "1 1 1 false" \
	"$(setting APT::Periodic::Enable) $(setting APT::Periodic::Update-Package-Lists) $(setting APT::Periodic::Unattended-Upgrade) $(setting Unattended-Upgrade::Automatic-Reboot)"
same "Ubuntu's security updates are among those installed, also when the image names none" \
	"\${distro_id}:\${distro_codename}-security" "$(setting Unattended-Upgrade::Allowed-Origins | grep .)"

# A package whose new version brings another version of a file edited on the machine. No terminal,
# and nothing tells debconf or dpkg that nobody is there.
for version in 1 2; do
	install -d "/tmp/deb-$version/DEBIAN" "/tmp/deb-$version/etc"
	printf 'Package: drydock-scenario\nVersion: %s\nArchitecture: all\nMaintainer: nobody\nDescription: a file to edit\n' "$version" \
		>"/tmp/deb-$version/DEBIAN/control"
	echo /etc/drydock-scenario.conf >"/tmp/deb-$version/DEBIAN/conffiles"
	echo "from version $version" >"/tmp/deb-$version/etc/drydock-scenario.conf"
	dpkg-deb --build "/tmp/deb-$version" "/tmp/drydock-scenario-$version.deb" >/dev/null
done
apt-get -qq install /tmp/drydock-scenario-1.deb </dev/null >/tmp/apt.log 2>&1 || fail "version 1 installs" "$(cat /tmp/apt.log)"
echo edited >/etc/drydock-scenario.conf
apt-get -qq install /tmp/drydock-scenario-2.deb </dev/null >/tmp/apt.log 2>&1 || fail "version 2 installs" "$(cat /tmp/apt.log)"
same "an upgrade keeps a configuration file edited on the machine, and asks nothing" "ii 2 edited" \
	"$(dpkg -l drydock-scenario | awk 'END { print $1, $3 }') $(cat /etc/drydock-scenario.conf)"

# The Mac sends the tunnel's token in the request: drydock-server places it as drydock, then
# installs, enables and starts the unit.
run "$(request "" "$tunnel_token")" apply
same "an apply with the tunnel's token places it and installs, enables and restarts the tunnel" \
	'exit 0 {"version":1,"steps":[{"step":"tunnel-token","did":"created"},{"step":"tunnel-unit","did":"changed"},{"step":"tunnel-enable","did":"changed"},{"step":"tunnel-restart","did":"changed"}],"notes":[],"failed":null}' \
	"exit $status $output"
same "the tunnel's token is drydock's, 0600, in a 0700 folder, and is what was sent" \
	"drydock:drydock 600 drydock:drydock 700 $tunnel_token" \
	"$(stat -c '%U:%G %a' "$drydock_dir/tunnel-token") $(stat -c '%U:%G %a' "$drydock_dir") $(cat "$drydock_dir/tunnel-token")"
same "the tunnel's token is in no argument or environment a stand-in recorded" "" "$(grep -rlF -- "$tunnel_token" "$standins/log" || true)"
same "the tunnel unit is root's and the tunnel is enabled for drydock" "root:root 644 yes" \
	"$(stat -c '%U:%G %a' /etc/systemd/user/drydock-tunnel.service) $([ -e "$standins/log/enabled-drydock-tunnel.service" ] && echo yes || echo no)"

# Everything above has been read, so this is the state a second run must leave as it is.
state=$(snapshot)
written=$(records)
run "$(request)" plan
same "a second plan is an empty document" "exit 0 $empty" "exit $status $output"
run "$(request)" apply
same "a second apply is an empty document" "exit 0 $empty" "exit $status $output"
same "a second plan and apply change no file, mode, owner or link" "$state" "$(snapshot)"
same "a second plan and apply start no stand-in" "$written" "$(records)"

# The victim is root's: root following the link would write it; drydock following it could not.
victim=/etc/drydock-victim
echo keep >"$victim"
as_drydock ln -sfn "$victim" "$drydock_dir/applied-commit"
echo "$next_commit" >"$stage/COMMIT"
run "$(request)" apply
same "the apply of a new commit over a planted link exits 0 and reports what the new commit moves" \
	'exit 0 {"version":1,"steps":[{"step":"bundle","did":"changed"},{"step":"profile","did":"changed"},{"step":"units","did":"changed"},{"step":"tools","did":"changed"}],"notes":[],"failed":null}' \
	"exit $status $output"
same "a link planted at the marker leaves the file it points at as it was" "keep 644 root" \
	"$(cat "$victim") $(stat -c '%a %U' "$victim")"
same "the apply replaced the planted link with a marker holding the new commit" \
	"regular file drydock $next_commit" \
	"$(stat -c '%F %U' "$drydock_dir/applied-commit") $(cat "$drydock_dir/applied-commit")"

# The apps, with the real useradd, usermod and userdel.
state_file=/var/lib/drydock/state.json

# desired <app>[:<key letter>]...: alpha has the alpha key, the others the hearth key.
desired() {
	local sep='' spec app key port=18080
	apps_json=''
	for spec; do
		app=${spec%%:*}
		key=$key_h
		{ [ "$app" = alpha ] || [ "${spec#*:}" = a ]; } && key=$key_a
		[ "${spec#*:}" = h ] && key=$key_h
		apps_json+="$sep\"$app\":{\"login_key\":\"$key\",\"port\":$((port++)),\"private\":null,\"environment\":\"env$app\",\"environment_token\":@token@}"
		sep=,
	done
}

# The token, user, key and secrets-folder steps of the last document, joined by |; a document with a
# failure is shown whole instead.
app_steps() {
	case $output in
	*'"failed":null}') ;;
	*)
		echo "$output"
		return
		;;
	esac
	{ grep -oE '\{"step":"(app-token|user|key|secrets-folder)"[^}]*\}' <<<"$output" || true; } | paste -sd'|'
}

desired alpha hearth
run "$(request "$token")" apply
two_apps_output=$output
same "the first apply of two apps exits 0" 0 "$status"
same "the first apply of two apps lists what it creates, in order" \
	'{"step":"app-token","app":"alpha","did":"created"}|{"step":"app-token","app":"hearth","did":"created"}|{"step":"user","app":"alpha","did":"created","uid":58717}|{"step":"key","app":"alpha","did":"changed"}|{"step":"secrets-folder","app":"alpha","did":"changed"}|{"step":"user","app":"hearth","did":"created","uid":51391}|{"step":"key","app":"hearth","did":"changed"}|{"step":"secrets-folder","app":"hearth","did":"changed"}' "$(app_steps)"
same "the apps have the ids their names give and a bash shell" "58717 51391 /bin/bash" \
	"$(id -u app-alpha) $(id -u app-hearth) $(getent passwd app-alpha | cut -d: -f7)"
same "an app's group id is its user id" "58717 51391" "$(id -g app-alpha) $(id -g app-hearth)"
same "an app's key file is root's, 0644, and holds its options and the key" "root 644 restrict,pty $key_a" \
	"$(stat -c '%U %a' /etc/ssh/drydock-keys/app-alpha) $(cat /etc/ssh/drydock-keys/app-alpha)"
same "an app's home is private to its user" "app-alpha 700" "$(stat -c '%U %a' /home/app-alpha)"
same "each app has exactly one range of subordinate ids, from its id, in both files" \
	"app-alpha:2737357312:65536|app-hearth:2257240576:65536 app-alpha:2737357312:65536|app-hearth:2257240576:65536" \
	"$(grep -E '^app-(alpha|hearth):' /etc/subuid | sort | paste -sd'|') $(grep -E '^app-(alpha|hearth):' /etc/subgid | sort | paste -sd'|')"
same "the tmpfiles file has the two parents and a line per app" \
	"d /run/drydock 0755 root root -|d /run/drydock/secrets 0755 root root -|d /run/drydock/secrets/app-alpha 0750 drydock app-alpha -|d /run/drydock/secrets/app-hearth 0750 drydock app-hearth -" \
	"$(paste -sd'|' /etc/tmpfiles.d/drydock.conf)"
same "the state is root's and 0644, and holds both ids" "root 644 2" \
	"$(stat -c '%U %a' $state_file) $(grep -c -E '58717|51391' $state_file)"
# What each app's file must hold: the stand-in `op` answers with the Environment it was asked for.
secrets_of() { printf 'FROM=env%s\nKEY=%s\n' "$1" "$secret"; }
secrets_file() { echo "/run/drydock/secrets/app-$1/secrets.env"; }
same "the apply had the unit read each app's secrets from the app's own Environment" \
	"$(secrets_of alpha) $(secrets_of hearth)" \
	"$(cat "$(secrets_file alpha)") $(cat "$(secrets_file hearth)")"
# may_read <user> <file>
may_read() { runuser -u "$1" -- cat "$2" >/dev/null 2>&1 && echo read || echo denied; }
for pair in alpha:hearth hearth:alpha; do
	app=${pair%:*} other=${pair#*:}
	same "$app reads its own secrets, and neither those of $other nor a token" "$(secrets_of "$app") denied denied denied" \
		"$(runuser -u "app-$app" -- cat "$(secrets_file "$app")") $(may_read "app-$app" "$(secrets_file "$other")") $(may_read "app-$app" "$drydock_dir/app-tokens/$app") $(may_read "app-$app" "$drydock_dir/app-tokens/$other")"
done
tokens_dir=$drydock_dir/app-tokens
same "each token is drydock's, 0600, in a 0700 folder, and is what was sent" \
	"drydock:drydock 600 drydock:drydock 600 drydock:drydock 700 $token $token" \
	"$(stat -c '%U:%G %a' "$tokens_dir/alpha") $(stat -c '%U:%G %a' "$tokens_dir/hearth") $(stat -c '%U:%G %a' "$tokens_dir") $(cat "$tokens_dir/alpha") $(cat "$tokens_dir/hearth")"
same "admin cannot read a token" "denied" "$(may_read admin "$tokens_dir/alpha")"
same "op ran as drydock, with the token in its environment" \
	"user=drydock token present=yes sha256=$(printf %s "$token" | sha256sum | cut -d' ' -f1)" \
	"$(grep -o 'user=.*' "$standins/log/op" | sort -u) $(grep '^token' "$standins/log/op" | sort -u)"
same "the token and the values are in no argument, environment or output a stand-in recorded" "" \
	"$(grep -rlF -e "$token" -e "$secret" "$standins/log" || true)"
same "the token is in no file but the two" "$tokens_dir/alpha|$tokens_dir/hearth" \
	"$(grep -rlF -- "$token" "$bundle" /var/lib/drydock /run/drydock "$home" | sort | paste -sd'|')"
same "the values are in no file but the apps' own" "$(secrets_file alpha)|$(secrets_file hearth)" \
	"$(grep -rlF -- "$secret" "$bundle" /var/lib/drydock /run/drydock "$home" | sort | paste -sd'|')"
same "neither is in what the apply printed" "" "$(grep -F -e "$token" -e "$secret" <<<"$two_apps_output" || true)"

run "$(request "$next_token")" apply
same "another token replaces the one the server holds" \
	'{"step":"app-token","app":"alpha","did":"changed"}|{"step":"app-token","app":"hearth","did":"changed"}' "$(app_steps)"
same "the replaced token is drydock's, 0600, and is what was sent" "drydock:drydock 600 $next_token" \
	"$(stat -c '%U:%G %a' "$tokens_dir/alpha") $(cat "$tokens_dir/alpha")"

# As a restart does: /run is empty, the folders are made again, the unit's command runs.
restart() {
	rm -rf /run/drydock
	"$standins/bin/systemd-tmpfiles" --create /etc/tmpfiles.d/drydock.conf
}
start_unit() { as_drydock env HOME="$home" PATH="$standins/bin:/usr/bin:/bin" systemctl --user start drydock-secrets.service; }

# A restart empties /run. systemd-tmpfiles then makes the folders again from the file in /etc, and
# drydock's user manager starts the enabled unit: here the stand-ins do both, the unit's command is
# the real one, and nobody sends a request.
restart
same "a restart leaves no app its secrets file" "no no" \
	"$([ -e "$(secrets_file alpha)" ] && echo yes || echo no) $([ -e "$(secrets_file hearth)" ] && echo yes || echo no)"
start_unit ||
	fail "the unit's command succeeds after a restart" "$(cat "$standins/log/unit")"
same "after a restart the unit's own command brings each app's secrets back" \
	"$(secrets_of alpha) $(secrets_of hearth)" \
	"$(cat "$(secrets_file alpha)") $(cat "$(secrets_file hearth)")"
# One app's token is refused: the other app's secrets stay, and come back after a restart.
one_refused=$(request "$next_token" | sed 's|\("environment":"envhearth","environment_token":\)"[^"]*"|\1"'"$refused_token"'"|')
run "$one_refused" apply
same "a token that 1Password refuses is placed for its app alone" \
	'{"step":"app-token","app":"hearth","did":"changed"}' "$(app_steps)"
same "the other app's secrets are still in place" "$(secrets_of alpha)" "$(cat "$(secrets_file alpha)")"
restart
! start_unit || fail "the unit says that an app waits for its secrets"
same "after a restart the app with the good token has its secrets and the other has none" "$(secrets_of alpha) no" \
	"$(cat "$(secrets_file alpha)") $([ -e "$(secrets_file hearth)" ] && echo yes || echo no)"
run "$(request)" apply
same "an apply goes through and has one note, which names the app" "0 yes 1 yes" \
	"$status $(grep -q '"steps":\[\],.*"failed":null}$' <<<"$output" && echo yes) $(grep -o 'could not be read from 1Password' <<<"$output" | wc -l | tr -d ' ') $(grep -q '"notes":\["hearth: ' <<<"$output" && echo yes)"
run "$(request "$next_token")" apply
same "a good token brings the app its secrets in the same apply" "$(secrets_of hearth)" "$(cat "$(secrets_file hearth)")"

same "an app cannot enter another app's home" "denied" \
	"$(runuser -u app-alpha -- ls /home/app-hearth >/dev/null 2>&1 && echo entered || echo denied)"
same "an app's user cannot read the tunnel's token, which is there" "present denied" \
	"$([ -e "$drydock_dir/tunnel-token" ] && echo present) $(runuser -u app-alpha -- cat "$drydock_dir/tunnel-token" >/dev/null 2>&1 && echo read || echo denied)"

# What the real sshd reads for each kind of user, with the drop-ins drydock wrote. MaxSessions
# follows the drop-in in the main file: it must reach every user, so the Match block ends with
# the drop-in.
install -d -m 0755 /run/sshd /var/empty
getent passwd sshd >/dev/null || useradd -r -d /var/empty -s /usr/sbin/nologin sshd
"$ssh_dir/bin/ssh-keygen" -q -t ed25519 -N '' -f /tmp/sshd-hostkey
printf 'Include /etc/ssh/sshd_config.d/*.conf\nMaxSessions 3\n' >/tmp/sshd_config
# sshd_setting <user> <setting>: the value sshd gives that user.
sshd_setting() {
	"$ssh_dir/bin/sshd" -T -f /tmp/sshd_config -h /tmp/sshd-hostkey -C "user=$1,host=x,addr=127.0.0.1" |
		awk -v key="$2" 'tolower($1) == key { $1 = ""; print substr($0, 2) }'
}
same "an app's login keys are the root-owned key file and nothing else" "/etc/ssh/drydock-keys/%u" \
	"$(sshd_setting app-alpha authorizedkeysfile)"
same "admin and drydock keep the keys of their own homes" \
	"/etc/ssh/drydock-keys/%u .ssh/authorized_keys|/etc/ssh/drydock-keys/%u .ssh/authorized_keys" \
	"$(sshd_setting admin authorizedkeysfile)|$(sshd_setting drydock authorizedkeysfile)"
same "a setting after the drop-in reaches app users and the others alike" "3 3 3" \
	"$(sshd_setting app-alpha maxsessions) $(sshd_setting admin maxsessions) $(sshd_setting drydock maxsessions)"
same "an app's login and the admin's may offer 100 keys" "100 100" \
	"$(sshd_setting app-alpha maxauthtries) $(sshd_setting admin maxauthtries)"

# A real login: an app finds the shared tools by their bare name, and another user does not
# get that PATH. The app account is made here and removed again, so no later check sees it.
install -d -m 0755 "$standins/app/bin"
script "$standins/app/bin/podman" <<'EOF'
#!/bin/sh
EOF
"$ssh_dir/bin/ssh-keygen" -q -t ed25519 -N '' -f /tmp/login-key
useradd -m -s /bin/sh app-login
usermod -p '*' app-login
usermod -p '*' admin
printf 'restrict %s\n' "$(cat /tmp/login-key.pub)" >/etc/ssh/drydock-keys/app-login
install -d -m 0700 -o admin -g admin /home/admin/.ssh
install -m 0600 -o admin -g admin /tmp/key-admin.pub /home/admin/.ssh/authorized_keys
# After a refused login, sshd turns the same address away for some seconds. Logins are refused here
# on purpose, so that is off.
"$ssh_dir/bin/sshd" -D -e -f /tmp/sshd_config -h /tmp/sshd-hostkey -o ListenAddress=127.0.0.1 \
	-o PerSourcePenalties=no -p 2222 2>/tmp/sshd.log &
sshd_pid=$!
for _ in $(seq 100); do
	(exec 3<>/dev/tcp/127.0.0.1/2222) 2>/dev/null && break
	sleep 0.1
done
# login <key> <user> <command> [<option of ssh>...]: runs the command over a real SSH login as the
# user, with that key and no other.
login() {
	"$ssh_dir/bin/ssh" -i "$1" -p 2222 -o IdentitiesOnly=yes -o BatchMode=yes \
		-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR "${@:4}" -l "$2" 127.0.0.1 "$3" </dev/null
}
same "an SSH login as an app finds podman by its bare name, in the tools' profile" \
	"$app_profile/bin/podman" "$(login /tmp/login-key app-login 'command -v podman' || cat /tmp/sshd.log)"
same "an SSH login as another user does not find it" "ran" "$(login /tmp/key-admin admin 'echo ran; command -v podman' || true)"

# Which key opens which account. The container has no PAM, without which sshd refuses an account
# whose password is locked, as useradd leaves it.
usermod -p '*' app-alpha
usermod -p '*' app-hearth
# opens <key> <user>: the user the login ran as, or `refused`.
opens() { login "/tmp/key-$1" "$2" 'id -un' 2>/dev/null || echo refused; }
# terminal <key> <user>: whether a login that insists on a terminal gets one; ssh gives up without.
terminal() { login "/tmp/key-$1" "$2" 'test -t 0 && echo -n terminal' -tt 2>/dev/null || echo none; }
same "an app's key opens its own account, and no other app or admin" "app-alpha refused refused" \
	"$(opens alpha app-alpha) $(opens alpha app-hearth) $(opens alpha admin)"
same "the admin key opens admin and no app" "admin refused" "$(opens admin admin) $(opens admin app-alpha)"
same "an app's key gets a terminal" "terminal" "$(terminal alpha app-alpha)"
runuser -u app-alpha -- sh -c 'umask 077; mkdir -p ~/.ssh; cat >~/.ssh/authorized_keys' </tmp/key-planted.pub
same "a key an app puts in its own home opens nothing" "refused refused refused" \
	"$(opens planted app-alpha) $(opens planted app-hearth) $(opens planted admin)"
rm -r /home/app-alpha/.ssh

# An agent like the owner's, which offers dozens of other keys first.
eval "$("$ssh_dir/bin/ssh-agent" -s)" >/dev/null
for n in $(seq 60); do
	"$ssh_dir/bin/ssh-keygen" -q -t ed25519 -N '' -f "/tmp/other-$n"
	"$ssh_dir/bin/ssh-add" -q "/tmp/other-$n"
done
"$ssh_dir/bin/ssh-add" -q /tmp/key-alpha /tmp/key-admin
# agent_login <user> <command> [<option of ssh>...]: the same with every key of the agent in turn.
agent_login() {
	"$ssh_dir/bin/ssh" -p 2222 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
		-o LogLevel=ERROR "${@:3}" "$1@127.0.0.1" "$2" </dev/null
}
same "the login works for an app and for admin after 60 other keys" "app-alpha admin" \
	"$(agent_login app-alpha 'id -un') $(agent_login admin 'id -un')"
# shellcheck disable=SC2016 # the server's shell reads the variable
agent_seen='test -S "$SSH_AUTH_SOCK" && echo yes || echo no'
same "a forwarded ssh-agent reaches admin and no app" "yes no" \
	"$(agent_login admin "$agent_seen" -A) $(agent_login app-alpha "$agent_seen" -A)"
# -W asks the server for a connection to an address: here sshd itself, which greets.
greeting() { timeout 10 "$ssh_dir/bin/ssh" -i "/tmp/key-$1" -p 2222 -o IdentitiesOnly=yes -o BatchMode=yes \
	-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -W 127.0.0.1:2222 -l "$2" 127.0.0.1 </dev/null 2>/dev/null | head -c 4 || true; }
same "a port is forwarded for admin and for no app" "SSH- " "$(greeting admin admin) $(greeting alpha app-alpha)"
"$ssh_dir/bin/ssh-agent" -k >/dev/null
unset SSH_AUTH_SOCK SSH_AGENT_PID

userdel -r app-login 2>/dev/null || true
rm -f /etc/ssh/drydock-keys/app-login

# A server as drydock 0.7.0 leaves it: its key lines and its one sshd file.
reload_sshd() { # the stand-in systemctl reloads nothing
	kill -HUP "$sshd_pid"
	sleep 0.5
	for _ in $(seq 100); do
		(exec 3<>/dev/tcp/127.0.0.1/2222) 2>/dev/null && break
		sleep 0.1
	done
}
printf 'restrict %s\n' "$key_a" >/etc/ssh/drydock-keys/app-alpha
printf 'restrict %s\n' "$key_h" >/etc/ssh/drydock-keys/app-hearth
rm /etc/ssh/sshd_config.d/05-drydock-tries.conf
reload_sshd
same "0.7.0 gives an app's key a login without a terminal, and 6 tries" "app-alpha none 6" \
	"$(opens alpha app-alpha) $(terminal alpha app-alpha) $(sshd_setting app-alpha maxauthtries)"
run "$(request)" apply
same "an apply gives a server set up by 0.7.0 the tries and the terminal" \
	'exit 0 {"version":1,"steps":[{"step":"sshd","did":"changed"},{"step":"key","app":"alpha","did":"changed"},{"step":"key","app":"hearth","did":"changed"}],"notes":[],"failed":null}' "exit $status $output"
reload_sshd
same "the key then gets a terminal, and 100 tries" "terminal 100" \
	"$(terminal alpha app-alpha) $(sshd_setting app-alpha maxauthtries)"
run "$(request)" plan
same "the plan after it is an empty document" "exit 0 $empty" "exit $status $output"
kill "$sshd_pid"
wait "$sshd_pid" || true

app_world() { { cat /etc/passwd /etc/shadow /etc/group /etc/subuid /etc/subgid; snapshot; } | sha256sum; }
apps_before=$(app_world)
run "$(request)" apply
same "a second apply of the same apps is an empty document" "exit 0 $empty" "exit $status $output"
same "a second apply of the same apps changes no account, file or link" "$apps_before" "$(app_world)"

desired alpha
run "$(request)" apply
same "an app taken from the desired set is retired" '{"step":"app-token","app":"hearth","did":"removed"}|{"step":"user","app":"hearth","did":"removed","uid":51391}' "$(app_steps)"
same "a retired app's token and secrets are gone, and the other app's stay" "no no yes yes" \
	"$(for f in "$tokens_dir/hearth" "$(secrets_file hearth)" "$tokens_dir/alpha" "$(secrets_file alpha)"; do [ -e "$f" ] && echo yes || echo no; done | paste -sd' ')"
same "a retired app keeps its home and id, is expired and has no login shell" \
	"51391 yes 1 /usr/sbin/nologin" \
	"$(id -u app-hearth) $([ -d /home/app-hearth ] && echo yes || echo no) $(getent shadow app-hearth | cut -d: -f8) $(getent passwd app-hearth | cut -d: -f7)"
same "a retired app's key file is empty" "0" "$(stat -c %s /etc/ssh/drydock-keys/app-hearth)"

desired alpha hearth
run "$(request "$next_token")" apply
same "a retired app that returns is restored, and gets its token and secrets folder again" \
	'{"step":"app-token","app":"hearth","did":"created"}|{"step":"user","app":"hearth","did":"changed","uid":51391}|{"step":"key","app":"hearth","did":"changed"}|{"step":"secrets-folder","app":"hearth","did":"changed"}' "$(app_steps)"
same "a restored app has its id, no expiry and its shell again" "51391  /bin/bash" \
	"$(id -u app-hearth) $(getent shadow app-hearth | cut -d: -f8) $(getent passwd app-hearth | cut -d: -f7)"

# A link an app plants moves no write of root's: the key file is root's, written by rename.
victim_dir=/etc/drydock-victim-folder
install -d -m 0755 "$victim_dir"
runuser -u app-alpha -- ln -sfn "$victim_dir" /home/app-alpha/.ssh
desired alpha:h hearth
run "$(request)" apply
same "a key change over a link planted in the home is applied" '{"step":"key","app":"alpha","did":"changed"}' "$(app_steps)"
same "the link planted in the home moved no write of root's" "" "$(ls -A "$victim_dir")"
same "the new key is in the root-owned key file" "root 644 restrict,pty $key_h" \
	"$(stat -c '%U %a' /etc/ssh/drydock-keys/app-alpha) $(cat /etc/ssh/drydock-keys/app-alpha)"

desired alpha
run "$(request)" apply
admin purge alpha
same "an app that is not retired cannot be purged" "1 drydock-server: purge: alpha is not a retired app" "$status $output"
admin purge hearth
same "a retired app is purged: its account and home go" "0 purge hearth no no" \
	"$status $output $(id app-hearth >/dev/null 2>&1 && echo yes || echo no) $([ -e /home/app-hearth ] && echo yes || echo no)"
same "a purged app's id stays in the state" "1" "$(grep -c 51391 $state_file)"
admin purge hearth
same "purging again prints nothing" "0 " "$status $output"
admin purge Bad
same "a name that is not an app's is a usage error" 2 "$status"
admin_status=0
runuser -u admin -- "$bin" purge alpha >/dev/null 2>&1 || admin_status=$?
same "an ordinary user cannot purge" 1 "$admin_status"

admin set-hash "$hash"
same "set-hash records the hash" "0 hash $hash 1" "$status $output $(grep -c "$hash" $state_file)"
admin set-hash "$hash"
same "recording the same hash again prints nothing" "0 " "$status $output"

# One request is the whole input: a key it does not know is refused before anything is printed
# or done.
bad_request=$(request | sed 's/"version":1,/"version":1,"desired":1,/')
status=0
stdout=$(server plan <<<"$bad_request" 2>/dev/null) || status=$?
same "a request with an unknown key makes plan exit 2 and print nothing on standard output" "2 " "$status $stdout"

# A reload of sshd that fails is a note, not a failure: the drop-in is written so the step is
# reported, but sshd did not read it, so the journal keeps the reload open and the next plan
# lists the step again. A drop-in that differs from the wanted text makes the step due.
dropin=/etc/ssh/sshd_config.d/10-drydock.conf
echo '# stale' >>"$dropin"
: >"$standins/reload-fails"
run "$(request)" apply
same "an apply whose sshd reload fails exits 0, reports the step and notes the failure" \
	'exit 0 {"version":1,"steps":[{"step":"sshd","did":"changed"}],"notes":["could not reload sshd"],"failed":null}' "exit $status $output"
rm "$standins/reload-fails"
run "$(request)" plan
same "the plan after a failed reload lists sshd again" \
	'exit 0 {"version":1,"steps":[{"step":"sshd","did":"changed"}],"notes":[],"failed":null}' "exit $status $output"
run "$(request)" apply
same "the next apply reloads sshd" \
	'exit 0 {"version":1,"steps":[{"step":"sshd","did":"changed"}],"notes":[],"failed":null}' "exit $status $output"
same "an apply that reloaded sshd leaves no journal" "no" "$([ -e /var/lib/drydock/journal ] && echo yes || echo no)"

# An apply killed in the middle of the reload leaves its start in the journal; the rerun of the
# same request does the step again and the journal is gone afterwards.
echo '# stale' >>"$dropin"
: >"$standins/kill-on-reload"
status=0
output=$(server apply <<<"$(request)" 2>/dev/null) || status=$?
same "an apply killed during the sshd reload prints no document" "137 " "$status $output"
same "the journal of the killed apply holds the start of the reload and nothing else" \
	"starting sshd-reload
." "$(cat /var/lib/drydock/journal; echo .)"
run "$(request)" plan
same "the plan after a killed reload lists sshd" \
	'exit 0 {"version":1,"steps":[{"step":"sshd","did":"changed"}],"notes":[],"failed":null}' "exit $status $output"
run "$(request)" apply
same "the apply after a killed reload reports sshd" \
	'exit 0 {"version":1,"steps":[{"step":"sshd","did":"changed"}],"notes":[],"failed":null}' "exit $status $output"
same "the journal is gone after the apply that finished the reload" "no" "$([ -e /var/lib/drydock/journal ] && echo yes || echo no)"
run "$(request)" plan
same "the plan after the finished reload has no sshd step" "exit 0 $empty" "exit $status $output"

# A state the program cannot read (a version it does not know) is refused before anything
# changes, by plan and apply alike, as a document that names the state step.
cp "$state_file" /tmp/state.json.kept
printf '{"version":2,"apps":{}}\n' >"$state_file"
before=$(snapshot)
written=$(records)
state_prefix='{"version":1,"steps":[],"notes":[],"failed":{"step":"state","message":"'
for command in plan apply; do
	run "$(request "$token" "$tunnel_token")" "$command"
	same "$command over a state of an unknown version exits 0 and fails at the state step, naming the state file and the version" "0 yes yes yes" \
		"$status $([ "${output:0:${#state_prefix}}" = "$state_prefix" ] && echo yes || echo no) $(grep -qF "$state_file" <<<"$output" && echo yes || echo no) $(grep -qF 'version 2' <<<"$output" && echo yes || echo no)"
	same "$command over a state of an unknown version changed no file, mode, owner or link and started no stand-in" \
		"$before $written" "$(snapshot) $(records)"
done
cp /tmp/state.json.kept "$state_file"
run "$(request)" apply
same "an apply over the restored state is an empty document" "exit 0 $empty" "exit $status $output"

echo "scenario passed"
