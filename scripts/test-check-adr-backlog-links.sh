#!/usr/bin/env bash
#
# Self-test of scripts/check-adr-backlog-links.sh. Verifies: NUC-checks-run-by-nuc
#
# The cases stand in the table scripts/fixtures/check-adr-backlog-links.txt: each writes a
# docs/adr/ and a docs/backlog/ of its own under a temporary directory, runs the check against
# it, and asserts the exit code, the rule key, and the ADR's file and the link the finding names.
# Last, the arguments the check refuses.
#
# Inputs: scripts/check-adr-backlog-links.sh scripts/fixtures/ scripts/lib/
#
# Usage:
#     scripts/test-check-adr-backlog-links.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-adr-backlog-links.sh"
TABLE="$ROOT/scripts/fixtures/check-adr-backlog-links.txt"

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

# --- cases of the table ----------------------------------------------------------------------

n=0
while IFS= read -r line; do
  table_row "$line" "^(pass|fail) \\| " || continue
  n=$((n + 1))
  IFS=$'\x1f' read -r want field name tree <<< "$(line="$(table_hyphens "$line")"; echo "${line// | /$'\x1f'}")"
  d="$work/table-$n"
  mkdir -p "$d/docs/adr" "$d/docs/backlog"
  printf '# An entry\n' > "$d/docs/backlog/an-entry.md"
  while IFS= read -r step; do
    read -r op id word _ <<< "$step"
    case "$op" in
      adr)
        st="$(status "$word")" || exit 2
        text="${step#adr "$id" "$word" }"
        printf '# %s: decision\n\n- **Status:** %s\n- **Applies to:** everything\n\n' "$id" "$st" \
          > "$d/docs/adr/$id.md"
        printf '## Decision\n\n%s\n' "${text// ⏎ /$'\n'}" >> "$d/docs/adr/$id.md" ;;
      text)
        mkdir -p "$(dirname "$d/$id")"
        text="${step#text "$id" }"
        printf '%s\n' "${text// ⏎ /$'\n'}" > "$d/$id" ;;
      rm) rm -r "${d:?}/$id" ;;
      *) echo "fixture table: unknown step '$step'" >&2; exit 2 ;;
    esac
  done <<< "${tree// ;; /$'\n'}"
  out="$(bash "$CHECK" --root "$d" 2>&1)"
  table_case "$name" "$want" "$field" "$?" "$out"
done < "$TABLE"
((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }

# --- cases: the arguments --------------------------------------------------------------------

mkdir -p "$work/usage"
check "an argument it does not read exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$work/usage" --other
check "a root that is no directory exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$work/absent"

summary "ADR backlog links check self-test"
