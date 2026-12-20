#!/usr/bin/env bash
#
# Self-test of scripts/check-fixups.sh.
#
# Each case builds a history in a throwaway git repository, runs the check against it with the
# arguments of a pull request or none, and asserts the exit code and the key and data of the line
# that names a fixup. The cases stand in the table scripts/fixtures/check-fixups.txt, which says
# its format and what each case decides, so that a port of the check is held to them. The table is
# read twice, the second time against a copy of the check that rewords its messages.
#
# Verifies: NUC-main-only-via-pr
# Inputs: scripts/check-fixups.sh scripts/lib/ scripts/fixtures/check-fixups.txt
#
# Usage:
#     scripts/test-check-fixups.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-fixups.sh"
TABLE="$ROOT/scripts/fixtures/check-fixups.txt"

# repo <name> — a fixture repository on main with one commit, 'start', printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  commit_in "$dir" start
  echo "$dir"
}

# commit_in <dir> <subject> [<body>] — an empty commit with the subject and the body.
commit_in() {
  git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid \
    commit -q --allow-empty -m "$2" ${3:+-m "$3"}
}

# step <dir> <step> — apply one step of a history to the fixture.
step() {
  local dir="$1" op arg
  read -r op arg <<< "$2"
  fixture "$dir"
  case "$op" in
    commit) commit_in "$dir" "$arg" ;;
    body) commit_in "$dir" "$arg" "folds fixup! in the body" ;;
    base) git -C "$dir" tag base ;;
    head) git -C "$dir" tag head ;;
    branch) git -C "$dir" checkout -q -b "$arg" ;;
    *) echo "fixture table: unknown step '$op'" >&2; exit 2 ;;
  esac
}

# table_cases <prefix> — run each case of the table against $CHECK.
table_cases() {
  local n=0 line want needle name argv history s d out rc a
  local -a args
  while IFS= read -r line; do
    table_row "$line" "^(pass|fail) \\| " || continue
    n=$((n + 1))
    IFS=$'\x1f' read -r want needle name argv history <<< "${line// | /$'\x1f'}"
    args=()
    if [[ "$argv" != - ]]; then
      for a in $argv; do [[ "$a" == '""' ]] && args+=("") || args+=("$a"); done
    fi
    d="$(repo "$1-$n")"
    while IFS= read -r s; do [[ -z "$s" ]] || step "$d" "$s"; done <<< "${history//; /$'\n'}"
    out="$(bash "$CHECK" --root "$d" "${args[@]}" 2>&1)"; rc=$?
    table_case "$name" "$want" "$needle" "$rc" "$out"
  done < "$TABLE"
  ((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }
}
table_cases table

# --- arguments -----------------------------------------------------------------------------------

d="$(repo args)"
out="$(bash "$CHECK" --root "$d" main base 2>&1)"; rc=$?
check "a pull request into main without a head is refused" test "$rc" -eq 2
out="$(bash "$CHECK" --root "$d" main nothing HEAD 2>&1)"; rc=$?
check "a base that names no commit is refused" test "$rc" -eq 2 -a -n "$out"
out="$(bash "$CHECK" --root "$d" a b c d 2>&1)"; rc=$?
check "a fourth argument is refused" test "$rc" -eq 2

# --- the key decides, not the wording ------------------------------------------------------------

# Every message the table expects, reworded in a copy of the check, its keys and its data kept: the
# table still passes.
copy="$work/reworded/scripts"
mkdir -p "$copy"
cp -R "$ROOT/scripts/lib" "$copy/"
sed -E '/\[history\//s/ (a|is|no|not|the|of|it) / reworded /g' "$CHECK" > "$copy/check-fixups.sh"
keyed="$(grep -c '\[history/' "$CHECK")"
check "a copy of the check rewords each message with a key" \
  test "$keyed" -gt 0 -a "$keyed" -eq "$(grep -c ' reworded .*\[history/' "$copy/check-fixups.sh")"
CHECK="$copy/check-fixups.sh"
table_cases reworded

# --- summary -------------------------------------------------------------------------------------

summary "Fixups check self-test"
