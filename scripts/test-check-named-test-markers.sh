#!/usr/bin/env bash
#
# Self-test of scripts/check-named-test-markers.sh. Verifies: NUC-decisions-cite-tests
#
# The cases stand in the table scripts/fixtures/check-named-test-markers.txt: each builds a throwaway
# git repository with ADRs whose Enforcement names tests and a Rust file that defines them, runs the
# check against it, and asserts the exit code, the rule key, and the record and the test the finding
# names. Last, the two lines of scripts/check-all.sh that run the check.
#
# Inputs: scripts/check-named-test-markers.sh scripts/fixtures/ scripts/lib/ scripts/check-all.sh
#
# Usage:
#     scripts/test-check-named-test-markers.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-named-test-markers.sh"
TABLE="$ROOT/scripts/fixtures/check-named-test-markers.txt"

# status <word> — an ADR's status line for a step's status.
status() {
  case "$1" in
    accepted) echo "🟢 accepted" ;;
    proposed) echo "🟡 proposed" ;;
    rejected) echo "🔴 rejected" ;;
    superseded:*) echo "⚪ superseded by ${1#superseded:}" ;;
    *) echo "fixture table: unknown status '$1'" >&2; return 1 ;;
  esac
}

# repo <name> — create an empty fixture repository and print its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/docs/adr"
  git -C "${dir:?}" init -q
  echo "$dir"
}

# --- cases of the table ----------------------------------------------------------------------

n=0
while IFS= read -r line; do
  table_row "$line" "^(pass|fail) \\| " || continue
  n=$((n + 1))
  IFS=$'\x1f' read -r want field name tree <<< "$(line="$(table_hyphens "$line")"; echo "${line// | /$'\x1f'}")"
  d="$(repo "table-$n")"
  fixture "$d"
  while IFS= read -r step; do
    read -r op id word names <<< "$step"
    case "$op" in
      adr)
        status="$(status "$word")" || exit 2
        {
          printf '# %s: decision\n\n- **Status:** %s\n\n' "$id" "$status"
          printf '## Decision\n\nWe will.\n\n## Enforcement\n\n'
          # shellcheck disable=SC2016 # the backticks are Markdown's
          for test in $names; do printf -- '- `%s` decides it.\n' "$test"; done
        } > "$d/docs/adr/$id.md" ;;
      text)
        mkdir -p "$(dirname "$d/$id")"
        text="${step#text "$id" }" text="${text//%mark/Verifies:}"
        printf '%s\n' "${text// ⏎ /$'\n'}" > "$d/$id" ;;
      *) echo "fixture table: unknown step '$step'" >&2; exit 2 ;;
    esac
  done <<< "${tree// ;; /$'\n'}"
  git -C "$d" add -A
  out="$(bash "$CHECK" --root "$d" 2>&1)"
  table_case "$name" "$want" "$field" "$?" "$out"
done < "$TABLE"

# --- cases: the runner -----------------------------------------------------------------------

check "check-all.sh runs the check" \
  grep -qx -- 'run "Named test markers" scripts/check-named-test-markers.sh' "$ROOT/scripts/check-all.sh"
check "check-all.sh runs the self-test" \
  grep -qx -- 'run "Named test markers self-test" scripts/test-check-named-test-markers.sh' \
  "$ROOT/scripts/check-all.sh"

# --- summary -------------------------------------------------------------------------------

summary "Named test markers self-test"
