#!/usr/bin/env bash
# cleanroom-ai redline guard. Opt-in, for Lite conditional auto-merge.
#
# Usage: redline-guard.sh <base> <head>
#
# <base> and <head> are commits (the workflow passes the event's SHAs).
# $REDLINE_PROJECT names the rule set for the kind of project.
# Reads git objects only. Nothing from the pull request is checked out or run.
# The rules come from the files next to this script, that is, from the base
# commit: redline-common.txt, redline-$REDLINE_PROJECT.txt and the "strict"
# lines of policy.txt.
#
# Compares merge base -> head, renames as a deletion plus an addition. Each hit
# is a hard red line:
#   strict         a changed path that a "strict" line of policy.txt covers
#   path rules     a changed path (added, modified or deleted)
#   deleted rules  a deleted path
#   added rules    an added line
#   added-code     an added line outside Rust test code, or a line that stops being test code
#   keep rules     a changed file with fewer matching lines than before
#   keep-total     fewer matching lines than before in all changed files together
#   lock rules     a Cargo lockfile with a new third-party package or a new source for one
# A changed path that a "release" rule covers is listed for the review before the next
# release. It is not a red line.
# Output names the file, line number and rule. It never prints the line itself,
# which may hold a credential.
#
# Approval. A hit fails the job unless an approver (an "approver" line of
# redline-common.txt) has approved the pull request at exactly the head commit
# under check. The reviews of the pull request are read from the GitHub API with
# the job's token (GITHUB_TOKEN, scope pull-requests: read), every page of them.
# For each approver, only the latest review that sets a state counts: APPROVED,
# CHANGES_REQUESTED or DISMISSED. A COMMENTED review changes nothing. That review
# must be APPROVED and its commit_id must be this head. The reviews are read only
# when there is a hit, so a pull request without one never depends on the API.
# An approval does not start a run. Rerun the failed run of this head: a rerun
# keeps the event's head and workflow commit, so it checks the same commit with
# the same rules, and fetch-pr.sh rejects it when the pull request has moved on.
# A push makes a new head, which needs its own approval.
#
# Exit status: 0 no hard red line, or approved; 1 hard red line without
# approval, or no merge base; 2 a rule file, the event, git or the reviews
# could not be read.
set -euo pipefail
export LC_ALL=C

die() { printf 'redline-guard: %s\n' "$*" >&2; exit 2; }

# Render untrusted text on one line: control bytes and backslashes become \xNN.
show() {
  local s=$1 out='' c i
  if [[ $s != *[[:cntrl:]\\]* ]]; then printf '%s' "$s"; return; fi
  for ((i = 0; i < ${#s}; i++)); do
    c=${s:i:1}
    case $c in
      [[:cntrl:]] | \\) printf -v c '\\x%02X' "'$c" ;;
    esac
    out+=$c
  done
  printf '%s' "$out"
}
# Escape values per the GitHub workflow command format.
esc_prop() { local s=$1; s=${s//'%'/%25}; s=${s//:/%3A}; s=${s//,/%2C}; printf '%s' "$s"; }

[ "$#" -eq 2 ] || die "usage: redline-guard.sh <base> <head>"
project=${REDLINE_PROJECT:-}
[[ $project =~ ^[a-z0-9-]+$ ]] || die "REDLINE_PROJECT must name a rule set, for example rust-desktop"
[ -n "${GITHUB_EVENT_PATH:-}" ] || die "GITHUB_EVENT_PATH is required"

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
cd "$(git rev-parse --show-toplevel)"
base_sha=$(git rev-parse --verify --quiet "$1^{commit}") || die "cannot resolve base"
head_sha=$(git rev-parse --verify --quiet "$2^{commit}") || die "cannot resolve head"
mb_rc=0
mb=$(git merge-base "$base_sha" "$head_sha") || mb_rc=$?
case "$mb_rc" in
  0) ;;
  1) printf '::error title=cleanroom redline::no merge base between base and head\n'; exit 1 ;;
  *) die "git merge-base failed with status $mb_rc" ;;
esac

# ---------------------------------------------------------------- rules

approvers=() strict=() excepts=()
path_n=() path_re=() deleted_n=() deleted_re=() added_n=() added_re=()
code_n=() code_re=() keep_n=() keep_re=()
total_files=() total_n=() total_re=() minus_n=() minus_re=() lock_n=() lock_re=() release_n=() release_re=()

# "<key> <rest>" lines; '#' starts a comment line; blanks at both ends go.
# Calls <handler> <key> <rest> for each.
read_lines() {
  local file=$1 handler=$2 raw line key rest
  [ -f "$file" ] || die "$(basename "$file") not found next to the script"
  while IFS= read -r raw || [ -n "$raw" ]; do
    line=${raw%$'\r'}
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%"${line##*[![:space:]]}"}"
    case "$line" in '' | '#'*) continue ;; esac
    key=${line%%[[:space:]]*}
    rest=${line#"$key"}
    rest="${rest#"${rest%%[![:space:]]*}"}"
    [ -n "$rest" ] || die "$(basename "$file"): '$key' has no value"
    "$handler" "$key" "$rest"
  done <"$file"
}
policy_line() { [ "$1" != strict ] || strict+=("$2"); }
rule_line() {
  local key=$1 rest=$2 name re rc=0
  case "$key" in
    approver) approvers+=("$rest"); return ;;
    except | keep-total-files) name=$key re=$rest ;;
    path | deleted | added | added-code | keep | keep-total | keep-total-minus | lock | release)
      name=${rest%%[[:space:]]*}
      re=${rest#"$name"}
      re="${re#"${re%%[![:space:]]*}"}"
      [[ $name =~ ^[a-z-]+$ ]] && [ -n "$re" ] || die "rule '$key $rest' is not '$key <name> <regular expression>'"
      ;;
    *) die "unknown rule key '$key'" ;;
  esac
  printf '' | grep -aE -e "$re" >/dev/null 2>&1 || rc=$?
  [ "$rc" -le 1 ] || die "invalid regular expression in '$key $rest'"
  case "$key" in
    except) excepts+=("$re") ;;
    keep-total-files) total_files+=("$re") ;;
    path) path_n+=("$name"); path_re+=("$re") ;;
    deleted) deleted_n+=("$name"); deleted_re+=("$re") ;;
    added) added_n+=("$name"); added_re+=("$re") ;;
    added-code) code_n+=("$name"); code_re+=("$re") ;;
    keep) keep_n+=("$name"); keep_re+=("$re") ;;
    keep-total) total_n+=("$name"); total_re+=("$re") ;;
    keep-total-minus) minus_n+=("$name"); minus_re+=("$re") ;;
    lock) lock_n+=("$name"); lock_re+=("$re") ;;
    release) release_n+=("$name"); release_re+=("$re") ;;
  esac
}
read_lines "$here/policy.txt" policy_line
read_lines "$here/redline-common.txt" rule_line
read_lines "$here/redline-$project.txt" rule_line
for n in ${minus_n[@]+"${minus_n[@]}"}; do
  case " ${total_n[*]-} " in *" $n "*) ;; *) die "'keep-total-minus $n' has no 'keep-total $n'" ;; esac
done

# ---------------------------------------------------------------- scan

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
hits="$work/hits"
: >"$hits"
: >"$work/release"
hit() { printf '%s\t%s\t%s\t%s\n' "$1" "$(show "$2")" "$3" "$4" >>"$hits"; }

# Paths match without regard to letter case.
path_matches() {
  local rc=0
  shopt -s nocasematch
  [[ $1 =~ $2 ]] || rc=$?
  shopt -u nocasematch
  [ "$rc" -le 1 ] || die "invalid regular expression: $2"
  return "$rc"
}
is_strict() {
  local e
  for e in ${strict[@]+"${strict[@]}"}; do
    case "$e" in
      */) [[ $1 != "$e"* ]] || return 0 ;;
      *) [ "$1" != "$e" ] || return 0 ;;
    esac
  done
  return 1
}
is_excepted() {
  local e
  for e in ${excepts[@]+"${excepts[@]}"}; do ! path_matches "$1" "$e" || return 0; done
  return 1
}
# Whether the keep-total rules count this file: all files, or those a keep-total-files line covers.
in_total() {
  local e
  [ "${#total_files[@]}" -gt 0 ] || return 0
  for e in "${total_files[@]}"; do ! path_matches "$1" "$e" || return 0; done
  return 1
}
# grep exits 1 for no match and 2 for an error.
grep_to() {
  local out=$1 rc=0
  shift
  grep "$@" >"$out" || rc=$?
  [ "$rc" -le 1 ] || die "grep failed with status $rc"
}
blob_to() {
  : >"$1"
  case "$2" in
    000000 | 160000) ;; # absent, or a gitlink without content here
    *) git cat-file blob "$3" >"$1" || die "cannot read a changed file" ;;
  esac
}

# without_tests <path> <file> <out>: the file with its Rust test code blanked, line numbers kept.
# Test code is a .rs file in a tests/ directory that is not below a src/, and an inline module
# whose #[cfg(test)] and "mod name {" start in the first column. The module ends at the first
# line that starts there with a "}", an attribute or an item. So text in a string can end it
# early, which reports too much. Every other layout, such as "mod tests;", counts as shipped code.
without_tests() {
  if [[ $1 =~ (^|/)tests/.*\.rs$ && ! $1 =~ (^|/)src/ ]]; then : >"$3"; return; fi
  if [[ $1 != *.rs ]]; then cat "$2" >"$3"; return; fi
  awk '
    { line = $0; sub(/\r$/, "", line) }
    inside && line ~ /^(}|#|(pub|fn|use|mod|impl|struct|enum|union|const|static|type|trait|unsafe|extern|async|macro_rules)([^A-Za-z0-9_]|$))/ { inside = 0 }
    inside { print ""; next }
    { print }
    line == "#[cfg(test)]" { marked = 1; next }
    marked && line ~ /^#\[[^][]*\]$/ { next }
    marked && line ~ /^(pub(\([a-z]+\))? )?mod [A-Za-z0-9_]+ \{$/ { inside = 1 }
    { marked = 0 }' "$2" >"$3" || die "awk failed"
}

# The added lines of $work/patch go to $work/added, their line numbers to $work/numbers.
split_patch() {
  : >"$work/added"; : >"$work/numbers"
  awk -v added="$work/added" -v numbers="$work/numbers" '
    /^diff --git / { body = 0; next }
    /^@@ / { body = 1; n = $3; sub(/^\+/, "", n); sub(/,.*/, "", n); n += 0; next }
    body && /^\+/ { print substr($0, 2) > added; print n++ > numbers }' "$work/patch" || die "awk failed"
}
# added_hits <name> <regex> <path>: a hit for each of them that matches.
added_hits() {
  local at
  grep_to "$work/found" -anE -e "$2" "$work/added"
  while IFS=: read -r at _; do
    hit "$1" "$3" "$(sed -n "${at}p" "$work/numbers")" "added a line this rule covers"
  done <"$work/found"
}

# count <file> <regex>: the number of matching lines
count() { grep_to "$work/count" -acE -e "$2" "$1"; cat "$work/count"; }

# lock_changes <old> <new>: "<line><TAB><message>" for each package of the new Cargo lockfile
# whose name comes from a source the old one does not have for it. A new version from the same
# source is not one, nor is a new package without a source, which is a crate in this repository.
# Only the lines cargo writes for a plain package are known. Any other line, such as an unused
# patch or a replaced package, is reported, because nothing here can tell what it does.
lock_changes() {
  awk -v old="$1" '
    function flush() {
      if (name == "") return
      if (reading_old) { had[name, source] = 1; if (source != "") third[name] = 1 }
      else if (!((name, source) in had)) {
        if (source != "" && !(name in third)) printf "%d\tadds the package %s\n", at, name
        else if (source != "" || (name in third)) printf "%d\ttakes the package %s from another source\n", at, name
      }
      name = source = ""
    }
    function read_file(file, isold,    line, n, rc) {
      reading_old = isold; n = 0; name = source = ""; inpkg = indeps = 0
      while ((rc = (getline line < file)) > 0) {
        n++; sub(/\r$/, "", line)
        if (indeps) {
          if (line == "]") indeps = 0
          else if (line !~ /^ "[^"\\]+",$/) { odd(n); return }
          continue
        }
        if (line == "" || line ~ /^#/) continue
        if (line == "[[package]]") { flush(); inpkg = 1; continue }
        if (!inpkg && line ~ /^version = [0-9]+$/) continue
        if (inpkg && name == "" && line ~ /^name = "[A-Za-z0-9_-]+"$/) { name = value(line); at = n; continue }
        if (inpkg && name != "" && source == "" && line ~ /^source = "[^"\\]+"$/) { source = value(line); continue }
        if (inpkg && name != "" && line ~ /^(version|checksum) = "[^"\\]+"$/) continue
        if (inpkg && name != "" && line == "dependencies = [") { indeps = 1; continue }
        odd(n); return
      }
      if (rc < 0) exit 3
      flush()
    }
    function value(line) { sub(/^[a-z]+ = "/, "", line); sub(/"$/, "", line); return line }
    function odd(n) {
      # Without the old packages, every one of the new file would look new.
      if (reading_old) { print "0\tthe lockfile before this change has a line cargo does not write for a plain package"; exit 0 }
      printf "%d\ta line cargo does not write for a plain package\n", n
      name = ""
    }
    BEGIN { read_file(old, 1); read_file(ARGV[1], 0) }' "$2" >"$work/lock" || die "awk failed"
}

total_was=() total_now=()
for i in ${total_re[@]+"${!total_re[@]}"}; do total_was[i]=0 total_now[i]=0; done

printf 'redline-guard: base %s, merge base %s, head %s, rule set %s\n' "$base_sha" "$mb" "$head_sha" "$project"

git diff --raw -z --no-abbrev --no-renames "$mb" "$head_sha" >"$work/raw" || die "git diff failed"
meta=''
while IFS= read -r -d '' meta; do
  IFS= read -r -d '' path || die "truncated output from git diff --raw"
  [[ $meta =~ ^:([0-7]{6})\ ([0-7]{6})\ ([0-9a-f]+)\ ([0-9a-f]+)\ ([AMDT])$ ]] ||
    die "cannot parse git diff --raw entry: $(show "$meta")"
  omode=${BASH_REMATCH[1]} nmode=${BASH_REMATCH[2]} osha=${BASH_REMATCH[3]} nsha=${BASH_REMATCH[4]} status=${BASH_REMATCH[5]}
  meta=''

  ! is_strict "$path" || hit strict "$path" 0 "policy.txt marks this path Strict"
  if ! is_excepted "$path"; then
    for i in ${path_re[@]+"${!path_re[@]}"}; do
      ! path_matches "$path" "${path_re[i]}" || hit "${path_n[i]}" "$path" 0 "changed a protected path"
    done
    for i in ${release_re[@]+"${!release_re[@]}"}; do
      ! path_matches "$path" "${release_re[i]}" || printf '%s\t%s\n' "${release_n[i]}" "$(show "$path")" >>"$work/release"
    done
  fi
  if [ "$status" = D ]; then
    for i in ${deleted_re[@]+"${!deleted_re[@]}"}; do
      ! path_matches "$path" "${deleted_re[i]}" || hit "${deleted_n[i]}" "$path" 0 "deleted or renamed"
    done
  fi

  # Added lines, with their line numbers in a parallel file. A deleted path has none, and
  # when a directory took its place, git would list the lines of the files in it here.
  : >"$work/patch"
  [ "$status" = D ] || git --literal-pathspecs diff --text --no-ext-diff --no-textconv --no-color --no-renames \
    --src-prefix=a/ --dst-prefix=b/ -U0 "$mb" "$head_sha" -- "$path" >"$work/patch" || die "git diff failed"
  split_patch
  for i in ${added_re[@]+"${!added_re[@]}"}; do added_hits "${added_n[i]}" "${added_re[i]}" "$path"; done

  blob_to "$work/old" "$omode" "$osha"
  blob_to "$work/new" "$nmode" "$nsha"
  # The same without test code on either side. Test code that becomes shipped code, for
  # example when only its #[cfg(test)] goes, shows up here as added lines.
  if [ "${#code_re[@]}" -gt 0 ] && [ "$status" != D ]; then
    without_tests "$path" "$work/old" "$work/old-code"
    without_tests "$path" "$work/new" "$work/new-code"
    rc=0
    git diff --no-index --text --no-ext-diff --no-textconv --no-color -U0 \
      "$work/old-code" "$work/new-code" >"$work/patch" || rc=$?
    [ "$rc" -le 1 ] || die "git diff failed"
    split_patch
    for i in "${!code_re[@]}"; do added_hits "${code_n[i]}" "${code_re[i]}" "$path"; done
  fi
  for i in ${keep_re[@]+"${!keep_re[@]}"}; do
    grep_to "$work/n-old" -acE -e "${keep_re[i]}" "$work/old"
    grep_to "$work/n-new" -acE -e "${keep_re[i]}" "$work/new"
    was=$(cat "$work/n-old") now=$(cat "$work/n-new")
    [ "$now" -ge "$was" ] || hit "${keep_n[i]}" "$path" 0 "matching lines went from $was to $now"
  done
  for i in ${total_re[@]+"${!total_re[@]}"}; do
    in_total "$path" || break
    was=$(count "$work/old" "${total_re[i]}") now=$(count "$work/new" "${total_re[i]}")
    total_was[i]=$((total_was[i] + was)) total_now[i]=$((total_now[i] + now))
    for j in ${minus_re[@]+"${!minus_re[@]}"}; do
      [ "${minus_n[j]}" = "${total_n[i]}" ] || continue
      was=$(count "$work/old" "${minus_re[j]}") now=$(count "$work/new" "${minus_re[j]}")
      total_was[i]=$((total_was[i] - was)) total_now[i]=$((total_now[i] - now))
    done
  done
  for i in ${lock_re[@]+"${!lock_re[@]}"}; do
    path_matches "$path" "${lock_re[i]}" || continue
    case "$nmode" in
      100644 | 100755) ;;
      *) hit "${lock_n[i]}" "$path" 0 "the lockfile is gone or is no longer a regular file"; continue ;;
    esac
    lock_changes "$work/old" "$work/new"
    while IFS=$'\t' read -r at msg; do hit "${lock_n[i]}" "$path" "$at" "$msg"; done <"$work/lock"
  done
done <"$work/raw"
[ -z "$meta" ] || die "truncated output from git diff --raw"
# "-" stands for no single file.
for i in ${total_re[@]+"${!total_re[@]}"}; do
  [ "${total_now[i]}" -ge "${total_was[i]}" ] ||
    hit "${total_n[i]}" - 0 "in all changed files together, matching lines went from ${total_was[i]} to ${total_now[i]}"
done

# ---------------------------------------------------------------- verdict

summary() { [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n' "$@" >>"$GITHUB_STEP_SUMMARY"; }
if [ -s "$work/release" ]; then
  summary '### To review before the next release' ''
  while IFS=$'\t' read -r rule path; do
    printf 'release: [%s] %s\n' "$rule" "$path"
    summary "    [$rule] $path"
  done <"$work/release"
  summary ''
fi
summary '### Hard red lines' ''

if [ ! -s "$hits" ]; then
  summary 'None'
  printf 'redline-guard: passed, no hard red line\n'
  exit 0
fi

ev() {
  local v
  v=$(jq -er "$1 | strings" "$GITHUB_EVENT_PATH" 2>/dev/null) || v=''
  printf '%s' "${v%$'\r'}"
}
[ "$(ev .pull_request.head.sha)" = "$head_sha" ] || die "the event is not for head $head_sha"
pr=$(jq -er '.pull_request.number | numbers' "$GITHUB_EVENT_PATH" 2>/dev/null) || die "the event has no pull request number"
pr=${pr%$'\r'}
[[ $pr =~ ^[1-9][0-9]*$ ]] || die "the event's pull request number is not a positive integer"

is_approver() {
  local a
  for a in ${approvers[@]+"${approvers[@]}"}; do [ "${a,,}" != "${1,,}" ] || return 0; done
  return 1
}

# Every review of the pull request, oldest first, as "<id> <state> <login> <commit_id>" lines
# in $work/reviews. Reads page after page until a page is short. Anything unexpected is fatal:
# an approval must never come from a guess.
read_reviews() {
  local api repo url page=1 per_page=100 code n rc
  [ -n "${GITHUB_TOKEN:-}" ] || die "GITHUB_TOKEN is required to read the reviews"
  repo=${GITHUB_REPOSITORY:-}
  [[ $repo =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] || die "GITHUB_REPOSITORY must be <owner>/<repo>"
  api=${GITHUB_API_URL:-https://api.github.com}
  : >"$work/reviews"
  while :; do
    url="$api/repos/$repo/pulls/$pr/reviews?per_page=$per_page&page=$page"
    rc=0
    code=$(curl -sS --max-time 60 -o "$work/page" -w '%{http_code}' \
      -H "Authorization: Bearer $GITHUB_TOKEN" -H 'Accept: application/vnd.github+json' \
      -H 'X-GitHub-Api-Version: 2022-11-28' "$url") || rc=$?
    [ "$rc" -eq 0 ] || die "cannot read page $page of the reviews: curl exited with status $rc"
    [ "$code" = 200 ] || die "cannot read page $page of the reviews: HTTP status $code"
    jq -e 'type == "array" and all(.[];
        type == "object" and (.id | type) == "number" and (.state | type) == "string"
        and (.user == null or (.user.login | type) == "string")
        and ((.commit_id | type) == "string" or .commit_id == null))' "$work/page" >/dev/null ||
      die "page $page of the reviews is not a list of reviews"
    jq -r '.[] | [(.id | tostring), .state, (.user.login // "-"), (.commit_id // "-")]
        | map(if . == "" then "-" else gsub("[[:space:]]"; "_") end) | join(" ")' "$work/page" >>"$work/reviews" || die "jq failed"
    n=$(jq length "$work/page") || die "jq failed"
    n=${n%$'\r'}
    [ "$n" -ge "$per_page" ] || break
    page=$((page + 1))
    [ "$page" -le 100 ] || die "more than $((per_page * 100)) reviews"
  done
  sort -n -o "$work/reviews" "$work/reviews" || die "sort failed"
}

# The latest state-setting review of each approver.
declare -A last_state=() last_commit=()
read_reviews
while read -r _ state login commit; do
  commit=${commit%$'\r'} # jq on Windows ends lines with CR LF
  is_approver "$login" || continue
  case "$state" in
    APPROVED | CHANGES_REQUESTED | DISMISSED) last_state[${login,,}]=$state last_commit[${login,,}]=$commit ;;
    COMMENTED | PENDING) ;;
    *) die "unknown review state $(show "$state")" ;;
  esac
done <"$work/reviews"
approved_by=''
for login in "${!last_state[@]}"; do
  if [ "${last_state[$login]}" = APPROVED ] && [ "${last_commit[$login]}" = "$head_sha" ]; then
    approved_by=$login
  else
    printf 'redline-guard: the latest review by %s is %s for commit %s, not an approval of head %s\n' \
      "$(show "$login")" "${last_state[$login]}" "$(show "${last_commit[$login]}")" "$head_sha"
  fi
done

printf 'redline-guard: %s hard red line(s):\n' "$(wc -l <"$hits" | tr -d ' ')"
while IFS=$'\t' read -r rule path n msg; do
  printf 'finding: [%s] %s:%s: %s\n' "$rule" "$path" "$n" "$msg"
  summary "    [$rule] $path:$n: $msg" # four spaces keep file names in a code block
  [ -z "$approved_by" ] || continue
  at="file=$(esc_prop "$path"),"
  [ "$n" = 0 ] || at+="line=$n,"
  [ "$path" != - ] || at=''
  printf '::error %stitle=cleanroom %s::%s\n' "$at" "$rule" "$msg"
done <"$hits"

if [ -n "$approved_by" ]; then
  summary '' "Approved by $approved_by for $head_sha."
  printf 'redline-guard: approved by %s for head %s\n' "$approved_by" "$head_sha"
  exit 0
fi
[ "${#approvers[@]}" -gt 0 ] || printf 'redline-guard: redline-common.txt names no approver, so no review can approve\n'
rerun="gh run rerun ${GITHUB_RUN_ID:-<run id>} --failed"
summary '' "Blocked. An approver reads the red lines above and approves $head_sha once (Review changes, Approve). An approval does not start a run: rerun this one with \`$rerun\`. A push makes a new head, which needs its own approval."
printf 'redline-guard: BLOCKED until an approver approves head %s; after the approval, rerun this run: %s\n' "$head_sha" "$rerun"
exit 1
