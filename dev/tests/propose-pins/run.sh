#!/usr/bin/env bash
# Runs the step of .github/workflows/propose-pins.yml that reports the required checks as commit
# statuses, taken from the workflow as it stands, against a stand-in gh. No network.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT

# The lines of the step's `run: |` block, without their indentation.
awk '
  /^      - name: Report the required checks as commit statuses$/ { step = 1; next }
  step && /^        run: \|$/ { block = 1; next }
  block && /^          / { print substr($0, 11); next }
  block && /^$/ { next }
  block { exit }
' "$repo/.github/workflows/propose-pins.yml" >"$dir/step.sh"
grep -q "repos/\$GH_REPO/statuses/\$COMMIT" "$dir/step.sh" || { echo "FAIL: the step was not found in the workflow" >&2; exit 1; }

# gh answers the required checks and the jobs of a run from files, applying the --jq it is given,
# and writes down every status it is asked to set.
cat >"$dir/gh" <<'STANDIN'
#!/usr/bin/env bash
here=$(dirname "$(dirname "$0")")
[ "$1" = api ] || exit 1
shift
[ "$1" != --paginate ] || shift
path=$1
shift
case $path in
repos/example/drydock/rules/branches/main) jq -r "$2" "$here/rules.json" ;;
repos/example/drydock/actions/runs/*/jobs\?per_page=100)
  run=${path#*/runs/}
  jq -c "$2" "$here/jobs-${run%%/*}.json" ;;
repos/example/drydock/statuses/*)
  line=${path##*/}
  while [ $# -gt 0 ]; do
    case $2 in state=* | context=* | target_url=*) line+="|${2#*=}" ;; esac
    shift 2
  done
  echo "$line" >>"$here/statuses" ;;
*) exit 1 ;;
esac
STANDIN
mkdir "$dir/bin"
mv "$dir/gh" "$dir/bin/gh"
chmod +x "$dir/bin/gh"

commit=$(printf '%040d' 1)
other=$(printf '%040d' 2)
# job <name> [<conclusion>] [<commit>]
job() {
  jq -n --arg name "$1" --arg conclusion "${2:-success}" --arg sha "${3:-$commit}" \
    '{name: $name, conclusion: $conclusion, head_sha: $sha, html_url: ("https://example.test/" + ($name | @uri))}'
}
# jobs <run> <job...>: a run's answer.
jobs_of() {
  local run=$1
  shift
  printf '%s\n' "$@" | jq -s '{jobs: .}' >"$dir/jobs-$run.json"
}
setup() {
  rm -f "$dir"/jobs-*.json "$dir/statuses"
  jq -n '[{type: "deletion"}, {type: "required_status_checks",
    parameters: {required_status_checks: [{context: "scan"}, {context: "rust (crates/drydock)"}]}}]' >"$dir/rules.json"
  printf '11\n22\n' >"$dir/runs"
  jobs_of 11 "$(job scan)" "$(job "rust (crates/drydock)")" "$(job extra)"
  jobs_of 22 "$(job container)"
}
# As Actions runs a step with `shell: bash`.
run() {
  PATH="$dir/bin:$PATH" GH_REPO=example/drydock DEFAULT=main COMMIT=$commit RUNNER_TEMP=$dir \
    bash --noprofile --norc -eo pipefail "$dir/step.sh" 2>&1
}

failures=0
fail() {
  printf 'FAIL: %s\n' "$*" >&2
  failures=$((failures + 1))
}

setup
code=0
output=$(run) || code=$?
want="$commit|success|scan|https://example.test/scan
$commit|success|rust (crates/drydock)|https://example.test/rust%20%28crates%2Fdrydock%29"
[ "$code" = 0 ] && [ "$(cat "$dir/statuses")" = "$want" ] ||
  fail "each required check is reported on the commit with its job's link: exit $code, $output, $(cat "$dir/statuses" 2>/dev/null)"
[[ $output == *"set the status \"scan\" to success on $commit, from https://example.test/scan"* ]] ||
  fail "the output says which status was set from which job: $output"

# refused <description> <text the output holds>: fails, and no status was set.
refused() {
  local code=0 output
  output=$(run) || code=$?
  [ "$code" != 0 ] && [[ $output == *"$2"* ]] && [ ! -e "$dir/statuses" ] ||
    fail "$1: exit $code, $output, statuses: $(cat "$dir/statuses" 2>/dev/null)"
}
missing="no job named rust (crates/drydock) succeeded"

setup
jobs_of 11 "$(job scan)"
refused "a required check with no job of its name" "$missing"

for conclusion in failure skipped cancelled neutral; do
  setup
  jobs_of 11 "$(job scan)" "$(job "rust (crates/drydock)" "$conclusion")"
  refused "a job that ended as $conclusion" "$missing"
done

setup
jobs_of 22 "$(job "rust (crates/drydock)" failure)"
refused "a job that succeeded in one run and failed in another" "$missing"

setup
jobs_of 11 "$(job scan)" "$(job "rust (crates/drydock)" success "$other")"
refused "a job of another commit" "$missing"

setup
rm "$dir/jobs-11.json"
refused "a run whose jobs cannot be read, with a later one that can" "jobs-11.json"

setup
rm "$dir/rules.json"
refused "rules that cannot be read" "rules.json"

exit $((failures > 0))
