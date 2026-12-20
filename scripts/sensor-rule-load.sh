#!/usr/bin/env bash
#
# Sensor: the rule load, the words of rule text a session reads before it works.
#
# scripts/check-budget.sh holds the size of each rule file (NUC-rule-text-is-budgeted); this
# sensor adds them up the way a session meets them (AGENTS.md section 2), in words, as the budget
# counts them:
#
#   - the start: AGENTS.md, and what scripts/sensor-binding-adrs.sh --sections prints for a path
#     no ADR names, which is the Applies to of every ADR in force whose scope is prose;
#   - each skill: its SKILL.md, read when its procedure runs. The files a step of it opens, such
#     as a template or the catalogue of propose-adr, are not counted.
#
# Its figures are words, not tokens: the tokenizer is the model's, which the template does not
# fix. A release can quote the line to show what a change of the rules cost or saved. It reports
# and never fails.
#
# Pure bash + git. Usage:
#     scripts/sensor-rule-load.sh [--root <dir>]
# The root defaults to this repository; scripts/test-sensor-rule-load.sh passes fixtures.
# Exit code 0, except 2 on a root that is no git repository or an argument it does not read.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/sensor-rule-load.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
if ! git -C "$ROOT" rev-parse --git-dir >/dev/null 2>&1; then
  echo "Rule load sensor: '$ROOT' is no git repository." >&2
  exit 2
fi
BINDING="$(dirname "${BASH_SOURCE[0]}")/sensor-binding-adrs.sh"

# words <file> — the words of a file, 0 where it is missing.
words() { [[ -f "$1" ]] && wc -w < "$1" | tr -d ' ' || echo 0; }

# binding <path> — the words the binding ADRs sensor prints for a change that touches the path,
# or nothing where that sensor fails.
binding() {
  local out
  out="$(bash "$BINDING" --root "$ROOT" --sections --path "$1" 2>/dev/null)" || return 0
  wc -w <<< "$out" | tr -d ' '
}

# A path no ADR can name: its prose list alone is what every session reads.
agents="$(words "$ROOT/AGENTS.md")"
prose="$(binding ".rule-load-no-such-path")"
if [[ -z "$prose" ]]; then
  echo "Rule load sensor: AGENTS.md has $agents words; the binding ADRs sensor failed, so the start has no figure."
else
  echo "Rule load sensor: a session starts from $((agents + prose)) words: AGENTS.md $agents, the binding ADRs sensor $prose."
fi

skills=()
for f in "$ROOT"/.agents/skills/*/SKILL.md; do
  [[ -f "$f" ]] || continue
  name="${f%/SKILL.md}"
  skills+=("$(words "$f") ${name##*/}")
done
if ((${#skills[@]})); then
  echo "  - a skill adds: $(sort -rn <<< "$(printf '%s\n' "${skills[@]}")" \
    | awk '{ printf "%s%s %s", (NR > 1 ? ", " : ""), $2, $1 }')"
fi

exit 0
