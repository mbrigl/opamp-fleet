#!/usr/bin/env bash
#
# Self-test of scripts/check-named-tests.sh.
# Verifies: NUC-decisions-cite-tests NUC-checks-run-by-nuc
#
# The cases stand in the table scripts/fixtures/check-named-tests.txt: each builds a throwaway git
# repository with ADRs whose Enforcement names tests and the files that define them or do not,
# marked or not, runs the check against it, and asserts the exit code, the rule key, and the
# ADR, the test, and the files the finding names. Last, the arguments the check refuses and the
# two tables of nuc.toml that declare the check.
#
# Usage:
#     scripts/test-check-named-tests.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-named-tests.sh"
TABLE="$ROOT/scripts/fixtures/check-named-tests.txt"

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

# repo <name> — create a fixture repository with an empty docs/adr/ and tests/, printed as its
# path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/docs/adr" "$dir/tests"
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
        st="$(status "$word")" || exit 2
        text="${step#adr "$id" "$word" }"
        {
          printf '# %s: decision\n\n- **Status:** %s\n\n' "$id" "$st"
          printf '## Decision\n\nWe will.\n\n## Enforcement\n\n%s\n' "${text// ⏎ /$'\n'}"
        } > "$d/docs/adr/$id.md" ;;
      names)
        st="$(status "$word")" || exit 2
        {
          printf '# %s: decision\n\n- **Status:** %s\n\n' "$id" "$st"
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
((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }

# --- cases: the arguments --------------------------------------------------------------------

d="$(repo usage)"
check "an argument it does not read exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$d" --other
mkdir -p "$work/no-git"
check "a root that is no git repository exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$work/no-git"

# --- cases: the runner -----------------------------------------------------------------------

check "nuc.toml declares the check" \
  declared "Named tests" bash scripts/check-named-tests.sh
check "nuc.toml declares the self-test" \
  declared "Named tests self-test" bash scripts/test-check-named-tests.sh

summary "Named tests check self-test"
