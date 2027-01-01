#!/usr/bin/env bash
# The half of a deploy that runs on the server, as the app. dev/deploy-docs puts it into
# ~/manual/deploys/<name>/ beside the new site and the web server's files, and starts it there.
#
#   apply.sh <port>
#
# What it and its programs print goes to ~/manual/deploy.log and not to the log on GitHub, which is
# public. It ends with 20 when the image refuses the config, 21 when the web server can't be
# started, 22 when it doesn't answer.
set -euo pipefail
umask 022

port=$1
new=$(cd "$(dirname "$0")" && pwd)
cd "$new/../.."
# One at a time: the one before may still run when its connection was lost.
exec 9>lock
flock -w 120 9
exec >deploy.log 2>&1
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
unit=$HOME/.config/systemd/user/manual.service

sed -i "s/@PORT@/$port/" "$new/manual.service"
wanted=$(cat "$new/manual.service" "$new/nginx.conf" | sha256sum)
# `running` is written last, so after a cut the web server's files count as different.
if [ "$(cat running || true)" = "$wanted" ] && systemctl --user is-active --quiet manual.service; then
	restart=no
else
	restart=yes
	image=$(grep -o '[^ ]*@sha256:[0-9a-f]*' "$new/manual.service")
	# Without the lock: podman leaves a helper running, which would keep it.
	podman run --rm --network none --read-only --tmpfs /var/cache/nginx \
		-v "$new/nginx.conf:/srv/nginx.conf:ro" "$image" nginx -t -c /srv/nginx.conf 9>&- || exit 20
fi

# The switch: one rename. Before it the old site is served, after it the new one.
before=$(readlink current || true)
ln -sfn "deploys/${new##*/}" next
mv -fT next current

if [ "$restart" = yes ]; then
	rm -f running
	mkdir -p "$(dirname "$unit")"
	cp "$new/nginx.conf" nginx.conf.new
	mv -f nginx.conf.new nginx.conf
	cp "$new/manual.service" "$unit.new"
	mv -f "$unit.new" "$unit"
	{
		systemctl --user daemon-reload &&
			systemctl --user enable manual.service &&
			systemctl --user restart manual.service
	} || exit 21
fi

# Nothing below counts as done before the new site has answered. The first tries may come before the
# web server is up, so only the last one's error is kept. Long enough for one more try of systemd's.
until=$((SECONDS + 30))
until curl -fsS --max-time 5 "http://127.0.0.1:$port/latest/" 2>answer | cmp - current/site/latest/index.html 2>>answer; do
	if [ "$SECONDS" -ge "$until" ]; then
		echo "no answer with the new site at the port. The last try:"
		cat answer
		# So that the next deploy starts it anew.
		rm -f running
		exit 22
	fi
	sleep 0.2
done
rm -f answer
echo "$wanted" >running

# The site before stays. Older ones go, and what a cut deploy left.
for old in deploys/*; do
	[ "$old" = "deploys/${new##*/}" ] || [ "$old" = "$before" ] || rm -rf "$old"
done
echo "deployed ${new##*/}"
