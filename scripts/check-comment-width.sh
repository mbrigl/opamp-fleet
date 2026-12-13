#!/usr/bin/env bash
#
# Comment width check (docs/CONVENTIONS.md, "A comment wraps at 100 columns"): each comment or doc
# line that a change adds to Rust or shell code fits 100 columns, as docs/prose-width of
# scripts/check-docs.sh holds Markdown prose, so a diff shows the sentence that changed.
#
# Lists, between a base and a head, each added line of a file '*.rs', '*.sh' or under '.githooks/'
# that is a comment line and is wider than 100 columns, and fails on one. A comment line starts,
# after its indent, with '//' in a Rust file and with '#' in a shell file; a comment after code on
# the same line is not read. Characters are counted, not bytes, so an em dash is one column. A
# line that cannot break passes: one whose text after the comment marker holds no space outside a
# link's text, such as a link or a path that stands on a line of its own. So do the two shell
# comments a tool reads as one line: the '# Inputs:' line of a self-test, of which
# scripts/check-all.sh reads the first line alone, and a '# shellcheck' directive. Only what the
# change adds is read, so the wide comments that stood before it pass:
#   - a line that a rename or a move carries over, its text unchanged but for the spaces around
#     it, is not added; a move is read as the timed waits sensor reads one, by a line the diff
#     removes elsewhere, one for each;
#   - a line the change edits in place, in a hunk that replaces as many lines as it adds, passes
#     where the line it replaces was already wider than 100 columns and it grows no wider, so
#     that a map that renames an identifier across the tree to one no longer asks no wrap; any
#     other line the change edits has to fit.
# It is a heuristic: a line of a here-document in a shell file that starts with '#' reads as a
# comment.
#
# Pure bash + git + awk. Usage:
#     scripts/check-comment-width.sh [--root <dir>] [base [head]]
#     scripts/check-comment-width.sh [--root <dir>] --worktree [base]
# It reads the repository it lives in, as the checks do; --root names another, as its self-test
# does with each fixture.
# Without a base, the merge base of head with origin/main (else main) is used; CI passes the
# pull request's base. A base of zeros, which a push event reports for a new branch, counts as
# none. With --worktree the change ends in the working tree, not at a head, and the base defaults
# to the merge base of HEAD: the pre-commit hook passes HEAD as the base, and reads so what a
# commit is about to add, as scripts/check-docs.sh reads the working tree. With nothing to
# compare — on main without a remote, or base and head the same — it says so. Exit code 0, 1 on a
# comment line it lists, and 2 on a base or head that does not resolve, an argument it does not
# read, or a root that is no directory.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/bash.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/bash.sh"

# shellcheck source-path=SCRIPTDIR source=lib/git.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/git.sh"

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-comment-width.sh [--root <dir>] [--worktree] [base [head]]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
set -- "${ARGS[@]}"
worktree=0
if [[ "${1:-}" == --worktree ]]; then
  worktree=1
  shift
fi
rest_args "${BASH_SOURCE[0]}" "$usage" $((2 - worktree)) "$@"

resolve_change "Comment width check" "${1:-}" "${2:-HEAD}" || exit 0
base="$CHANGE_BASE" head="$CHANGE_HEAD"
# The diff runs to the head, or to the working tree when no head is passed.
to=("$head")
if ((worktree)); then
  to=()
elif [[ "$(git rev-parse "$base^{commit}")" == "$(git rev-parse "$head^{commit}")" ]]; then
  echo "Comment width check: nothing to compare — base and head are the same commit."
  exit 0
fi

# One diff that pairs a renamed file with its old path, read twice: first for the lines it
# removes, then for the comment lines it adds, each printed as 'path:line: <n> columns'.
diffs="$(mktemp)"
trap 'rm -f "$diffs"' EXIT
git -c core.quotePath=false diff -M -U0 --no-color "$base" "${to[@]}" \
  -- '*.rs' '*.sh' '.githooks/*' > "$diffs"
wide=()
while IFS= read -r hit; do
  wide+=("$hit")
done < <(LC_ALL=C awk '
  function bare(t) { sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t); return t }
  function width(t,   rest) { rest = t; return length(t) - gsub(/[\200-\277]/, "", rest) }
  # count <range> — the lines of a range of a hunk header, <start>,<count> or <start> alone.
  function count(range) { return (range ~ /,/) ? substr(range, index(range, ",") + 1) + 0 : 1 }
  FNR == 1 { input++ }
  /^@@/    { hunk = 1 }
  /^diff / { hunk = 0 }
  input == 1 { if (hunk && /^-/) removed[bare(substr($0, 2))]++; next }
  !hunk && /^\+\+\+ / { file = substr($0, 7); sub(/\t$/, "", file); next }
  /^@@/ {
    match($0, /\+[0-9]+/); line = substr($0, RSTART + 1, RLENGTH - 1) + 0
    split($0, ranges, " "); same = count(ranges[2]) == count(ranges[3]); minus = plus = 0
    next
  }
  hunk && /^-/ { was[++minus] = width(substr($0, 2)); next }
  hunk && /^\+/ {
    text = substr($0, 2); at = line++; plus++
    body = bare(text)
    if (file ~ /\.rs$/) { if (!sub(/^\/\/[\/!]?/, "", body)) next }
    else if (body ~ /^# (Inputs:|shellcheck )/ || !sub(/^#+/, "", body)) next
    columns = width(text)
    if (columns <= 100) next
    # A line that a hunk of as many lines as it replaces puts in the place of one already wider
    # than 100 columns, and no wider than it, was wide before: an identifier a map renames in
    # place to one no longer asks no wrap.
    if (same && was[plus] > 100 && columns <= was[plus]) next
    # A link is one word, whatever its text holds; a line without a space outside its links
    # cannot break.
    sub(/^[ \t]+/, "", body)
    while (match(body, /\[[^]]*\]\(/)) {
      link = substr(body, RSTART, RLENGTH); gsub(/[ \t]/, "_", link)
      body = substr(body, 1, RSTART - 1) "@" substr(link, 2) substr(body, RSTART + RLENGTH)
    }
    if (body !~ /[ \t]/) next
    moved = bare(text)
    if (removed[moved] > 0) { removed[moved]--; next }
    printf "%s:%d: %d columns\n", file, at, columns
  }
' "$diffs" "$diffs")

short_base="$(git rev-parse --short "$base")"
short_head="$(git rev-parse --short "$head")"
((worktree)) && short_head="working tree"
if ((${#wide[@]} == 0)); then
  echo "Comment width check passed ($short_base..$short_head): no comment line added over 100 columns."
  exit 0
fi
echo "Comment width check FAILED ($short_base..$short_head): ${#wide[@]} comment line(s) added over 100 columns — wrap each at 100; a link or a path that does not fit stands on a line of its own (docs/CONVENTIONS.md, \"A comment wraps at 100 columns\"):" >&2
printf '  - %s\n' "${wide[@]}" >&2
exit 1
