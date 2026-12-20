#!/usr/bin/env bash
#
# Self-test of scripts/check-budget.sh.
#
# Each case builds a file tree in a throwaway directory, runs the check against it, and asserts the
# exit code and the key and data of the line it expects. The cases stand in the table
# scripts/fixtures/check-budget.txt, which says its format and what each case decides, so that a
# port of the check is held to them. The table is read in the locales C.UTF-8 and C, since a count
# must not move with the locale, and once more against a copy of the check that rewords its
# messages.
#
# Verifies: NUC-rule-text-is-budgeted
# Inputs: scripts/check-budget.sh scripts/lib/ scripts/fixtures/check-budget.txt
#
# Usage:
#     scripts/test-check-budget.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-budget.sh"
TABLE="$ROOT/scripts/fixtures/check-budget.txt"

# n_words <n> — <n> words 'w' on one line.
n_words() { local i; for ((i = 0; i < $1; i++)); do printf 'w '; done; echo; }

# step <dir> <step> — apply one step of a tree to the fixture directory.
step() {
  local dir="$1" op arg path n
  [[ "$dir" == "$work"/* ]] || { echo "step: '$dir' is no fixture under $work" >&2; exit 1; }
  read -r op arg <<< "$2"
  case "$op" in
    template) touch "$dir/TEMPLATE-SETUP.md" ;;
    file)
      read -r path n <<< "$arg"
      mkdir -p "$(dirname "$dir/$path")"
      n_words "$n" > "$dir/$path" ;;
    text)
      read -r path n <<< "$arg"
      mkdir -p "$(dirname "$dir/$path")"
      printf '%b' "$n" > "$dir/$path" ;;
    adr)
      read -r path n <<< "$arg"
      mkdir -p "$(dirname "$dir/$path")"
      { echo "# ${path##*/}: t"; echo; echo "## Context"; n_words 5; echo; echo "## Decision"
        n_words "$n"; echo; echo "## Consequences"; n_words 5; echo; echo "## Enforcement"
      } > "$dir/$path" ;;
    line) printf '%s\n' "$arg" >> "$dir/scripts/budget.txt" ;;
    nolist) rm "$dir/scripts/budget.txt" ;;
    *) echo "fixture table: unknown step '$op'" >&2; exit 2 ;;
  esac
}

# table_cases <prefix> — run each case of the table against $CHECK.
table_cases() {
  local n=0 line want needle name tree s d out rc
  while IFS= read -r line; do
    table_row "$line" "^(pass|fail) \\| " || continue
    line="$(table_hyphens "$line")"
    n=$((n + 1))
    IFS=$'\x1f' read -r want needle name tree <<< "${line// | /$'\x1f'}"
    d="$work/$1-$n"
    mkdir -p "$d/scripts"
    : > "$d/scripts/budget.txt"
    while IFS= read -r s; do [[ -z "$s" ]] || step "$d" "$s"; done <<< "${tree//; /$'\n'}"
    out="$(bash "$CHECK" --root "$d" 2>&1)"; rc=$?
    table_case "$name" "$want" "$needle" "$rc" "$out"
  done < "$TABLE"
  ((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }
}
LC_ALL=C.UTF-8 table_cases utf8
LC_ALL=C table_cases c

# --- arguments -----------------------------------------------------------------------------------

mkdir -p "$work/args"
out="$(bash "$CHECK" --root "$work/args" extra 2>&1)"; rc=$?
check "an argument it does not read is refused" test "$rc" -eq 2

# --- the key decides, not the wording ------------------------------------------------------------

# Every message the table expects, reworded in a copy of the check, its keys and its data kept: the
# table still passes.
copy="$work/reworded/scripts"
mkdir -p "$copy"
cp -R "$ROOT/scripts/lib" "$copy/"
sed -E '/\[budget\//s/ (a|is|no|not|the|of|it|its) / reworded /g' "$CHECK" > "$copy/check-budget.sh"
keyed="$(grep -c '\[budget/' "$CHECK")"
check "a copy of the check rewords each message with a key" \
  test "$keyed" -gt 0 -a "$keyed" -eq "$(grep -c ' reworded .*\[budget/' "$copy/check-budget.sh")"
CHECK="$copy/check-budget.sh"
table_cases reworded

# --- summary -------------------------------------------------------------------------------------

summary "Budget check self-test"
