#!/usr/bin/env bash
#
# Sensor: what the merged work cost in time, in rounds of review, and in tokens.
#
# For each of the ten newest merges on the first-parent line of main, it reports the branch, the
# whole hours from the branch's first commit to its merge, and the rounds of review. A claim made
# by a local branch has no commit, so the first commit of the branch, by its author date, stands
# for the claim. The rounds come from the Measures line of the branch's hand-off commit, as
# find_handoff of scripts/lib/git.sh finds it (AGENTS.md, section 5): its 'review rounds <n>', one
# figure the line's end or a '|' follows, which for a branch that gathers others is their sum.
# Without one, the rounds are unknown; 0 rounds are known. Its 'repeats <n>', where the line has
# it, says how many of them read again what an earlier round read, after its fixes: the first
# round of a ticket is no repeat, nor is the one round of a whole branch after its tickets
# (review/after-review.md). Each is a field of the line, between '|', that holds its name and one
# figure and nothing else. A repeats field that holds more, stands twice, or names as many
# repeats as rounds or more, but 0, reads as unknown. scripts/ready-for-main.sh refuses such a
# line on a branch it prepares; a branch that reaches main without it can still carry one.
# Its 'tokens <fresh> + <cache reads> cached' names the tokens of the branch and the
# branches it gathers, as nuc measure counts them (review/after-review.md); any other tokens
# field, 'tokens -' among them, or a second one leaves them unknown. The headline counts the
# merges read whose tokens are unknown, so a hand-off that skipped them shows on every run.
# A merge whose subject is GitHub's, 'Merge pull request #<n> from <owner>/<branch>',
# is named by its number and branch; any other merge by its subject. The
# merges read are those of scripts/sensor-release-notes.sh, its twin.
#
# The commits of a branch that were red alone are named by scripts/sensor-red-commits.sh.
#
# scripts/check-all.sh runs it, locally and in CI; it reads git only. It reports and never fails.
# scripts/test-sensor-work-measures.sh runs it on fixture repositories.
#
# Bash + coreutils + git + grep + sed; no host CLI (NUC-host-is-an-adapter §1). Usage:
#     scripts/sensor-work-measures.sh [--root <dir>]
# The root defaults to this repository. main is origin/main where it exists, else main. Exit
# code 0 always, except 2 on an unknown argument or a root that is no git repository.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"
# shellcheck source-path=SCRIPTDIR source=lib/git.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/git.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"

NAME="Work measures sensor"
usage="scripts/sensor-work-measures.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
last=10  # the merges read, the newest first
git -C "$ROOT" rev-parse --git-dir > /dev/null 2>&1 \
  || { echo "work measures sensor: '$ROOT' is no git repository." >&2; exit 2; }

main=origin/main
git -C "$ROOT" rev-parse -q --verify "$main^{commit}" > /dev/null || main=main

# Every merge on the first-parent line of main, the newest first: '<merge> <subject>'.
mapfile -t merges < <(git -C "$ROOT" log --first-parent --merges --format='%H %s' "$main" -- 2>/dev/null)
if ((${#merges[@]} == 0)); then
  echo "$NAME: no merge on main — nothing to report."
  exit 0
fi
read_n=$((last < ${#merges[@]} ? last : ${#merges[@]}))
lines=() untokened=0

for entry in "${merges[@]:0:read_n}"; do
  merge="${entry%% *}"
  merged_at="$(git -C "$ROOT" log -1 --format=%ct "$merge")"
  first_at="$(git -C "$ROOT" log --reverse --format=%at "$merge^1..$merge^2" | head -n 1)"
  hours=$(( (merged_at - ${first_at:-$merged_at}) / 3600 ))
  # The hand-off commit of the branch, as find_handoff of scripts/lib/git.sh finds it, carries the
  # Measures line.
  body="" c="$(cd "$ROOT" && find_handoff "$merge^1" "$merge^2")" c="${c%% *}"
  [[ "$c" == - ]] || body="$(git -C "$ROOT" log -1 --format=%B "$c")"
  # The fields of the line, between '|'. A field is its name and one figure alone: a field that
  # lists several figures, or carries text after its figure, is no figure.
  rounds="" repeats="" repeat_fields=0 tokens="" token_fields=0
  IFS='|' read -r -a fields <<< "$(grep -m1 '^- Measures:' <<< "$body" | sed 's/^- Measures://')"
  for field in "${fields[@]}"; do
    read -r field <<< "$field"
    if [[ "$field" =~ ^review\ rounds\ ([0-9]+)$ ]]; then rounds="${BASH_REMATCH[1]}"
    elif [[ "$field" == tokens* ]]; then
      token_fields=$((token_fields + 1))
      [[ "$field" =~ ^tokens\ ([0-9]+)\ \+\ ([0-9]+)\ cached$ ]] &&
        tokens="tokens ${BASH_REMATCH[1]} + ${BASH_REMATCH[2]} cached"
    elif [[ "$field" == repeats* ]]; then
      repeat_fields=$((repeat_fields + 1))
      [[ "$field" =~ ^repeats\ ([0-9]+)$ ]] && repeats="${BASH_REMATCH[1]}"
    fi
  done
  if [[ -n "$rounds" ]]; then
    reviews="$((10#$rounds)) round$( ((10#$rounds == 1)) || echo s) of review"
    if ((repeat_fields == 1)) && [[ -n "$repeats" ]] && ((10#$repeats == 0 || 10#$repeats < 10#$rounds)); then
      reviews+=", $repeats of them repeats"
    elif ((repeat_fields > 0)); then reviews+=", repeats unknown"; fi
  else reviews="rounds of review unknown"; fi
  if [[ -z "$tokens" ]] || ((token_fields != 1)); then
    tokens="tokens unknown" untokened=$((untokened + 1))
  fi
  lines+=("  - $(merge_name "${entry#* }"): $hours h from its first commit to its merge, $reviews, $tokens")
done
headline="$NAME: ${#merges[@]} merge$( ((${#merges[@]} == 1)) || echo s) on main, the newest $read_n read"
if ((untokened > 0)); then
  headline+="; $untokened of them $( ((untokened == 1)) && echo carries || echo carry) no tokens"
fi
echo "$headline."
printf '%s\n' "${lines[@]}"
exit 0
