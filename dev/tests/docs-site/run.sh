#!/usr/bin/env bash
# Tests for dev/docs-site, on a small repository with releases of its own and a stand-in for gh.
# The pinned mdBook builds the pages; the first run downloads it.
set -uo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tree=$work/tree
site=$work/site
failed=0

fail() {
	echo "FAIL: $1"
	sed 's/^/    /' "$work/out"
	failed=1
}
g() { git -C "$tree" -c user.name=test -c user.email=test1@example.test -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }

# commit <version> <text of the page>
commit() {
	printf '[package]\nname = "drydock"\nversion = "%s"\n' "$1" >"$tree/crates/drydock/Cargo.toml"
	printf '# Start\n\n%s\n\n[More](more/page.md)\n' "$2" >"$tree/docs/start.md"
	g add -A
	g commit -qm "$2"
}
# releases <tag>...: what gh answers. It leaves out a draft, as the real one's filter does.
releases() { printf '%s\n' "$@" >"$work/releases"; }
# build: a new site, in place of the last.
build() {
	rm -rf "$site"
	PATH=$work/bin:$PATH "$tree/dev/docs-site" "$site" >"$work/out" 2>&1
}
# holds <file of the site> <text>
holds() { grep -qF -- "$2" "$site/$1" || fail "/$1 does not hold '$2'"; }
# folders <name>...: the folders of the site are these.
folders() {
	local want have
	want=$(printf '%s\n' "$@" | sort | xargs)
	have=$(find "$site" -mindepth 1 -maxdepth 1 -exec basename {} \; | sort | xargs)
	[ "$want" = "$have" ] || fail "the folders are '$have' and not '$want'"
}

mkdir -p "$work/bin" "$tree/crates/drydock" "$tree/docs/more"
printf '#!/bin/sh\ncat "%s"\n' "$work/releases" >"$work/bin/gh"
chmod +x "$work/bin/gh"
git init -q "$tree"
printf '# Summary\n\n- [Start](start.md)\n  - [More](more/page.md)\n' >"$tree/docs/SUMMARY.md"
printf '# More\n' >"$tree/docs/more/page.md"
commit 1.8.0 "before the site"
g tag v1.8.0
mkdir "$tree/dev"
cp "$repo/dev/docs" "$repo/dev/docs-site" "$repo/dev/docs-tools.json" "$repo/dev/docs.css" "$tree/dev/"
cp "$repo/book.toml" "$tree/"
commit 1.9.0 "text of nine"
g tag v1.9.0
commit 1.10.0 "text of ten"
g tag v1.10.0
commit 1.11.0 "text of eleven"
g tag v1.11.0
commit 1.11.0 "text of main"

# 1.11.0 is still a draft.
releases v1.9.0 v1.10.0 v1.8.0
build || fail "a site"
grep -q 'leaving out v1.11.0' "$work/out" || fail "a draft: not said"
folders 1.9.0 1.10.0 latest next versions
holds 1.9.0/start.html "text of nine"
holds 1.9.0/start.html ">drydock 1.9.0</h1>"
holds 1.10.0/start.html "text of ten"
holds latest/start.html "text of ten"
holds latest/start.html ">drydock 1.10.0</h1>"
holds next/start.html "text of main"
holds next/start.html "drydock after 1.11.0, unreleased"
for name in 1.9.0 1.10.0 latest next; do
	holds "$name/404.html" "<base href=\"/$name/\">"
	holds versions/index.html "href=\"/$name/\""
	for page in index start more/page print 404; do holds "$name/$page.html" 'href="/versions/"'; done
done

releases v1.11.0 v1.9.0 v1.10.0 v1.8.0
build || fail "a site after another release"
folders 1.9.0 1.10.0 1.11.0 latest next versions
holds latest/start.html "text of eleven"

releases v1.11.0 v1.10.0 v1.8.0
! build || fail "a list without an older release: passed"
: >"$work/releases"
! build || fail "an empty list: passed"
releases v1.8.0
! build || fail "no release with a manual: passed"
releases v1.10.0 v1.12.0
! build || fail "a release whose tag is not here: passed"
printf '#!/bin/sh\nexit 1\n' >"$work/bin/gh"
! build || fail "gh fails: passed"

[ "$failed" = 0 ] && echo "docs-site: all passed"
exit "$failed"
