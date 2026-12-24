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
#   added-code     an added line outside Rust test code, or more such lines than before
#   keep rules     a changed file with fewer matching lines than before
# Output names the file, line number and rule. It never prints the line itself,
# which may hold a credential.
#
# Approval. A hit fails the job unless this run was triggered by an approver
# (an "approver" line of redline-common.txt) adding the label redline-approved.
# The approval therefore covers exactly the head commit of that event: a push
# starts a run that fails again, although the label is still on the pull
# request. Remove the label and add it again after reviewing the new commit.
#
# Exit status: 0 no hard red line, or approved; 1 hard red line without
# approval, or no merge base; 2 a rule file, the event or git could not be read.
set -euo pipefail
export LC_ALL=C

LABEL=redline-approved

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
    except) name=except re=$rest ;;
    path | deleted | added | added-code | keep)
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
    path) path_n+=("$name"); path_re+=("$re") ;;
    deleted) deleted_n+=("$name"); deleted_re+=("$re") ;;
    added) added_n+=("$name"); added_re+=("$re") ;;
    added-code) code_n+=("$name"); code_re+=("$re") ;;
    keep) keep_n+=("$name"); keep_re+=("$re") ;;
  esac
}
read_lines "$here/policy.txt" policy_line
read_lines "$here/redline-common.txt" rule_line
read_lines "$here/redline-$project.txt" rule_line

# ---------------------------------------------------------------- scan

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
hits="$work/hits"
: >"$hits"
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
    marked && line ~ /^#\[.*\]$/ { next }
    marked && line ~ /^(pub(\([a-z]+\))? )?mod [A-Za-z0-9_]+ \{$/ { inside = 1 }
    { marked = 0 }' "$2" >"$3" || die "awk failed"
}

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
  : >"$work/added"; : >"$work/numbers"
  awk -v added="$work/added" -v numbers="$work/numbers" '
    /^diff --git / { body = 0; next }
    /^@@ / { body = 1; n = $3; sub(/^\+/, "", n); sub(/,.*/, "", n); n += 0; next }
    body && /^\+/ { print substr($0, 2) > added; print n++ > numbers }' "$work/patch" || die "awk failed"
  for i in ${added_re[@]+"${!added_re[@]}"}; do
    grep_to "$work/found" -anE -e "${added_re[i]}" "$work/added"
    while IFS=: read -r at _; do
      hit "${added_n[i]}" "$path" "$(sed -n "${at}p" "$work/numbers")" "added a line this rule covers"
    done <"$work/found"
  done

  blob_to "$work/old" "$omode" "$osha"
  blob_to "$work/new" "$nmode" "$nsha"
  if [ "${#code_re[@]}" -gt 0 ]; then
    without_tests "$path" "$work/old" "$work/old-code"
    without_tests "$path" "$work/new" "$work/new-code"
    # The added lines among them, each still at its line number.
    awk 'FILENAME == ARGV[1] { added[$1]; next } { print (FNR in added) ? $0 : "" }' \
      "$work/numbers" "$work/new-code" >"$work/added-code" || die "awk failed"
  fi
  for i in ${code_re[@]+"${!code_re[@]}"}; do
    grep_to "$work/found" -anE -e "${code_re[i]}" "$work/added-code"
    while IFS=: read -r at _; do
      hit "${code_n[i]}" "$path" "$at" "added a line this rule covers"
    done <"$work/found"
    [ ! -s "$work/found" ] || continue
    # Test code can become shipped code without an added line, when its #[cfg(test)] goes.
    grep_to "$work/n-old" -acE -e "${code_re[i]}" "$work/old-code"
    grep_to "$work/n-new" -acE -e "${code_re[i]}" "$work/new-code"
    was=$(cat "$work/n-old") now=$(cat "$work/n-new")
    [ "$now" -le "$was" ] || hit "${code_n[i]}" "$path" 0 "matching lines outside test code went from $was to $now"
  done
  for i in ${keep_re[@]+"${!keep_re[@]}"}; do
    grep_to "$work/n-old" -acE -e "${keep_re[i]}" "$work/old"
    grep_to "$work/n-new" -acE -e "${keep_re[i]}" "$work/new"
    was=$(cat "$work/n-old") now=$(cat "$work/n-new")
    [ "$now" -ge "$was" ] || hit "${keep_n[i]}" "$path" 0 "matching lines went from $was to $now"
  done
done <"$work/raw"
[ -z "$meta" ] || die "truncated output from git diff --raw"

# ---------------------------------------------------------------- verdict

summary() { [ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n' "$@" >>"$GITHUB_STEP_SUMMARY"; }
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
approved_by=''
if [ "$(ev .action)" = labeled ] && [ "$(ev .label.name)" = "$LABEL" ]; then
  sender=$(ev .sender.login)
  for a in ${approvers[@]+"${approvers[@]}"}; do
    [ "${a,,}" != "${sender,,}" ] || approved_by=$sender
  done
  [ -n "$approved_by" ] ||
    printf 'redline-guard: %s was added by %s, who is not an approver in redline-common.txt\n' "$LABEL" "$(show "$sender")"
fi

printf 'redline-guard: %s hard red line(s):\n' "$(wc -l <"$hits" | tr -d ' ')"
while IFS=$'\t' read -r rule path n msg; do
  printf 'finding: [%s] %s:%s: %s\n' "$rule" "$path" "$n" "$msg"
  summary "    [$rule] $path:$n: $msg" # four spaces keep file names in a code block
  [ -z "$approved_by" ] || continue
  at="file=$(esc_prop "$path")"
  [ "$n" = 0 ] || at+=",line=$n"
  printf '::error %s,title=cleanroom %s::%s\n' "$at" "$rule" "$msg"
done <"$hits"

if [ -n "$approved_by" ]; then
  summary '' "Approved by $approved_by for $head_sha."
  printf 'redline-guard: approved by %s for head %s\n' "$approved_by" "$head_sha"
  if [ "$approved_by" = "$(ev .pull_request.user.login)" ]; then
    printf 'redline-guard: the approver also opened this pull request; this check cannot tell a person from an agent using the same account\n'
  fi
  exit 0
fi
[ "${#approvers[@]}" -gt 0 ] || printf 'redline-guard: redline-common.txt names no approver, so no label can approve\n'
summary '' "Blocked. An approver reviews $head_sha, then adds the label $LABEL. If the label is already there, remove it and add it again."
printf 'redline-guard: BLOCKED until an approver reviews this head and adds the label %s\n' "$LABEL"
exit 1
