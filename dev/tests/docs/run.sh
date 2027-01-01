#!/usr/bin/env bash
# Tests for dev/docs, with the pinned mdBook and lychee on small trees of docs. The first run
# downloads the two.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
docs=$here/../../docs
tools=$here/../../docs-tools.json
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0

# tree: a sound tree of docs in $work/tree.
tree() {
	rm -rf "$work/tree"
	mkdir -p "$work/tree/docs/servers" "$work/tree/crates/drydock" "$work/tree/dev"
	cp "$here/../../../book.toml" "$work/tree/"
	cp "$here/../../docs.css" "$work/tree/dev/"
	printf '[package]\nname = "drydock"\nversion = "1.2.3"\n' >"$work/tree/crates/drydock/Cargo.toml"
	printf '# Summary\n\n- [Start](start.md)\n  - [Make](servers/make.md)\n' >"$work/tree/docs/SUMMARY.md"
	printf '# Start\n\n## Two words\n\n[Make](servers/make.md#make-a-server), [here](#two-words), [outside](https://github.com/btimothy-har/drydock/blob/main/AGENTS.md#layout).\n' \
		>"$work/tree/docs/start.md"
	printf '# Make a server\n\n[Back](../start.md)\n' >"$work/tree/docs/servers/make.md"
	printf '# Agents\n\n## Layout\n' >"$work/tree/AGENTS.md"
}

run() { DRYDOCK_DOCS_ROOT=$work/tree "$docs" "$@" >"$work/out" 2>&1; }

say() {
	echo "FAIL: $1"
	sed 's/^/    /' "$work/out"
	failed=1
}

# passes <name> [<dev/docs argument>...]
passes() {
	local name=$1
	shift
	run "$@" || say "$name"
}

# fails <name> <what it must say>
fails() {
	if run check; then
		say "$1: passed"
	elif ! grep -qF -- "$2" "$work/out"; then
		say "$1: did not say '$2'"
	fi
}

# holds <name> <file of the site> <text>
holds() {
	grep -qF -- "$3" "$work/tree/site/$2" || {
		echo "FAIL: $1: site/$2 does not hold '$3'"
		failed=1
	}
}

tree
passes "a sound tree" check
holds "an unmarked build" start.html 'drydock after 1.2.3, unreleased'
holds "the 404 page at the root" 404.html '<base href="/">'
passes "a release" build --release --at manual/1.2.3
holds "a release" start.html '>drydock 1.2.3</h1>'
holds "the 404 page under a path" 404.html '<base href="/manual/1.2.3/">'

tree
echo '[gone](gone.md)' >>"$work/tree/docs/start.md"
fails "a dead link" "gone.md"

tree
echo '[gone](servers/make.md#no-such-heading)' >>"$work/tree/docs/start.md"
fails "a dead anchor" "make.md#no-such-heading"

tree
echo '[gone](https://github.com/btimothy-har/drydock/blob/main/AGENTS.md#no-such)' >>"$work/tree/docs/start.md"
fails "a dead anchor outside docs/" "AGENTS.md#no-such"

tree
printf '# Lost\n' >"$work/tree/docs/servers/lost.md"
fails "a page outside the tree" "docs/servers/lost.md is not in docs/SUMMARY.md"

tree
echo '- [Later](later.md)' >>"$work/tree/docs/SUMMARY.md"
fails "a page of the tree that is not there" "later.md"

tree
printf '\nRun it on <server>.\n' >>"$work/tree/docs/start.md"
fails "a name read as HTML" "mdBook warned"

tree
printf '\n![x](https://example.com/x.png)\n' >>"$work/tree/docs/start.md"
fails "an image from another host" "loads the above from another host"

# The 5-day rule for the two programs.
young=$(jq -r '.[] | select(now - (.released + "T00:00:00Z" | fromdate) < 5 * 86400) | .name' "$tools") || young="(not read)"
[ -z "$young" ] || {
	echo "FAIL: released less than 5 days ago: $young"
	failed=1
}

[ "$failed" = 0 ] && echo "docs: all passed"
exit "$failed"
