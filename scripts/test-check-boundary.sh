#!/usr/bin/env bash
#
# Self-test of scripts/check-boundary.sh.
#
# Each case builds a file tree in a throwaway directory, runs the check against it, and asserts the
# exit code and the key and data of the line it expects. The cases stand in the table
# scripts/fixtures/check-boundary.txt, which says its format and what each case decides, so that a
# port of the check is held to them. The table is read twice, the second time against a copy of the
# check that rewords its messages. The last case runs the check on the template.
#
# Verifies: NUC-host-is-an-adapter
# Inputs: scripts/check-boundary.sh scripts/lib/ scripts/fixtures/check-boundary.txt
#
# Usage:
#     scripts/test-check-boundary.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-boundary.sh"
TABLE="$ROOT/scripts/fixtures/check-boundary.txt"

# step <dir> <step> — apply one step of a tree to the fixture directory.
step() {
  local dir="$1" op="${2%% *}" arg="" path
  [[ "$dir" == "$work"/* ]] || { echo "step: '$dir' is no fixture under $work" >&2; exit 1; }
  [[ "$2" == *" "* ]] && arg="${2#* }"
  case "$op" in
    line)
      path="${arg%% *}"
      mkdir -p "$(dirname "$dir/$path")"
      printf '%s\n' "${arg#"$path" }" >> "$dir/$path" ;;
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
    mkdir -p "$d"
    while IFS= read -r s; do [[ -z "$s" ]] || step "$d" "$s"; done <<< "${tree//; /$'\n'}"
    out="$(bash "$CHECK" --root "$d" 2>&1)"; rc=$?
    table_case "$name" "$want" "$needle" "$rc" "$out"
  done < "$TABLE"
  ((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }
}
table_cases table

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
sed -E '/\[boundary\//s/ (a|is|no|not|the|of|it|its) / reworded /g' "$CHECK" > "$copy/check-boundary.sh"
keyed="$(grep -c '\[boundary/' "$CHECK")"
check "a copy of the check rewords each message with a key" \
  test "$keyed" -gt 0 -a "$keyed" -eq "$(grep -c ' reworded .*\[boundary/' "$copy/check-boundary.sh")"
CHECK="$copy/check-boundary.sh"
table_cases reworded

# --- the template --------------------------------------------------------------------------------

# The core of the template calls no host and names none of its files.
out="$(bash "$ROOT/scripts/check-boundary.sh" --root "$ROOT" 2>&1)"; rc=$?
check "the check passes on the template" \
  test "$rc" = 0 -a -n "$(grep -F "[boundary/check:passed]" <<< "$out")"

# --- summary -------------------------------------------------------------------------------------

summary "Boundary check self-test"
