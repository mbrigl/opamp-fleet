#!/usr/bin/env bash
#
# Self-test of scripts/check-project-docs.sh. Verifies: NUC-adrs-are-named-by-category
#
# The cases stand in the table scripts/fixtures/check-project-docs.txt: each changes a throwaway git
# repository — a README with a Template section, a CONTRIBUTING.md with a Project Layout and a
# Repository settings section, a workflow, and an ADR record with its index — runs the check against
# it, and asserts the exit code, the rule key, and what the finding names. ADR identifiers in this
# script are assembled, never written literally, so that no check reads its fixtures as references
# into this repository. Last, the rule keys in the script's header and functions, and the two lines
# of scripts/check-all.sh that run the check.
#
# Inputs: scripts/check-project-docs.sh scripts/fixtures/ scripts/lib/ scripts/check-all.sh
#
# Usage:
#     scripts/test-check-project-docs.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-project-docs.sh"
TABLE="$ROOT/scripts/fixtures/check-project-docs.txt"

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

# adr <dir> <id> <status> [<superseded id>...] — write one ADR with its header.
adr() {
  local dir="$1" id="$2" status old links=""
  status="$(status "$3")" || exit 2
  shift 3
  for old in "$@"; do links+="${links:+, }[$old]($old.md)"; done
  {
    printf '# %s: decision\n\n- **Status:** %s\n' "$id" "$status"
    [[ -z "$links" ]] || printf -- '- **Supersedes:** %s\n' "$links"
    printf -- '- **Applies to:** everything\n\n## Decision\n\nWe will.\n'
  } > "$dir/docs/adr/$id.md"
}

# repo <name> — a fixture repository that passes the check, printed as its path. The README has
# five lines and the workflow four, so that a line a case appends is the sixth or the fifth.
repo() {
  local dir="$work/$1" first
  first="$(printf '%s-decision-1' SEC)"
  mkdir -p "$dir/docs/adr" "$dir/.github/workflows"
  git -C "${dir:?}" init -q -b main

  {
    echo "# Fixture"
    echo
    echo "## Template"
    echo
    echo "- **Template release:** unreleased"
  } > "$dir/README.md"

  {
    echo "# Contributing"
    echo
    echo "## Project Layout"
    echo
    echo "## Repository settings"
  } > "$dir/CONTRIBUTING.md"

  {
    echo "jobs:"
    echo "  docs:"
    echo "    steps:"
    echo "      - run: bash scripts/check-docs.sh"
  } > "$dir/.github/workflows/checks.yml"

  {
    echo "# <CAT>-<slug>: title"
    echo
    echo "- **Status:** 🟡 proposed"
  } > "$dir/docs/adr/template.md"

  adr "$dir" "$first" proposed
  {
    echo "# Architecture Decision Records"
    echo
    echo "| ADR | Title | Applies to | Status |"
    echo "|-----|-------|------------|--------|"
    echo "| [$first]($first.md) | Decision | everything | 🟡 proposed |"
  } > "$dir/docs/adr/README.md"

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
    read -r op id word old <<< "$step"
    case "$op" in
      -) ;;
      adr)
        # shellcheck disable=SC2086 # one identifier per word
        adr "$d" "$id" "$word" $old ;;
      clauses)
        for ((i = 1; i <= word; i++)); do printf '\n%d. **Clause %d.** We will.\n' "$i" "$i"; done \
          >> "$d/docs/adr/$id.md" ;;
      add | text)
        mkdir -p "$(dirname "$d/$id")"
        [[ "$op" == add ]] || : > "$d/$id"
        text="${step#"$op $id "}" text="${text//=>/→}"
        printf '%s\n' "${text// ⏎ /$'\n'}" >> "$d/$id" ;;
      *) echo "fixture table: unknown step '$step'" >&2; exit 2 ;;
    esac
  done <<< "${tree// ;; /$'\n'}"
  git -C "$d" add -A
  out="$(bash "$CHECK" --root "$d" 2>&1)"
  table_case "$name" "$want" "$field" "$?" "$out"
done < "$TABLE"

# --- cases: the rule keys and the runner ---------------------------------------------------

for key in docs/named-sections docs/clause-citations; do
  check "the header lists $key, and one check carries it" \
    test "$(grep -cxE "#   $key|check_[a-z_]+\(\) \{  # $key" "$CHECK")" = 2
done
check "check-all.sh runs the check" \
  grep -qx -- 'run "Project documentation" scripts/check-project-docs.sh' "$ROOT/scripts/check-all.sh"
check "check-all.sh runs the self-test" \
  grep -qx -- 'run "Project documentation self-test" scripts/test-check-project-docs.sh' \
  "$ROOT/scripts/check-all.sh"

# --- summary -------------------------------------------------------------------------------

summary "Project documentation self-test"
