#!/usr/bin/env bash
# Runs .github/cleanroom/redline-guard.sh against a scratch repository and a fake reviews API,
# one case per approval situation, and compares each exit status with the expected one.
#
#   tools/redline-guard-test/run.sh [<directory holding redline-guard.sh and its rule files>]
#
# Without an argument it tests the scripts of this checkout. Pass another directory, for
# example the .github/cleanroom of an older commit, to compare. Needs bash, git, jq, curl and
# python3. Exits 0 when every case ends as expected.
set -euo pipefail
export LC_ALL=C

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd "$here/../.." && pwd)
guard_dir=${1:-$repo_root/.github/cleanroom}
guard_dir=$(cd "$guard_dir" && pwd)
guard=$guard_dir/redline-guard.sh
[ -x "$guard" ] || [ -f "$guard" ] || { echo "no redline-guard.sh in $guard_dir" >&2; exit 2; }

py=''
for c in python3 python; do
  if "$c" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then py=$c; break; fi
done
[ -n "$py" ] || { echo "python3 is required" >&2; exit 2; }

work=$(mktemp -d)
server_pid=''
cleanup() { [ -z "$server_pid" ] || kill -9 "$server_pid" 2>/dev/null || true; rm -rf "$work"; }
trap cleanup EXIT
# Windows Python wants a Windows path.
winpath() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s' "$1"; fi; }

# ---------------------------------------------------------------- scratch repository
scratch=$work/repo
git init -q "$scratch"
g() { git -C "$scratch" -c user.name=test -c user.email=test@example.invalid -c commit.gpgsign=false "$@"; }
printf 'hello\n' >"$scratch/README.md"
g add -A && g commit -q -m base
base=$(g rev-parse HEAD)
g checkout -q -b clean
mkdir -p "$scratch/src" && printf 'pub fn f() {}\n' >"$scratch/src/lib.rs"
g add -A && g commit -q -m clean
clean_head=$(g rev-parse HEAD)
g checkout -q -b red "$base"
mkdir -p "$scratch/specs" && printf '# spec\n' >"$scratch/specs/x.md"
g add -A && g commit -q -m red1
old_head=$(g rev-parse HEAD)
printf 'more\n' >>"$scratch/specs/x.md"
g add -A && g commit -q -m red2
red_head=$(g rev-parse HEAD)

owner=yohaneowo      # the approver of redline-common.txt
agent=yohaneowob     # the account that opens pull requests; never an approver

# ---------------------------------------------------------------- helpers
# event <head> [<action> [<label> <sender>]]
event() {
  jq -n --arg head "$1" --arg action "${2:-synchronize}" --arg label "${3:-}" --arg sender "${4:-}" --arg agent "$agent" '
    {action: $action, pull_request: {number: 7, head: {sha: $head}, user: {login: $agent}}}
    + (if $label == "" then {} else {label: {name: $label}, sender: {login: $sender}} end)' >"$work/event.json"
}
# reviews <jq program producing an array>
reviews() { jq -n "$1" >"$work/reviews.json"; }
# review(id; state; login; commit) is defined for the jq programs below.
R='def review(id; state; login; commit): {id: id, state: state, user: {login: login}, commit_id: commit};'

# The server starts once and reads reviews.json and the mode file for every request.
# server <ok|error|garbage>: point the guard at it, in that mode, with a fresh request log.
printf '[]' >"$work/reviews.json"; printf 'ok' >"$work/mode"
"$py" -I "$(winpath "$here/reviews-server.py")" --reviews "$(winpath "$work/reviews.json")" --mode "$(winpath "$work/mode")" \
  --port-file "$(winpath "$work/port")" --log "$(winpath "$work/requests.log")" &
server_pid=$!
disown "$server_pid"
for i in $(seq 1 100); do [ -s "$work/port" ] && break; sleep 0.1; done
[ -s "$work/port" ] || { echo "the reviews server did not start" >&2; exit 2; }
server_api="http://127.0.0.1:$(cat "$work/port")"
server() { printf '%s' "$1" >"$work/mode"; : >"$work/requests.log"; api=$server_api; }

failures=0
# run <name> <head> <expected exit> [<extra env assignments>...]
run() {
  local name=$1 head=$2 expect=$3 rc=0 log="$work/out.log"
  shift 3
  : >"$work/summary.md"
  (
    cd "$scratch"
    env -u GITHUB_TOKEN REDLINE_PROJECT=rust-desktop GITHUB_EVENT_PATH="$work/event.json" \
      GITHUB_REPOSITORY=finalseries/FinalTools GITHUB_API_URL="${api:-http://127.0.0.1:9}" GITHUB_TOKEN=test-token \
      GITHUB_RUN_ID=424242 GITHUB_STEP_SUMMARY="$work/summary.md" "$@" bash "$guard" "$base" "$head"
  ) >"$log" 2>&1 || rc=$?
  local verdict=ok
  [ "$rc" = "$expect" ] || { verdict=FAIL; failures=$((failures + 1)); }
  printf '%-4s exit %s (expected %s)  %s\n' "$verdict" "$rc" "$expect" "$name"
  [ "$verdict" = ok ] || sed 's/^/       | /' "$log"
  last_line=$(grep -a 'redline-guard: ' "$log" | tail -n 1 || true)
}
requests() { wc -l <"$work/requests.log" | tr -d ' '; }

printf 'guard: %s\nscratch heads: clean %s, old %s, head %s\n\n' "$guard" "$clean_head" "$old_head" "$red_head"

# 1. No red line: passes, and never asks the API (there is no server; port 9 is discard).
reviews "[]"; api=''
event "$clean_head"
run "no red line" "$clean_head" 0

# 2. A red line and no review at all.
reviews "[]"; server ok
event "$red_head"
run "red line, no review" "$red_head" 1
printf '       %s\n' "$last_line"
printf '       requests to the API: %s\n' "$(requests)"

# 3. The owner approved the current head.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\")]"; server ok
run "owner approved the current head" "$red_head" 0
printf '       %s\n' "$last_line"

# 4. The owner approved an older commit of the pull request.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$old_head\")]"; server ok
run "owner approved an older commit" "$red_head" 1

# 5. Approved, then the approval was dismissed.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\"), review(2; \"DISMISSED\"; \"$owner\"; \"$red_head\")]"; server ok
run "owner approved, then dismissed" "$red_head" 1

# 6. Approved, then changes requested.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\"), review(2; \"CHANGES_REQUESTED\"; \"$owner\"; \"$red_head\")]"; server ok
run "owner approved, then requested changes" "$red_head" 1

# 7. Approved, then a comment only: the approval stands.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\"), review(2; \"COMMENTED\"; \"$owner\"; \"$red_head\")]"; server ok
run "owner approved, then only commented" "$red_head" 0

# 8. The agent account approved: not an approver.
reviews "$R [review(1; \"APPROVED\"; \"$agent\"; \"$red_head\")]"; server ok
run "agent account approved" "$red_head" 1

# 9. The old label event by the owner, without a review approval.
reviews "[]"; server ok
event "$red_head" labeled redline-approved "$owner"
run "old redline-approved label by the owner, no review" "$red_head" 1
event "$red_head"

# 10. More reviews than one page: the approval is the last of 151.
reviews "$R [range(1; 151) | review(.; \"COMMENTED\"; \"someone\"; \"$red_head\")] + [review(151; \"APPROVED\"; \"$owner\"; \"$red_head\")]"; server ok
run "approval on the second page" "$red_head" 0
printf '       pages read: %s\n' "$(requests)"

# 10b. The approval is on the first page and its dismissal on the second.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\")] + [range(2; 152) | review(.; \"COMMENTED\"; \"someone\"; \"$red_head\")] + [review(152; \"DISMISSED\"; \"$owner\"; \"$red_head\")]"; server ok
run "approval on page one, dismissal on page two" "$red_head" 1
printf '       pages read: %s\n' "$(requests)"

# 11. The API fails, answers nonsense, or is unreachable: never a pass.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\")]"; server error
run "API answers 500" "$red_head" 2
server garbage
run "API answers something that is not JSON" "$red_head" 2
api='http://127.0.0.1:9'
run "API unreachable" "$red_head" 2

# 12. No token.
reviews "$R [review(1; \"APPROVED\"; \"$owner\"; \"$red_head\")]"; server ok
run "no GITHUB_TOKEN" "$red_head" 2 GITHUB_TOKEN=

# 13. The approver's login in another letter case.
reviews "$R [review(1; \"APPROVED\"; \"YohaneOwo\"; \"$red_head\")]"; server ok
run "owner approved, login in another letter case" "$red_head" 0

printf '\n%s case(s) ended differently than expected\n' "$failures"
[ "$failures" -eq 0 ]
