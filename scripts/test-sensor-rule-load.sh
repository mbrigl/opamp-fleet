#!/usr/bin/env bash
#
# Self-test of scripts/sensor-rule-load.sh.
#
# Verifies: NUC-checks-are-bash
#
# Each case builds a throwaway git repository under a temporary directory with an AGENTS.md of a
# known size, skills, and an ADR it writes, runs the sensor against it, and asserts the exit code
# and the figures a reader would meet: the start counts AGENTS.md, and its total is AGENTS.md
# plus what the binding ADRs sensor prints, which an ADR whose Applies to is prose makes grow; the
# skills are listed largest first; a repository without AGENTS.md or skills still reports; and a
# root that is no repository or an argument the sensor does not read exits 2.
#
# Inputs: scripts/sensor-rule-load.sh scripts/sensor-binding-adrs.sh scripts/lib/
#
# Usage:
#     scripts/test-sensor-rule-load.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SENSOR="$ROOT/scripts/sensor-rule-load.sh"

# repo <name> — an empty git repository, printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  echo "$dir"
}

# skill <dir> <name> <words...> — a skill whose SKILL.md holds the words.
skill() {
  fixture "$1"
  mkdir -p "$1/.agents/skills/$2"
  printf '%s\n' "${*:3}" > "$1/.agents/skills/$2/SKILL.md"
}

# expect <exit code> <name> <dir> <needle> [absent] [args...] — run the sensor; its output must
# contain the needle, and must not contain the second needle when one is given.
expect() {
  local want="$1" name="$2" dir="$3" needle="$4" absent="${5:-}" out rc
  shift 5 2>/dev/null || shift $#
  out="$(bash "$SENSOR" --root "$dir" "$@" 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* && ( -z "$absent" || "$out" != *"$absent"* ) ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (exit $rc, want $want)" >&2
  printf '%s\n' "$out" | sed 's/^/    /' >&2
}

# start <dir> — the words of the start, as the headline gives them.
start() { bash "$SENSOR" --root "$1" 2>/dev/null | sed -n 's/^Rule load sensor: a session starts from \([0-9]*\) words.*/\1/p'; }

d="$(repo agents)"
printf 'one two three\n' > "$d/AGENTS.md"
expect 0 "the start counts the words of AGENTS.md" "$d" "AGENTS.md 3," "a skill adds"

skill "$d" small one two
skill "$d" big one two three four five
expect 0 "the skills are listed largest first, with their words" "$d" "a skill adds: big 5, small 2"

# total <dir> — AGENTS.md and what the binding ADRs sensor prints for a path no ADR names, counted
# here apart from the sensor.
total() {
  local agents prose
  agents="$(wc -w < "$1/AGENTS.md")"
  prose="$(bash "$ROOT/scripts/sensor-binding-adrs.sh" --root "$1" --sections --path x/ 2>/dev/null | wc -w)"
  echo $((agents + prose))
}

before="$(start "$d")"
mkdir -p "$d/docs/adr"
# The identifier is assembled at run time: a literal one would be a reference that check-docs.sh
# holds against the repository.
adr="OPS"; adr+="-fixture-prose"
printf '# %s: A fixture\n\n- **Status:** 🟢 accepted\n- **Applies to:** every answer the fixture gives in prose\n\n## Decision\n\nWe will answer.\n' "$adr" \
  > "$d/docs/adr/$adr.md"
after="$(start "$d")"
if [[ -n "$before" && -n "$after" ]] && ((after > before)); then
  passed=$((passed + 1))
else
  failed=$((failed + 1))
  echo "FAIL: an ADR whose Applies to is prose adds to the start ($before, then $after)" >&2
fi
expect 0 "the start is AGENTS.md plus the binding ADRs sensor's prose" "$d" "starts from $(total "$d") words"

d="$(repo bare)"
expect 0 "a repository without AGENTS.md or skills still reports" "$d" "AGENTS.md 0," "a skill adds"

mkdir -p "$work/nogit"
expect 2 "a root that is no repository exits 2" "$work/nogit" "no git repository"
expect 2 "an argument the sensor does not read exits 2" "$d" "usage" "" --verbose

summary "Rule load sensor self-test"
