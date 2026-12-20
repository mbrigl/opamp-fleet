#!/usr/bin/env bash
#
# Self-test of scripts/host/github/check-github.sh.
#
# Each case builds a throwaway git repository under a temporary directory: a CONTRIBUTING.md with
# the required-checks markers, a workflow, and a local runner whose one job calls it. It runs the
# check against it and asserts the exit code and, for a failing case, the key and the data of the
# violation. The baseline passes; every other case breaks one thing or keeps it whole. The cases
# stand in the fixture table scripts/host/github/fixtures/check-github.txt, which says its format,
# so that a port of the check is held to them. They came from the table of scripts/check-docs.sh,
# with the rules this check took over from it.
#
# Verifies: NUC-host-is-an-adapter NUC-template-learns-from-projects NUC-checks-are-bash
# Inputs: scripts/host/github/ scripts/lib/
#
# Usage:
#     scripts/host/github/test-check-github.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=../../lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../lib/selftest.sh"
CHECK="$ROOT/scripts/host/github/check-github.sh"
TABLE="$ROOT/scripts/host/github/fixtures/check-github.txt"

# repo <name> — a fixture repository that passes every rule, printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/scripts" "$dir/.github/workflows"
  git -C "${dir:?}" init -q -b main
  # shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
  printf '# Contributing\n\n## Repository settings\n\n<!-- required-checks begin -->\n`docs`\n<!-- required-checks end -->\n' \
    > "$dir/CONTRIBUTING.md"
  printf 'jobs:\n  docs:\n    steps:\n      - run: bash scripts/check-all.sh\n' > "$dir/.github/workflows/checks.yml"
  echo 'run "Documentation consistency" scripts/check-docs.sh' > "$dir/scripts/check-all.sh"
  echo "$dir"
}

# step <dir> <step> — apply one step of a tree to the fixture.
step() {
  local dir="$1" op id rest text old new how
  read -r op id _ <<< "$2"
  rest="${2#"$op" }" rest="${rest#"$id" }"
  text="${rest//\\n/$'\n'}"
  case "$op" in
    text) mkdir -p "$(dirname "$dir/$id")" && printf '%s\n' "$text" >> "$dir/$id" ;;
    write) mkdir -p "$(dirname "$dir/$id")" && printf '%s' "$text" > "$dir/$id" ;;
    edit)
      # ENVIRON, unlike -v, hands awk the texts as they are, a backslash included.
      if [[ "$rest" == *" =>" ]]; then old="${rest% =>}" new="" how=del; else old="${rest%% => *}" new="${rest#* => }" how=put; fi
      OLD="$old" NEW="$new" awk -v how="$how" '
        index($0, ENVIRON["OLD"]) == 1 && !done { done = 1; if (how == "put") print ENVIRON["NEW"]; next }
        { print }
        END { exit !done }' "$dir/$id" > "$dir/$id.tmp" \
        || { echo "fixture table: no line of $id starts with '$old'" >&2; exit 2; }
      mv "$dir/$id.tmp" "$dir/$id" ;;
    rm) rm -r "${dir:?}/$id" ;;
    setup) echo "# Template setup" > "$dir/TEMPLATE-SETUP.md" ;;
    *) echo "fixture table: unknown step '$op'" >&2; exit 1 ;;
  esac
}

n=0
while IFS= read -r line; do
  table_row "$line" "^github/[a-z0-9-]+ \\| " || continue
  n=$((n + 1))
  line="$(table_hyphens "$line")"
  IFS=$'\x1f' read -r rule want needle name tree <<< "${line// | /$'\x1f'}"
  tree="${tree//$'\x1f'/ | }"
  [[ "$tree" != - ]] || tree=""
  d="$(repo "case-$n")"
  while IFS= read -r s; do [[ -z "$s" ]] || step "$d" "$s"; done <<< "${tree//; /$'\n'}"
  git -C "${d:?}" add -A
  out="$(bash "$CHECK" --root "$d" 2>&1)"
  table_case "$rule: $name" "$want" "$needle" "$?" "$out"
done < "$TABLE"
((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }

# The template passes the check, and an argument the check does not read is refused with exit 2
# (NUC-checks-are-bash §9).
out="$(bash "$CHECK" --root "$ROOT" 2>&1)"; rc=$?
check "the template passes the check" test "$rc" = 0
((rc == 0)) || printf '    %s\n' "$out" >&2
out="$(bash "$CHECK" --verbose 2>&1)"; rc=$?
check "an argument the check does not read is refused" test "$rc" = 2

summary "GitHub adapter check self-test"
