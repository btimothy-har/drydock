#!/usr/bin/env bash
# dev/deploy-docs against a server of the test's own: a real sshd, an account with a login key as
# drydock gives an app, and the pinned nginx with the config of dev/docs-server/. It needs no key
# and reaches no tailnet: Tailscale and what installs it are stand-ins.
#
#   run.sh           in an unprivileged container made from the web server's image, with stand-ins
#                    for systemctl and podman. Needs podman.
#   run.sh --here    this machine is the server, with its real systemd and podman. It makes an
#                    account and stops the machine's sshd, so it runs as root on a CI machine only.
# The stand-ins' programs are in single quotes.
# shellcheck disable=SC2016
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
dev=$(cd "$here/../.." && pwd)
unit_file=$dev/docs-server/manual.service

if [ $# -eq 0 ]; then
	image=$(grep -o '[^ ]*@sha256:[0-9a-f]*' "$unit_file")
	box=drydock-deploy-docs-$$
	trap 'podman rm -f -t 0 "$box" >/dev/null 2>&1 || true' EXIT
	podman run -d --init --name "$box" --add-host orchard.example.test:127.0.0.1 \
		--add-host elsewhere.example.test:127.0.0.1 "$image" sleep 1800 >/dev/null
	podman exec "$box" apk add -q bash coreutils curl findutils flock grep jq openssh runuser sed shadow tar
	podman exec "$box" mkdir -p /repo/recipe/server /repo/dev/tests
	podman cp "$dev/deploy-docs" "$box:/repo/dev/"
	podman cp "$dev/docs-server" "$box:/repo/dev/"
	podman cp "$here" "$box:/repo/dev/tests/"
	podman cp "$dev/../recipe/server/pins.json" "$box:/repo/recipe/server/"
	podman exec "$box" bash /repo/dev/tests/deploy-docs/run.sh --stand-in
	exit
fi

mode=$1
case $mode in
--here)
	if [ "${CI:-}" != true ] || [ "$(id -u)" != 0 ]; then
		echo "$0: runs as root on a CI machine only" >&2
		exit 2
	fi
	port=18080
	;;
# nginx has the container's port to itself, without podman in between.
--stand-in) port=8080 ;;
*) exit 2 ;;
esac

work=$(mktemp -d)
chmod 755 "$work"
account=app-docs
host=orchard.example.test
# Resolves, and is no machine of the tailnet.
elsewhere=elsewhere.example.test
secret=exampleClientSecret
home=/home/$account
all=$work/all
: >"$all"

fail() {
	echo "FAIL: $*" >&2
	echo "--- the last run" >&2
	cat "$work/out" >&2 || true
	echo "--- the server's side" >&2
	cat "$home/manual/deploy.log" >&2 || true
	[ "$mode" != --here ] || journalctl "_UID=$(id -u "$account")" --no-pager -n 40 >&2 || true
	exit 1
}
trap 'fail "line $LINENO: $BASH_COMMAND"' ERR

# The server.
useradd -m -s /bin/bash "$account"
usermod -p '*' "$account"
ssh-keygen -q -t ed25519 -N '' -C "login key $host" -f "$work/login"
ssh-keygen -q -t ed25519 -N '' -C '' -f "$work/other"
ssh-keygen -q -t ed25519 -N '' -C '' -f "$work/host"
mkdir -p "$work/keys"
echo "restrict,pty $(cat "$work/login.pub")" >"$work/keys/$account"
cat >"$work/sshd_config" <<CONFIG
ListenAddress 127.0.0.1
HostKey $work/host
AuthorizedKeysFile $work/keys/%u
StrictModes no
PasswordAuthentication no
PidFile $work/sshd.pid
SetEnv PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
CONFIG
if [ "$mode" = --here ]; then
	echo 'UsePAM yes' >>"$work/sshd_config"
	command -v sshd >/dev/null || apt-get install -y openssh-server >/dev/null
	systemctl stop ssh.socket ssh.service 2>/dev/null || true
	echo "127.0.0.1 $host $elsewhere" >>/etc/hosts
	# A runner's AppArmor keeps an account from making a user namespace, as a server's does not.
	sysctl -qw kernel.apparmor_restrict_unprivileged_userns=0
	# The runner's image gives every login the folders of its own account.
	sed -i '/^XDG_/d' /etc/environment
	loginctl enable-linger "$account"
else
	chown "$account" /srv /var/cache/nginx
	cat >/usr/local/bin/podman <<'SH'
#!/bin/bash
# Runs the command of the image's container here: this machine was made from that image.
[ "$1" != stop ] || exit 0
while [[ $1 != *@sha256:* ]]; do
	if [ "$1" = -v ]; then
		IFS=: read -r from to _ <<<"$2"
		ln -sfn "$from" "$to"
	fi
	shift
done
exec "${@:2}"
SH
	cat >/usr/local/bin/systemctl <<'SH'
#!/bin/bash
pid=$HOME/unit.pid
case $2 in
is-active) kill -0 "$(cat "$pid")" ;;
restart)
	if kill "$(cat "$pid")"; then while kill -0 "$(cat "$pid")"; do sleep 0.05; done; fi
	line=$(sed -n "s#%h#$HOME#g; s/^ExecStart=//p" "$HOME/.config/systemd/user/manual.service")
	setsid $line >>"$HOME/nginx.log" 2>&1 </dev/null 9>&- &
	echo $! >"$pid"
	;;
show) cat "$pid" ;;
esac
SH
	chmod +x /usr/local/bin/podman /usr/local/bin/systemctl
fi
# After the stop of the machine's own, which takes this folder away.
mkdir -p /run/sshd
sshd_up() { "$(command -v sshd)" -f "$work/sshd_config"; }
sshd_down() {
	kill "$(cat "$work/sshd.pid")"
	while [ -e "$work/sshd.pid" ]; do sleep 0.1; done
}
sshd_up
as_app() { runuser -u "$account" -- env -i -C "$home" PATH="$PATH" HOME="$home" XDG_RUNTIME_DIR="/run/user/$(id -u "$account")" "$@"; }

# The runner's programs: ssh can be cut, and the others are stand-ins that note how they are called.
mkdir "$work/bin"
real_ssh=$(command -v ssh)
cat >"$work/bin/ssh" <<SH
#!/bin/bash
n=\$((\$(cat "$work/connection") + 1))
echo "\$n" >"$work/connection"
case \$(cat "$work/cut") in
"\$n before") exit 255 ;;
"\$n short") head -c 100000 | "$real_ssh" "\$@"; exit 255 ;;
"\$n after") "$real_ssh" "\$@"; exit 255 ;;
esac
exec "$real_ssh" "\$@"
SH
cat >"$work/bin/tailscale" <<SH
#!/bin/bash
echo "tailscale \$*" >>"$work/calls"
case \$1 in
ip)
	case \$3 in
	$host | ${host%%.*} | 127.0.0.1) echo 127.0.0.1; exit ;;
	*) echo "no peer or service found with IP 127.0.0.1" >&2; exit 1 ;;
	esac
	;;
nc) exec nc "\$2" "\$3" ;;
esac
echo "$host at 127.0.0.1"
[ "\$1" = up ] || exit 0
file=\${2#--auth-key=file:}
echo "key \$(stat -c %a "\$file") \$(cat "\$file")" >>"$work/calls"
[ ! -e "$work/no-tailnet" ]
SH
for name in curl apt-get install; do
	printf '#!/bin/bash\necho "%s $*" >>"%s/calls"\n[ "%s" != curl ] || echo x >"$3"\n' "$name" "$work" "$name" >"$work/bin/$name"
done
printf '#!/bin/bash\nexec "$@"\n' >"$work/bin/sudo"
chmod +x "$work/bin/"*

# The scripts, in a copy whose web server's config can change.
mkdir -p "$work/repo/dev" "$work/repo/recipe/server"
cp "$dev/deploy-docs" "$work/repo/dev/"
cp -R "$dev/docs-server" "$work/repo/dev/"
cp "$dev/../recipe/server/pins.json" "$work/repo/recipe/server/"
conf=$work/repo/dev/docs-server/nginx.conf
# mark <text>: a config that answers with it in a header.
mark() { sed "s/add_header Cache-Control no-cache;/& add_header X-Mark $1;/" "$dev/docs-server/nginx.conf" >"$conf"; }

# site <text>: a site as dev/docs-site makes it, each page with the text.
site() {
	local folder
	rm -rf "$work/site"
	for folder in latest next 1.2.3 versions; do
		mkdir -p "$work/site/$folder"
		echo "$1 $folder" >"$work/site/$folder/index.html"
		[ "$folder" = versions ] || echo "$1 missing in $folder" >"$work/site/$folder/404.html"
	done
	# A folder without a page, as the real site has.
	mkdir "$work/site/latest/css"
	# More than a cut copy gets through.
	head -c 400000 /dev/urandom >"$work/site/latest/big.bin"
}

# What the environment of the workflow holds.
values() {
	v_host=$host
	v_key=$(cat "$work/login")
	v_port=$port
}
values
# deploy [<cut>]: a run of the script. Its output is also kept for the search at the end.
deploy() {
	local status=0
	echo "${1:-none}" >"$work/cut"
	echo 0 >"$work/connection"
	: >"$work/calls"
	env -i PATH="$work/bin:$PATH" HOME="$work" DEPLOY_DOCS_WAIT=0 \
		SSH_HOST="$v_host" SSH_USER="$account" SSH_PRIVATE_KEY="$v_key" \
		DOCS_SITE_PORT="$v_port" TS_OAUTH_SECRET="$secret" TS_TAG=tag:ci \
		"$work/repo/dev/deploy-docs" "$work/site" >"$work/out" 2>&1 || status=$?
	cat "$work/out" >>"$all"
	return "$status"
}
# refused <what> <what it must say> [<cut>]: a run that must fail.
refused() {
	if deploy "${3:-none}"; then fail "$1: passed"; fi
	grep -qF -- "$2" "$work/out" || fail "$1: did not say '$2'"
}

answer() { curl -s -D "$work/head" "http://127.0.0.1:$port$1"; }
is() { [ "$2" = "$3" ] || fail "$1: expected '$2', got '$3'"; }
# serves <text>: the whole site answers, with that text.
serves() {
	local folder
	answer / >/dev/null
	is "where / leads" "302 /latest/" "$(awk '/^HTTP/ { s = $2 } /^Location:/ { print s, $2 }' "$work/head" | tr -d '\r')"
	for folder in latest next 1.2.3 versions; do is "/$folder/" "$1 $folder" "$(answer "/$folder/")"; done
	for folder in latest next 1.2.3; do
		is "a missing page in /$folder/" "$1 missing in $folder" "$(answer "/$folder/a/gone.html")"
		grep -q '^HTTP/1.1 404' "$work/head" || fail "a missing page in /$folder/ has another status"
	done
	is "a folder without a page" "$1 missing in latest" "$(answer /latest/css/)"
	grep -q '^HTTP/1.1 404' "$work/head" || fail "a folder without a page has another status"
	is "a missing folder" "$1 missing in latest" "$(answer /gone/x.html)"
}
started() { as_app systemctl --user show -p MainPID --value manual.service; }
deploys() { find "$home/manual/deploys" -mindepth 1 -maxdepth 1 | wc -l | xargs; }

# The age of the image, by the day the unit names.
pushed=$(sed -n 's/^# nginx .*, pushed \([0-9-]*\)\..*/\1/p' "$unit_file")
[ $((($(date +%s) - $(date -d "$pushed" +%s)) / 86400)) -ge 5 ] || fail "the web server's image is less than 5 days old"

site one
deploy || fail "the first deploy"
serves one
# What `serves` asked for, missing pages too, is in no log of the web server.
if [ "$mode" = --here ]; then as_app podman logs manual >"$work/web-log" 2>&1; else cp "$home/nginx.log" "$work/web-log"; fi
is "the web server's log of requests" "" "$(grep -F -e 'GET /' -e client: "$work/web-log" || true)"
if [ "$mode" = --here ]; then
	is "where the web server listens" "127.0.0.1:$port" "$(ss -Hltn "sport = :$port" | awk '{ print $4 }')"
	# By the account's systemd: podman exec sets a container's limits again, which this shell may not.
	as_app systemd-run --user --quiet --pipe --wait --collect podman exec manual touch /srv/manual/x >"$work/touch" 2>&1 || true
	grep -q 'Read-only file system' "$work/touch" || fail "the web server can write to the site, or this can't be tried: $(cat "$work/touch")"
	is "after a restart of the server" enabled "$(as_app systemctl --user is-enabled manual.service)"
fi
version=$(jq -r '.[] | select(.name == "tailscale_package") | .version' "$dev/../recipe/server/pins.json")
grep -q "^apt-get .* install -y tailscale=$version$" "$work/calls" || fail "Tailscale is not installed at its pin"
grep -q '^tailscale up .*--advertise-tags=tag:ci ' "$work/calls" || fail "the tag is not asked for"
grep -qxF "key 600 $secret?ephemeral=true&preauthorized=true" "$work/calls" || fail "the key's file is another"
! grep '^tailscale' "$work/calls" | grep -qF "$secret" || fail "the key is in a command line"
is "the last call of tailscale" "tailscale logout" "$(tail -n 1 "$work/calls")"
echo "ok: the first deploy"

site two
before=$(started)
# As a person may paste them.
v_key=$(sed 's/$/\r/' "$work/login")$'\n'
v_port=$port$'\r\n'
deploy || fail "the second deploy"
values
serves two
is "the web server's process after a deploy of the site alone" "$before" "$(started)"
is "the deploys kept" 2 "$(deploys)"
site three
deploy || fail "the third deploy"
serves three
is "the deploys kept" 2 "$(deploys)"
echo "ok: the next deploys restart nothing and keep one site"

site four
for cut in "1 before" "1 after" "2 before" "2 short" "2 after" "3 before"; do
	refused "cut at $cut" "no connection to SSH_HOST, or it was lost" "$cut"
	is "the last call of tailscale" "tailscale logout" "$(tail -n 1 "$work/calls")"
	serves three
done
refused "cut after the switch" "no connection to SSH_HOST, or it was lost" "3 after"
serves four
site five
deploy || fail "the deploy after the cuts"
serves five
is "the deploys kept after the cuts" 2 "$(deploys)"
echo "ok: cut at each connection"

site six
mark 'a b c;nonsense'
before=$(started)
refused "a config nginx refuses" "the old site stays"
serves five
is "the web server's process after a config it refuses" "$before" "$(started)"
echo "ok: a bad config"

# The server's half, killed before each of its commands while it brings a new config.
# Only its own shell, and not the ones it starts.
echo 'unset BASH_ENV; trap '\''[ $((cut_n += 1)) -lt "$CUT_AT" ] || kill -9 $$'\'' DEBUG' >"$work/cutter"
at=1
while :; do
	site "cut$at"
	mark "at$at"
	refused "left without its switch" "it was lost" "3 before"
	# shellcheck disable=SC2012 # The names are the script's own.
	newest=$(ls -t "$home/manual/deploys" | head -n 1)
	status=0
	as_app BASH_ENV="$work/cutter" CUT_AT="$at" bash "manual/deploys/$newest/apply.sh" "$port" >/dev/null 2>&1 || status=$?
	if [ "$status" = 0 ]; then
		break
	elif [ "$status" != 137 ]; then
		fail "the server's half, to be killed before its command $at, ended with $status"
	fi
	deploy || fail "the deploy after a kill before command $at"
	serves "cut$at"
	answer /latest/ >/dev/null
	grep -q "^X-Mark: at$at" "$work/head" || fail "after a kill before command $at the web server has an older config"
	at=$((at + 1))
done
[ "$at" -gt 15 ] || fail "only $at commands were cut"
echo "ok: the server's half, killed before each of its $((at - 1)) commands"

site seven
v_port=$((port + 1))
[ "$mode" = --here ] || refused "nothing at the port" "nothing answers with it at DOCS_SITE_PORT"
values
deploy || fail "the deploy after a wrong port"
serves seven

site eight
v_host=
refused "a value that is missing" "the environment has no value for: SSH_HOST"
is "what ran without a value" "" "$(cat "$work/calls")"
values
for v_port in 1023 65536 "$port;id"; do refused "the port $v_port" "DOCS_SITE_PORT"; done
is "what ran with a wrong port" "" "$(cat "$work/calls")"
values
v_host=$elsewhere
"$real_ssh" -o BatchMode=yes -o StrictHostKeyChecking=no -i "$work/login" "$account@$v_host" true 2>/dev/null ||
	fail "the name outside the tailnet leads nowhere"
refused "a host that is not on the tailnet" "SSH_HOST is no machine of the tailnet"
values
v_key=$(cat "$work/other")
refused "another login key" "the server refused SSH_USER with SSH_PRIVATE_KEY"
values
touch "$work/no-tailnet"
refused "no tailnet" "Tailscale did not join"
is "the last call of tailscale" "tailscale logout" "$(tail -n 1 "$work/calls")"
rm "$work/no-tailnet"
sshd_down
refused "no sshd" "no connection to SSH_HOST"
sshd_up
serves seven
for v_host in "${host%%.*}" 127.0.0.1; do deploy || fail "a deploy to the other forms of the host"; done
serves eight
echo "ok: a server that can't be reached"

{
	printf '%s\n' orchard example.test 127.0.0.1 "$account" "$port" "$secret"
	cut -d' ' -f2 "$work/host.pub" "$work/login.pub"
	grep -v -e '-----' "$work/login"
} >"$work/private"
# What the stand-in for tailscale prints would be found.
"$work/bin/tailscale" logout | grep -qF -f "$work/private" || fail "the search finds nothing"
if grep -nF -f "$work/private" "$all"; then fail "the above shows in the log"; fi
echo "ok: $(grep -c . "$all") lines of log name nothing private"
echo "deploy-docs: all passed"
