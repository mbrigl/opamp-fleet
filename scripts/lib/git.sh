# shellcheck shell=bash
# What the checks and sensors ask git the same way. Sourced by scripts/check-all.sh and by the
# sensors that compare a change with main.

# main_merge_base <head> — the merge base of head with origin/main, else with main, in the
# repository of the current directory; prints nothing and returns 1 when neither exists. The
# remote's main comes first: it is what a pull request merges into, and a local main may lag.
main_merge_base() {
  local candidate base
  for candidate in origin/main main; do
    git rev-parse -q --verify "$candidate^{commit}" >/dev/null || continue
    base="$(git merge-base "$candidate" "$1" 2>/dev/null)" && { echo "$base"; return 0; }
  done
  return 1
}

# resolve_change <name> <base> [head] — the change a sensor reads, from the base and head it was
# given. Sets CHANGE_HEAD to the head, or HEAD when none is given, and CHANGE_WORKTREE to 1 when
# none is given, for a change that ends in the working tree, else 0. Sets CHANGE_BASE to the base,
# or the merge base of the head with main when none is given; a base of zeros, which a push event
# reports for a new branch, counts as none. With no base and no main it prints that there is
# nothing to compare and returns 1, for the sensor to end as it ends; a base or head that does
# not resolve to a commit exits 2. <name> opens each message.
# shellcheck disable=SC2034 # CHANGE_* are the caller's
resolve_change() {
  local name="$1" ref
  CHANGE_BASE="${2:-}" CHANGE_HEAD="${3:-}" CHANGE_WORKTREE=0
  [[ -n "$CHANGE_HEAD" ]] || { CHANGE_HEAD=HEAD; CHANGE_WORKTREE=1; }
  [[ "$CHANGE_BASE" =~ ^0+$ ]] && CHANGE_BASE=""
  [[ -n "$CHANGE_BASE" ]] || CHANGE_BASE="$(main_merge_base "$CHANGE_HEAD")"
  if [[ -z "$CHANGE_BASE" ]]; then
    echo "$name: nothing to compare — no base given and no main to compare with."
    return 1
  fi
  for ref in "$CHANGE_BASE" "$CHANGE_HEAD"; do
    git rev-parse --verify -q "$ref^{commit}" >/dev/null \
      || { echo "$name: '$ref' does not resolve to a commit." >&2; exit 2; }
  done
}

# change_file <head> <path> — the file as the change has it: in the working tree when <head> is
# empty, else at the commit <head> names. Fails as cat or git show fails, for a file the change
# does not have.
change_file() { if [[ -z "$1" ]]; then cat -- "$2"; else git show "$1:$2"; fi; }

# find_handoff <base> <head> — the hand-off commit of the range (AGENTS.md, section 5) and the
# newest one passed over, '<hand-off> <passed over>', '-' for none. The hand-off is the newest
# commit of <base>..<head> with a 'Reviewed-tree:' or 'Reviewed-base:' trailer whose
# Reviewed-base is the merge base of the two, or is no hash. One with another base is passed
# over: a ticket's hand-off on a feat/ branch names the feat/ branch it was reviewed against.
find_handoff() {
  local merge c at other=-
  merge="$(git merge-base "$2" "$1")"
  while IFS= read -r c; do
    at="$(git log -1 --format='%(trailers:key=Reviewed-base,valueonly,separator=%x0A)' "$c" \
      | sed -n '1{s/[[:space:]`]//g;p;}')"
    [[ -n "$at$(git log -1 --format='%(trailers:key=Reviewed-tree,valueonly)' "$c")" ]] || continue
    if [[ "${at,,}" =~ ^[0-9a-f]{7,40}$ && "$merge" != "${at,,}"* ]]; then
      [[ "$other" != - ]] || other="$c"
      continue
    fi
    echo "$c $other"
    return 0
  done < <(git rev-list --no-merges "$1..$2")
  echo "- $other"
}

# merge_name <subject> — how a sensor names a merge by its subject: '#<n> <branch>' where the
# subject is GitHub's, 'Merge pull request #<n> from <owner>/<branch>', else the subject itself.
# Any host's merge commit counts; only GitHub's subject carries a number to read.
merge_name() {
  if [[ "$1" =~ ^Merge\ pull\ request\ \#([0-9]+)\ from\ [^/]+/(.+)$ ]]; then
    echo "#${BASH_REMATCH[1]} ${BASH_REMATCH[2]}"
  else
    echo "$1"
  fi
}
