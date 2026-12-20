#!/usr/bin/env bash
#
# Sensor: review binding (AGENTS.md, section 5 — review in a fresh context before handing off;
# section 3 — the ADRs reviewed apart from their implementation).
#
# Whether the review ran in a fresh context no script can tell; the session that wrote a change
# can write any line the reviewer could. What it can tell is what the review saw.
#
# The hand-off is a commit, so any host shows it and no description is read. It is the newest
# commit since the base whose message carries the trailers 'Reviewed-tree:' and 'Reviewed-base:',
# the tree and the merge base with the branch's target the last review saw, and it changes no
# file. Its Reviewed-base is the merge base of the head with the base given, so the hand-off of a
# ticket on a feat/ branch binds the pull request into that branch, not the branch into main. The
# review binds while the head keeps both, so a fold keeps it. Where the base moved, or no commit
# has the reviewed tree, only a review of the whole branch binds. Otherwise the commits after
# the newest one with the reviewed tree that change the tree are listed, before the hand-off
# commit or after it. A trailer without a hash, or a hand-off commit that changes files, binds
# nothing. Without a hand-off commit, as on a branch still at work, the sensor counts the commits
# and says that only one binds them.
#
# A merge between the base and the head is listed, since a feat/ branch carries none
# (NUC-main-only-via-pr §5); the commits it brought are counted with the others, and its message
# is not read. A synthetic merge of CI is no such merge: CI passes the pull request's head. It
# reports and never fails on what it finds; the human who decides the merge, or the reviewer of
# the pull request into main, reads it.
#
# The review of an ADR comes before its implementation, and the commits keep the two apart
# (NUC-decisions-are-proposed-then-accepted §3, §4). Every commit between the base and the head,
# those of the merged branches included, that changes the text of an ADR and a path outside
# docs/adr/ is listed too. Its Status, Date, and Deciders lines are not its text here: the flip to
# accepted, which moves the date, may land with the implementation, and the Deciders line is the
# human's record of who decided, not the decision. The index under docs/adr/ goes with its ADRs
# either way.
#
# The template repository's correction of its own ADRs with their lines of scripts/budget.txt is
# not listed: the tree holds TEMPLATE-SETUP.md, and each ADR whose text the commit changes is a
# NUC- ADR, accepted before the commit and after it. The other commits the rules except, such a
# correction together with the text that cites the ADR and a normalization, are listed like any
# other, and the human reads them as such.
#
# Pure bash + git. Usage:
#     scripts/sensor-review-binding.sh [--root <dir>] [base [head]]
# It reads the repository it lives in, as the checks do; --root names another, as its self-test
# does with each fixture.
# The head defaults to HEAD, the branch checked out. Without a base, the merge base of head with
# origin/main (else main) is used: the commits of the branch not yet on the remote's main. CI
# passes the pull request's base and head, never its synthetic merge commit. A base of zeros,
# which a push event reports for a new branch, counts as none.
# Exit code 0 always, except 2 on a base or head that does not resolve, an argument it does not
# read, or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/git.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/git.sh"
# shellcheck source-path=SCRIPTDIR source=lib/adr.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/adr.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/sensor-review-binding.sh [--root <dir>] [base [head]]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 2 "${ARGS[@]}"
resolve_change "Review binding sensor" "${ARGS[0]:-}" "${ARGS[1]:-HEAD}" || exit 0
base="$CHANGE_BASE" head="$CHANGE_HEAD"

findings=()

# adr_text <commit> — the ADR files whose text the commit changes, Status, Date, and Deciders
# lines aside.
adr_text() {
  git diff-tree -r --root --no-commit-id -p -U0 --no-color "$1" -- ":(glob)docs/adr/$ADR_GLOB" \
    | awk -v flip="^[-+]${ADR_ITEM_RE#^}(Status|Date|Deciders):[*][*]" '
    /^diff --git / { file = $NF; sub(/^b\//, "", file); next }
    /^(\+\+\+|---) / { next }
    /^[-+]/ && $0 !~ flip && !(file in seen) { seen[file]; print file }
  '
}

# is_correction <commit> <ADR file...> — whether the commit is the template's correction of these
# ADRs, accepted before it and after, with no other path than their lines of the budget.
is_correction() {
  local c="$1" ids="" f at
  shift
  git cat-file -e "$c:TEMPLATE-SETUP.md" 2>/dev/null || return 1
  for f in "$@"; do
    [[ "$f" == docs/adr/NUC-* ]] || return 1
    for at in "$c~1" "$c"; do
      [[ "$(adr_field_line <(git show "$at:$f" 2>/dev/null) Status)" == *🟢* ]] || return 1
    done
    adr_key_of "$f"
    ids+="${ids:+|}$ADR_ID"
  done
  git diff-tree -r --no-commit-id -p -U0 --no-color "$c" -- scripts/budget.txt \
    | awk -v theirs="^[-+][0-9]+ docs/adr/($ids)[.]md\$" '
      /^@@ / { hunk = 1; next }
      hunk && $0 !~ theirs { other = 1 }
      END { exit other }'
}

mixed=()
while IFS= read -r c; do
  mapfile -t texts < <(adr_text "$c")
  ((${#texts[@]})) || continue
  mapfile -t others < <(git diff-tree -r --root --no-commit-id --name-only "$c" -- . ':(exclude)docs/adr/')
  ((${#others[@]})) || continue
  [[ "${others[*]}" == scripts/budget.txt ]] && is_correction "$c" "${texts[@]}" && continue
  more=""
  ((${#others[@]} > 3)) && more=" and $((${#others[@]} - 3)) more"
  mixed+=("$(git log -1 --format='%h %s' "$c"): changes the text of ${texts[*]} together with ${others[*]:0:3}$more")
done < <(git rev-list --no-merges --reverse "$base..$head")

# report_mixed — list the commits that change ADR text together with other paths.
report_mixed() {
  ((${#mixed[@]})) || return 0
  echo "Review binding sensor: ${#mixed[@]} commit$( ((${#mixed[@]} == 1)) || echo s) mixing ADR text with other paths, which NUC-decisions-are-proposed-then-accepted §4 keeps in commits apart:"
  printf '  - %s\n' "${mixed[@]}"
}

mapfile -t merges < <(git rev-list --merges --reverse "$base..$head")
n="$(git rev-list --count --no-merges "$base..$head")"
commits="$n commit$( ((n == 1)) || echo s)"
since="$(git rev-parse --short "$base")"

if ((${#merges[@]})); then
  finding="${#merges[@]} merge$( ((${#merges[@]} == 1)) || echo s) between the base and the head; a feat/ branch carries none (NUC-main-only-via-pr §5), and no review is read from $( ((${#merges[@]} == 1)) && echo its || echo their) message$( ((${#merges[@]} == 1)) || echo s):"
  for m in "${merges[@]}"; do finding+=$'\n'"    $(git log -1 --format='%h %s' "$m")"; done
  findings+=("$finding")
fi

# below — what the headline says of the findings listed under it, the mixed commits as one, so
# that a reader of the headline alone, such as check-all.sh, learns that there are some.
below() {
  local k=$(( ${#findings[@]} + (${#mixed[@]} > 0) ))
  ((k)) && echo "; $k finding$( ((k == 1)) || echo s) below"
}

# report — print the findings and the mixed commits under the headline, and stop.
report() {
  local f
  for f in "${findings[@]}"; do printf '  - %s\n' "$f"; done
  report_mixed
  exit 0
}

# trailer <key> <commit> — the first value of the trailer <key> in the commit's message.
trailer() {
  git log -1 --format="%(trailers:key=$1,valueonly,separator=%x0A)" "$2" | sed -n '1{s/[[:space:]`]//g;p;}'
}

# The hand-off commit, and the newest one passed over, as find_handoff of scripts/lib/git.sh finds
# them: a ticket's hand-off on a feat/ branch is passed over, so the feat/ branch needs one of its
# own, and the one passed over is reported where none is found. A trailer without a hash makes its
# commit the hand-off, which then binds nothing.
merge="$(git merge-base "$head" "$base")"
read -r handoff other <<< "$(find_handoff "$base" "$head")"
[[ "$handoff" == - ]] && handoff=""
[[ "$other" == - ]] && other=""

# git_bind — hold the trailers of the hand-off commit against the head: the review binds while the
# head keeps the reviewed tree and base. Returns 0 where it binds, 2 with the commits the review
# did not see added as a finding, and 1 with a finding that it binds nothing.
git_bind() {
  local short tree at head_tree seen finding c
  local hex='^[0-9a-fA-F]{7,40}$'
  short="$(git rev-parse --short "$handoff")"
  tree="$(trailer Reviewed-tree "$handoff")" at="$(trailer Reviewed-base "$handoff")"
  for c in "Reviewed-tree:$tree" "Reviewed-base:$at"; do
    if [[ ! "${c#*:}" =~ $hex ]]; then
      findings+=("the hand-off commit $short: its '${c%%:*}:' trailer names no hash — the review is bound to nothing")
      return 1
    fi
  done
  tree="${tree,,}" at="${at,,}"
  if [[ "$(git rev-parse "$handoff^{tree}")" != "$(git rev-parse "$handoff~1^{tree}" 2> /dev/null)" ]]; then
    findings+=("the hand-off commit $short changes files; a hand-off commit has an empty diff — the review is bound to nothing")
    return 1
  fi
  head_tree="$(git rev-parse "$head^{tree}")"
  [[ "$head_tree" == "$tree"* ]] && return 0
  # The newest commit with the reviewed tree; what changed the tree after it is unreviewed.
  seen=""
  while IFS= read -r c; do
    [[ "$(git rev-parse "$c^{tree}")" == "$tree"* ]] && { seen="$c"; break; }
  done < <(git rev-list "$base..$head")
  if [[ -z "$seen" ]]; then
    findings+=("the hand-off commit $short: no commit since the base has the reviewed tree ${tree:0:7} — only a review of the whole branch binds")
    return 1
  fi
  finding="the hand-off commit $short: the review saw $(git rev-parse --short "$seen"); these commits change the tree after it, unreviewed:"
  while IFS= read -r c; do
    [[ "$(git rev-parse "$c^{tree}")" == "$(git rev-parse "$c~1^{tree}")" ]] && continue
    finding+=$'\n'"    $(git log -1 --format='%h %s' "$c")"
  done < <(git rev-list --reverse --no-merges "$seen..$head")
  while IFS= read -r c; do finding+=$'\n'"   $c"; done < <(git diff --stat "$seen" "$head")
  findings+=("$finding")
  return 2
}

if ((n == 0 && ${#merges[@]} == 0)); then
  echo "Review binding sensor: no commit since $since — nothing to read$(below)."
  report
fi

if [[ -z "$handoff" && -n "$other" ]]; then
  findings+=("the hand-off commit $(git rev-parse --short "$other"): the review saw the base $(trailer Reviewed-base "$other" | cut -c1-7), but the head stands on $(git rev-parse --short "$merge") — a rebase since the review, or a ticket's hand-off on a feat/ branch; only a review of the whole branch binds")
  echo "Review binding sensor: $commits since $since, with no hand-off commit of their own$(below)."
  report
fi

if [[ -z "$handoff" ]]; then
  echo "Review binding sensor: $commits since $since, bound only by a hand-off commit with the trailers Reviewed-tree and Reviewed-base (AGENTS.md, section 5)$(below)."
  report
fi

if git_bind; then
  echo "Review binding sensor: the hand-off commit $(git rev-parse --short "$handoff") binds the review at the head, $(git rev-parse --short "$head"), which covers the $commits since $since$(below)."
else
  echo "Review binding sensor: $commits since $since, bound only by the hand-off commit $(git rev-parse --short "$handoff")$(below)."
fi
report
