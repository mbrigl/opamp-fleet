#!/usr/bin/env bash
#
# Sensor: design revision due (NUC-design-is-revised).
#
# Reads the 'Last design revision' line of docs/ARCHITECTURE.md — the date of the last revision,
# or 'none yet', and the number of changes after which the next is due — counts the commits that
# touch anything outside docs/, merges excluded, since the commit that set that date, and reports
# the count and whether the revision is due. That commit is the oldest one whose diff of the
# overview adds the line with this date, its ordinal included; the history, not the clock, says
# where the count starts, so a commit made later on the same day counts and a change of the number
# alone does not reset it. A second revision on one day writes its ordinal after the date, '(2)',
# which the count then starts from. A date not yet committed counts nothing. When the revision
# is due, the directories those commits touched are listed with the number of changes each, the
# scope the design-revision skill takes; a path that no longer exists is no scope and is left
# out. It reports and never fails on the count; it fails when the line is missing or unreadable,
# because then it measures nothing.
#
# A change a closed spec covers is left out of the count and of the directories, since the spec's
# own revision surveyed it (NUC-design-is-revised §4). A spec is closed by the commit that deletes
# its docs/plan/<spec>/spec.md. Up to the commit on HEAD's first-parent line that holds that
# commit, a change is the spec's when it:
#   - deletes a file under docs/plan/<spec>/;
#   - is brought in by the merge of a branch ticket/<spec>/, which the merge's subject names as
#     the branch merged, not as the target after 'into';
#   - is brought in by the closing merge, the innermost merge whose range holds the closing
#     commit, unless it merges a feat/ branch, which carries topics of no spec too, or one of the
#     other items gives the change to another spec, any spec whose spec.md the history holds, so
#     that a pull request gathering a revision and another spec's tickets leaves those counted;
#   - names in its message a ticket of the spec, 'ticket 03 of <spec>' or 'tickets 01, 02 and 03
#     of <spec>', or the spec, 'spec <spec>', with <spec> a word of its own, not inside
#     NUC-<spec>. The message is read with its lines joined, and only for a name of letters,
#     digits, '.', '_', and '-'.
# A spec closed before the line covers nothing the count reads and is skipped. The report names
# how many it left out, and of which specs, three at most.
#
# A fixup is no change either: a commit whose subject starts with 'fixup! ', 'squash! ', or
# 'amend! ', since the rebuild of its branch folds it into the commit it names. It is left out of
# the count and of the directories, and never as a spec's change, so the report names it once,
# on a line after the spec's.
#
# The line:  **Last design revision:** <YYYY-MM-DD [(<n>)] or none yet>, due after <N> changes.
#
# Pure bash + git + coreutils. Usage:
#     scripts/sensor-revision-due.sh [--root <dir>]
# The root defaults to this repository; scripts/test-sensor-revision-due.sh passes fixtures.
# Exit code 0 when the line was read, 1 otherwise, and 2 on an argument it does not read
# or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/sensor-revision-due.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"
OVERVIEW="docs/ARCHITECTURE.md"
LINE_RE='\*\*Last design revision:\*\*[[:space:]]+([0-9]{4}-[0-9]{2}-[0-9]{2}( \([1-9][0-9]*\))?|none yet),[[:space:]]+due after[[:space:]]+([1-9][0-9]*)[[:space:]]+changes\.'

# merged_branch <subject> — the branch a merge's subject names as the one merged, as a pull
# request's merge ('Merge pull request #<n> from <owner>/<branch>') and git ('Merge branch
# '<branch>'', 'Merge remote-tracking branch '<remote>/<branch>'') write it; empty otherwise. The
# target a subject names after 'into' is not the branch merged.
MERGE_PR_RE='^Merge pull request #[0-9]+ from [^/ ]+/([^ ]+)'
MERGE_BRANCH_RE="^Merge (remote-tracking )?branch '([^']+)'"
merged_branch() {
  if [[ "$1" =~ $MERGE_PR_RE ]]; then
    echo "${BASH_REMATCH[1]}"
  elif [[ "$1" =~ $MERGE_BRANCH_RE ]]; then
    if [[ -n "${BASH_REMATCH[1]}" ]]; then echo "${BASH_REMATCH[2]#*/}"; else echo "${BASH_REMATCH[2]}"; fi
  fi
}

if [[ ! -f "$ROOT/$OVERVIEW" ]]; then
  echo "Design revision sensor: $OVERVIEW not found — the 'Last design revision' line lives there (NUC-design-is-revised §4)." >&2
  exit 1
fi
line="$(grep -m1 -F '**Last design revision:**' "$ROOT/$OVERVIEW")"
if [[ -z "$line" ]]; then
  echo "Design revision sensor: $OVERVIEW has no '**Last design revision:**' line — add one: '**Last design revision:** none yet, due after 50 changes.' (NUC-design-is-revised §4)" >&2
  exit 1
fi
if ! [[ "$line" =~ $LINE_RE ]]; then
  echo "Design revision sensor: the 'Last design revision' line of $OVERVIEW is unreadable — it reads '<YYYY-MM-DD [(<n>)] or none yet>, due after <N> changes.' (NUC-design-is-revised §4)" >&2
  exit 1
fi
date="${BASH_REMATCH[1]}"
number="${BASH_REMATCH[3]}"

# range — the commits the count reads: all of HEAD for 'none yet', otherwise those after the
# commit that set the date; empty when there is no history or the date is not committed yet.
range=()
if git -C "$ROOT" rev-parse --verify -q HEAD >/dev/null; then
  if [[ "$date" == "none yet" ]]; then
    range=(HEAD)
  else
    # The date and its ordinal up to the comma, the brackets as classes, which read alike in
    # git's basic and extended regular expressions.
    pattern="${date//(/[(]}"
    pattern="${pattern//)/[)]}"
    anchor="$(git -C "$ROOT" log --reverse --format=%H -G"Last design revision:.. *$pattern," HEAD -- "$OVERVIEW" | head -n1)"
    [[ -n "$anchor" ]] && range=("$anchor..HEAD")
  fi
fi
changes=()
((${#range[@]})) && mapfile -t changes < <(git -C "$ROOT" rev-list --no-merges "${range[@]}" -- . ':(exclude)docs')

# fixup — the changes whose subject starts with 'fixup! ', 'squash! ', or 'amend! ', the subjects
# scripts/check-fixups.sh reads: the rebuild of their branch folds each into the commit it names,
# so none is a change (NUC-design-is-revised §4).
declare -A fixup=()
((${#range[@]})) && while IFS= read -r line; do
  [[ "${line#* }" =~ ^(fixup|squash|amend)!\  ]] && fixup[${line%% *}]=1
done < <(git -C "$ROOT" log --no-merges --format='%H %s' "${range[@]}" -- . ':(exclude)docs')

# named_commits <range> <spec> — each commit of the range whose message names a ticket of the spec
# or the spec, as a word of its own, read with its lines joined. Only a name of letters, digits,
# '.', '_', and '-' is read so.
named_commits() {
  [[ "$2" =~ ^[A-Za-z0-9._-]+$ ]] || return 0
  git -C "$ROOT" log --no-merges --format='%x01%H%n%B' "$1" | awk -v spec="$2" '
    function names(b) { gsub(/[ \t]+/, " ", b); return b ~ re }
    BEGIN { s = spec; gsub(/[.]/, "[.]", s); w = "[^A-Za-z0-9_-]"
            re = "(^|" w ")([Tt]ickets? [0-9]+(( ?, ?|,? and )[0-9]+)* of|[Ss]pec) " s "(" w "|$)" }
    /^\001/ { if (c != "" && names(body)) print c; c = substr($0, 2); body = ""; next }
    { body = body " " $0 }
    END { if (c != "" && names(body)) print c }'
}

# elsewhere <range> <spec> — each commit of the range that another item of the clause gives to
# another spec: it deletes a file of docs/plan/<other>/, the merge of a branch ticket/<other>/
# brings it in, or its message names <other>. An <other> is any spec of all_specs.
elsewhere() {
  local m subject branch other
  git -C "$ROOT" log --diff-filter=D --format=%x01%H --name-only "$1" -- docs/plan/ \
    | awk -v spec="$2" -v specs=" ${all_specs[*]} " '/^\001/ { c = substr($0, 2); next }
        /^docs\/plan\/[^\/]+\// { split($0, p, "/"); if (p[3] != spec && index(specs, " " p[3] " ")) print c }'
  while read -r m subject; do
    branch="$(merged_branch "$subject")" other="${branch#ticket/}" other="${other%%/*}"
    [[ "$branch" == ticket/*/* && "$other" != "$2" && " ${all_specs[*]} " == *" $other "* ]] || continue
    git -C "$ROOT" rev-list "$m^1..$m"
  done < <(git -C "$ROOT" log --merges --format='%H %s' "$1")
  for other in "${all_specs[@]}"; do
    [[ "$other" == "$2" ]] || named_commits "$1" "$other"
  done
}

# left — the changes a closed spec covers, each mapped to its spec (NUC-design-is-revised §4).
declare -A left=()
closed=()   # the closed specs that leave a change out, each once
declare -A named=()
if ((${#changes[@]})); then
  first_parent="$(git -C "$ROOT" rev-list --first-parent HEAD)"
  # Every spec the history has held a spec.md for, closed or open.
  mapfile -t all_specs < <(git -C "$ROOT" log --format= --name-only HEAD -- 'docs/plan/*/spec.md' \
    | sed -n 's|^docs/plan/\([^/]*\)/spec\.md$|\1|p' | LC_ALL=C sort -u)
  while read -r closer spec; do
    # A spec closed before the line covers no change of the count.
    [[ "${range[0]}" == *..HEAD ]] \
      && git -C "$ROOT" merge-base --is-ancestor "$closer" "${range[0]%..HEAD}" && continue
    # The bound: the oldest commit on HEAD's first-parent line that holds the closer, the closer
    # itself or the merge that brought it in. A change after it is no change of the spec.
    bound="$(grep -Fx -f <(git -C "$ROOT" rev-list --ancestry-path "$closer..HEAD"; echo "$closer") \
      <<< "$first_parent" | tail -n1)"
    span="${range[0]%HEAD}$bound"   # the commits of the count up to the bound
    declare -A of_spec=()
    # A change that deletes a file of the spec.
    while read -r c; do of_spec[$c]=1; done \
      < <(git -C "$ROOT" log --diff-filter=D --format=%H "$span" -- "docs/plan/$spec/")
    # Each commit the merge of a ticket branch of the spec brings in.
    while read -r m subject; do
      [[ "$(merged_branch "$subject")" == "ticket/$spec/"* ]] || continue
      while read -r c; do of_spec[$c]=1; done < <(git -C "$ROOT" rev-list "$m^1..$m")
    done < <(git -C "$ROOT" log --merges --format='%H %s' "$span")
    # Each commit the closing merge brings in: the innermost merge whose range holds the closer,
    # unless it merges a feat/ branch. A merge of main after it holds the closer too.
    closing=""
    while read -r m; do
      git -C "$ROOT" merge-base --is-ancestor "$closer" "$m^1" || closing="$m"
    done < <(git -C "$ROOT" rev-list --merges --topo-order --ancestry-path "$closer..$bound")
    # Of its commits, the spec takes only those no other item gives to another spec, so that a
    # pull request that gathers a revision and another spec's tickets leaves the latter counted.
    if [[ -n "$closing" \
          && "$(merged_branch "$(git -C "$ROOT" log -1 --format=%s "$closing")")" != feat/* ]]; then
      declare -A other=()
      while read -r c; do other[$c]=1; done < <(elsewhere "$closing^1..$closing" "$spec")
      while read -r c; do [[ -n "${other[$c]-}" ]] || of_spec[$c]=1; done \
        < <(git -C "$ROOT" rev-list "$closing^1..$closing")
      unset other
    fi
    # A change whose message names a ticket of the spec or the spec.
    while read -r c; do of_spec[$c]=1; done < <(named_commits "$span" "$spec")
    n=0
    while read -r c; do
      [[ -n "${of_spec[$c]-}" && -z "${left[$c]-}" && -z "${fixup[$c]-}" ]] && { left[$c]="$spec"; n=$((n + 1)); }
    done < <(git -C "$ROOT" rev-list --no-merges "$span" -- . ':(exclude)docs')
    ((n)) && [[ -z "${named[$spec]-}" ]] && { named[$spec]=1; closed+=("$spec"); }
    unset of_spec
  done < <(git -C "$ROOT" log --diff-filter=D --format=%x01%H --name-only HEAD -- 'docs/plan/*/spec.md' \
    | awk '/^\001/ { c = substr($0, 2); next } /^docs\/plan\/[^\/]+\/spec\.md$/ { split($0, p, "/"); print c, p[3] }')
fi
counted=()
for c in "${changes[@]}"; do [[ -n "${left[$c]-}" || -n "${fixup[$c]-}" ]] || counted+=("$c"); done
count=${#counted[@]}

# The line on what was left out, where anything was.
left_line=""
if ((${#left[@]})); then
  specs="spec ${closed[0]}" whose="the spec's revision"
  if ((${#closed[@]} > 1)); then
    # Three names at most, so that a long history keeps the line short.
    shown=("${closed[@]:0:3}")
    specs="$(IFS=,; echo "${shown[*]}")"; specs="specs ${specs//,/, }" whose="each spec's revision"
    ((${#closed[@]} > 3)) && specs+=" and $((${#closed[@]} - 3)) more"
  fi
  n=${#left[@]}
  left_line="  $n change$( ((n == 1)) || echo s) of the closed $specs $( ((n == 1)) && echo is || echo are) left out: $whose surveyed $( ((n == 1)) && echo it || echo them) (NUC-design-is-revised §4)."
fi
# The fixups among the changes, which none of the lines above counts.
n=0
for c in "${changes[@]}"; do [[ -n "${fixup[$c]-}" ]] && n=$((n + 1)); done
if ((n == 1)); then
  left_line+="${left_line:+$'\n'}  1 fixup is left out: the rebuild of its branch folds it into the commit it names (NUC-design-is-revised §4)."
elif ((n)); then
  left_line+="${left_line:+$'\n'}  $n fixups are left out: the rebuild of their branch folds each into the commit it names (NUC-design-is-revised §4)."
fi

from="the first commit"
[[ "$date" == "none yet" ]] || from="$date"
if ((count < number)); then
  echo "Design revision sensor: $count of $number changes outside docs/ since $from — not yet due."
  [[ -n "$left_line" ]] && echo "$left_line"
  exit 0
fi
echo "Design revision sensor: $count changes outside docs/ since $from, due after $number — DUE: run the design-revision skill over the directories they touched, then move the line (NUC-design-is-revised §5)."
[[ -n "$left_line" ]] && echo "$left_line"
# One line per top-level entry and commit, so the number beside it counts changes, not files.
while read -r n entry; do
  [[ -e "$ROOT/${entry%/}" ]] && printf '  - %s (%s change%s)\n' "$entry" "$n" "$( ((n == 1)) || echo s)"
done < <(printf '%s\n' "${counted[@]}" \
  | git -C "$ROOT" log --no-walk=unsorted --stdin --name-only --format='%x01' -- . ':(exclude)docs' \
  | awk -F/ -v sep=$'\001' '$0 == sep { split("", seen); next } NF { e = (NF > 1 ? $1 "/" : $1); if (!(e in seen)) { seen[e]; print e } }' \
  | sort | uniq -c | sort -rn)
exit 0
