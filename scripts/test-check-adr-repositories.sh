#!/usr/bin/env bash
#
# Self-test of scripts/check-adr-repositories.sh. Verifies: DEV-records-split-by-repository
#
# The cases stand in the table scripts/fixtures/check-adr-repositories.txt: each writes a
# docs/adr/, a crates/ and a list of its own under a temporary directory, runs the check against
# it, and asserts the exit code, the rule key, and the file, the identifier or the directory the
# finding names. Then the record of this repository against its list, and last, the arguments the
# check refuses.
#
# Usage:
#     scripts/test-check-adr-repositories.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-adr-repositories.sh"
TABLE="$ROOT/scripts/fixtures/check-adr-repositories.txt"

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
  mkdir -p "$d/docs/adr" "$d/scripts"
  for c in fleet-agent fleet-protocol fleet-server fleet-server-ha hivevm-nofollow hivevm-pki; do
    mkdir -p "$d/crates/$c"
  done
  while IFS= read -r step; do
    read -r op id word _ <<< "$step"
    case "$op" in
      adr)
        st="$(status "$word")" || exit 2
        text="${step#adr "$id" "$word" }"
        printf '# %s: decision\n\n- **Status:** %s\n- **Applies to:** %s\n\n## Decision\n\nWe will.\n' \
          "$id" "$st" "${text// ⏎ /$'\n'}" > "$d/docs/adr/$id.md" ;;
      list) printf '%s\n' "${id:-}" >> "$d/scripts/adr-repositories.txt" ;;
      dir) mkdir -p "$d/crates/$id" ;;
      *) echo "fixture table: unknown step '$step'" >&2; exit 2 ;;
    esac
  done <<< "${tree// ;; /$'\n'}"
  out="$(bash "$CHECK" --root "$d" 2>&1)"
  table_case "$name" "$want" "$field" "$?" "$out"
done < "$TABLE"
((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }

# --- case: this repository -------------------------------------------------------------------

check "the record of this repository passes against its list" bash "$CHECK" --root "$ROOT"

# --- cases: the arguments --------------------------------------------------------------------

mkdir -p "$work/usage"
check "an argument it does not read exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$work/usage" --other
check "a root that is no directory exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$work/absent"

summary "ADR repositories check self-test"
