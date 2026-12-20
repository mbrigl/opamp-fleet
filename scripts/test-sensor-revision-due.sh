#!/usr/bin/env bash
#
# Self-test of scripts/sensor-revision-due.sh. Verifies: NUC-design-is-revised
#
# Each case builds a throwaway git repository under a temporary directory with a
# docs/ARCHITECTURE.md carrying the 'Last design revision' line and commits on chosen dates,
# runs the sensor against it, and asserts the exit code and the line a reader would meet. The
# cases cover the count from the first commit and from the commit that set the date, a second
# revision on one day, what is not counted (a docs-only commit, a merge, a change of the number),
# the due message with its directories and their changes, the fixups and the changes a closed spec
# covers, which are left out, and the three ways the line fails to read.
#
# Verifies: NUC-checks-are-bash
# Inputs: scripts/sensor-revision-due.sh scripts/lib/
#
# Usage:
#     scripts/test-sensor-revision-due.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SENSOR="$ROOT/scripts/sensor-revision-due.sh"

# commit <dir> <date> <message> — stage everything and commit on the given date.
commit() {
  fixture "$1"
  git -C "${1:?}" add -A
  GIT_AUTHOR_DATE="$2T12:00:00" GIT_COMMITTER_DATE="$2T12:00:00" \
    git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q --allow-empty -m "$3"
}

# commit_at <dir> <date and time> <message> — stage everything and commit at the given moment.
commit_at() {
  fixture "$1"
  git -C "${1:?}" add -A
  GIT_AUTHOR_DATE="$2" GIT_COMMITTER_DATE="$2" \
    git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q --allow-empty -m "$3"
}

# overview <dir> <line> — write docs/ARCHITECTURE.md with the given revision line.
overview() {
  fixture "$1"
  mkdir -p "$1/docs"
  printf '# Architecture\n\n> %s\n' "$2" > "$1/docs/ARCHITECTURE.md"
}

# code <dir> <path> <date> — add one line to a file outside docs/ and commit it on the date.
code() {
  fixture "$1"
  mkdir -p "$(dirname "$1/$2")"
  echo "change" >> "$1/$2"
  commit "$1" "$3" "change $2"
}

# repo <name> [line] — a repository with the overview committed, printed as its path; the line
# defaults to no revision yet, due after 20 changes.
repo() {
  local dir="$work/$1" line="${2:-**Last design revision:** none yet, due after 20 changes.}"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  overview "$dir" "$line"
  commit "$dir" "2026-01-05" "overview"
  echo "$dir"
}

# expect <exit code> <name> <dir> <needle> — run the sensor; its output must contain the needle.
expect() {
  local want="$1" name="$2" dir="$3" needle="$4"
  local out rc
  fixture "$dir"
  out="$(bash "$SENSOR" --root "$dir" 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# --- cases -----------------------------------------------------------------------------------

d="$(repo none-yet)"
code "$d" src/a.py 2026-01-10
code "$d" src/b.py 2026-01-11
expect 0 "no revision yet counts from the first commit" "$d" "2 of 20 changes outside docs/ since the first commit — not yet due"

d="$(repo since-date)"
code "$d" src/a.py 2026-01-10
code "$d" src/b.py 2026-01-11
overview "$d" "**Last design revision:** 2026-02-01, due after 20 changes."
commit "$d" "2026-02-01" "revision"
code "$d" src/c.py 2026-03-01
expect 0 "only the changes after the date count" "$d" "1 of 20 changes outside docs/ since 2026-02-01"

d="$(repo docs-only)"
mkdir -p "$d/docs"; echo "x" > "$d/docs/GLOSSARY.md"
commit "$d" "2026-01-10" "a docs change"
expect 0 "a commit touching only docs/ is not a change" "$d" "0 of 20 changes"

d="$(repo merge-excluded)"
code "$d" src/a.py 2026-01-10
git -C "${d:?}" switch -q -c topic
code "$d" src/b.py 2026-01-11
git -C "${d:?}" switch -q main
GIT_AUTHOR_DATE="2026-01-12T12:00:00" GIT_COMMITTER_DATE="2026-01-12T12:00:00" \
  git -C "${d:?}" -c user.name=fixture -c user.email=fixture@example.invalid merge -q --no-ff -m "merge topic" topic
expect 0 "a merge commit is not a change" "$d" "2 of 20 changes"

d="$(repo due)"
code "$d" src/a.py 2026-01-10
code "$d" src/b.py 2026-01-11
code "$d" scripts/c.sh 2026-01-12
overview "$d" "**Last design revision:** none yet, due after 3 changes."
commit "$d" "2026-01-13" "lower the number"
expect 0 "the number reached marks the revision due" "$d" "3 changes outside docs/ since the first commit, due after 3 — DUE"
expect 0 "the due message cites the clause it reports on" "$d" "then move the line (NUC-design-is-revised §5)."
expect 0 "the due message lists the directories touched" "$d" "  - src/ (2 changes)"

# The count starts at the commit that set the date, not at a moment the clock derives from it:
# a change committed just after the revision, on the same day, counts whenever the sensor runs.
d="$(repo same-day)"
code "$d" src/a.py 2026-01-10
overview "$d" "**Last design revision:** 2026-02-01, due after 20 changes."
commit_at "$d" "2026-02-01T00:00:10" "revision"
mkdir -p "$d/src"; echo "x" >> "$d/src/b.py"
commit_at "$d" "2026-02-01T00:00:20" "change on the day of the revision"
expect 0 "a change on the day of the revision counts" "$d" "1 of 20 changes outside docs/ since 2026-02-01"

# A second revision on the day of the first writes its ordinal after the date, and the count
# starts again from it: the changes between the two were revised by the second.
d="$(repo second-of-a-day)"
overview "$d" "**Last design revision:** 2026-02-01, due after 20 changes."
commit_at "$d" "2026-02-01T09:00:00" "revision"
mkdir -p "$d/src"
for f in a b c; do
  echo "x" >> "$d/src/$f.py"
  commit_at "$d" "2026-02-01T10:00:00" "change $f"
done
overview "$d" "**Last design revision:** 2026-02-01 (2), due after 20 changes."
commit_at "$d" "2026-02-01T15:00:00" "second revision of the day"
echo "x" >> "$d/src/d.py"
commit_at "$d" "2026-02-01T16:00:00" "change d"
expect 0 "a second revision on one day starts the count again" "$d" "1 of 20 changes outside docs/ since 2026-02-01 (2) — not yet due"

d="$(repo number-only)"
overview "$d" "**Last design revision:** 2026-02-01, due after 20 changes."
commit "$d" "2026-02-01" "revision"
code "$d" src/a.py 2026-02-02
overview "$d" "**Last design revision:** 2026-02-01, due after 30 changes."
commit "$d" "2026-02-03" "raise the number"
code "$d" src/b.py 2026-02-04
expect 0 "a change of the number alone does not reset the count" "$d" "2 of 30 changes"

d="$(repo uncommitted)"
code "$d" src/a.py 2026-01-10
overview "$d" "**Last design revision:** 2099-01-01, due after 20 changes."
expect 0 "a date not yet committed counts nothing" "$d" "0 of 20 changes outside docs/ since 2099-01-01"

d="$(repo per-change)"
mkdir -p "$d/src"; echo x > "$d/src/a.py"; echo x > "$d/src/b.py"
commit "$d" "2026-01-10" "two files, one change"
mkdir -p "$d/old"; echo x > "$d/old/c.py"
commit "$d" "2026-01-11" "a directory"
git -C "${d:?}" rm -rq old
commit "$d" "2026-01-12" "the directory goes"
overview "$d" "**Last design revision:** none yet, due after 2 changes."
commit "$d" "2026-01-13" "lower the number"
expect 0 "a directory counts changes, not files" "$d" "  - src/ (1 change)"
out="$(bash "$SENSOR" --root "$d" 2>&1)"
if [[ "$out" != *"old/"* ]]; then passed=$((passed + 1)); else
  failed=$((failed + 1)); echo "FAIL: a path that no longer exists is listed" >&2; fi

d="$(repo line-missing)"
overview "$d" "Nothing about revisions here."
commit "$d" "2026-01-06" "drop the line"
expect 1 "no revision line" "$d" "has no '**Last design revision:**' line"
expect 1 "the missing line cites the clause that places it" "$d" "(NUC-design-is-revised §4)"

d="$(repo line-unreadable)"
overview "$d" "**Last design revision:** soon, due after some changes."
commit "$d" "2026-01-06" "garble the line"
expect 1 "a line that names no date and no number" "$d" "is unreadable"
expect 1 "the unreadable line cites the clause that shapes it" "$d" "changes.' (NUC-design-is-revised §4)"

d="$(repo number-zero)"
overview "$d" "**Last design revision:** none yet, due after 0 changes."
commit "$d" "2026-01-06" "zero"
expect 1 "a number of zero is unreadable" "$d" "is unreadable"

d="$(repo overview-missing)"
git -C "${d:?}" rm -q docs/ARCHITECTURE.md
commit "$d" "2026-01-06" "drop the overview"
expect 1 "no overview at all" "$d" "ARCHITECTURE.md not found"
expect 1 "the missing overview cites the clause that places the line" "$d" "lives there (NUC-design-is-revised §4)."

# --- the changes a closed spec covers --------------------------------------------------------

# change <dir> <date> <message> <path>... — append a line to each path, or remove it where the
# path starts with '-', and commit on the date with the message.
change() {
  local dir="$1" date="$2" message="$3" p
  fixture "$dir"
  shift 3
  for p in "$@"; do
    if [[ "$p" == -* ]]; then
      git -C "${dir:?}" rm -q "${p#-}"
    else
      mkdir -p "$(dirname "$dir/$p")"
      echo "change" >> "$dir/$p"
    fi
  done
  commit "$dir" "$date" "$message"
}

# merge <dir> <date> <branch> <message> — merge the branch into main without fast-forward.
merge() {
  fixture "$1"
  git -C "${1:?}" switch -q main
  GIT_AUTHOR_DATE="$2T12:00:00" GIT_COMMITTER_DATE="$2T12:00:00" \
    git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid merge -q --no-ff -m "$4" "$3"
}

# planned <name> — a repository with the plan s1, its spec and tickets 01 to 03, and the line
# dated 2026-02-01, due after 20 changes, committed after it; printed as its path.
planned() {
  local d
  d="$(repo "$1")"
  change "$d" 2026-01-20 "plan s1" docs/plan/s1/spec.md docs/plan/s1/01-a.md docs/plan/s1/02-b.md \
    docs/plan/s1/03-c.md
  overview "$d" "**Last design revision:** 2026-02-01, due after 20 changes."
  commit "$d" 2026-02-01 "revision"
  echo "$d"
}

d="$(planned closed)"
change "$d" 2026-02-02 "land a" src/a.py -docs/plan/s1/01-a.md
change "$d" 2026-02-03 "Lands ticket 02 of s1 (#7)." src/b.py
change "$d" 2026-02-04 "other" src/c.py
change "$d" 2026-02-05 "other" src/d.py
change "$d" 2026-02-06 "revise" src/e.py -docs/plan/s1/spec.md
expect 0 "the changes of a closed spec do not count" "$d" "2 of 20 changes outside docs/ since 2026-02-01 — not yet due"
expect 0 "the changes left out are named with their spec" "$d" "3 changes of the closed spec s1 are left out"

d="$(planned ticket-merge)"
git -C "${d:?}" switch -q -c ticket/s1/01-a
change "$d" 2026-02-02 "work" src/a.py
change "$d" 2026-02-03 "finish" src/b.py -docs/plan/s1/01-a.md
merge "$d" 2026-02-04 ticket/s1/01-a "Merge pull request #1 from o/ticket/s1/01-a"
change "$d" 2026-02-05 "other" src/c.py
change "$d" 2026-02-06 "revise" -docs/plan/s1/spec.md
expect 0 "every commit a ticket's merge brings in is the spec's" "$d" "1 of 20 changes outside docs/"

d="$(planned closing-merge)"
git -C "${d:?}" switch -q -c revise
change "$d" 2026-02-02 "survey" src/a.py
change "$d" 2026-02-03 "close" -docs/plan/s1/spec.md
merge "$d" 2026-02-04 revise "Merge pull request #2 from o/docs/revise"
change "$d" 2026-02-05 "other" src/c.py
expect 0 "every commit the closing merge brings in is the spec's" "$d" "1 of 20 changes outside docs/"

# A pull request that gathers the closure of s1 and a ticket of the open s2: the closing merge
# gives s1 none of the ticket's commits, which s2 takes once it closes (NUC-design-is-revised §4).
d="$(planned gathered)"
change "$d" 2026-02-01 "plan s2" docs/plan/s2/spec.md docs/plan/s2/01-x.md docs/plan/s2/02-y.md
git -C "${d:?}" switch -q -c ticket/s2/01-x
change "$d" 2026-02-02 "close" -docs/plan/s1/spec.md
change "$d" 2026-02-03 "work" src/a.py -docs/plan/s2/01-x.md
change "$d" 2026-02-04 "more, ticket 02 of s2" src/b.py
merge "$d" 2026-02-05 ticket/s2/01-x "Merge pull request #4 from o/ticket/s2/01-x"
expect 0 "a closing merge gives its spec no commit of another spec's ticket" "$d" "2 of 20 changes outside docs/"
change "$d" 2026-02-06 "close s2" -docs/plan/s2/spec.md
expect 0 "the other spec takes its commits once it closes" "$d" "0 of 20 changes outside docs/"
expect 0 "the commits are named for the spec that took them" "$d" "2 changes of the closed spec s2 are left out"

d="$(planned gathered-named)"
change "$d" 2026-02-01 "plan s2" docs/plan/s2/spec.md
git -C "${d:?}" switch -q -c revise
change "$d" 2026-02-02 "close" -docs/plan/s1/spec.md
change "$d" 2026-02-03 "ticket 01 of s2" src/a.py
change "$d" 2026-02-04 "survey" src/b.py
merge "$d" 2026-02-05 revise "Merge pull request #5 from o/docs/revise"
expect 0 "a closing merge gives its spec no commit whose message names another spec" "$d" "1 of 20 changes outside docs/"

d="$(planned feat-merge)"
git -C "${d:?}" switch -q -c feat/x
change "$d" 2026-02-02 "topic one, ticket 01 of s1" src/a.py -docs/plan/s1/01-a.md
change "$d" 2026-02-03 "topic two" src/b.py
change "$d" 2026-02-04 "close" -docs/plan/s1/spec.md
merge "$d" 2026-02-05 feat/x "Merge pull request #3 from o/feat/x"
expect 0 "a feat/ merge leaves out its spec's topics, not its range" "$d" "1 of 20 changes outside docs/"

d="$(planned named)"
change "$d" 2026-02-02 "ticket 03 of s1" src/a.py
change "$d" 2026-02-03 "tickets 01 and 02 of s1" src/b.py
change "$d" 2026-02-04 "Tickets 01, 02, and 03 of s1." src/c.py
change "$d" 2026-02-05 "the revision of spec s1" src/d.py
change "$d" 2026-02-06 "cites NUC-s1" src/e.py
change "$d" 2026-02-07 "ticket 03 of NUC-s1" src/f.py
change "$d" 2026-02-08 "spec s1x and tickets 01 of s1-two" src/g.py
change "$d" 2026-02-09 "close" -docs/plan/s1/spec.md
expect 0 "a message names a ticket or the spec as a word, not inside one" "$d" "3 of 20 changes outside docs/"

d="$(planned open)"
change "$d" 2026-02-02 "ticket 01 of s1" src/a.py -docs/plan/s1/01-a.md
expect 0 "the changes of a spec not closed count" "$d" "1 of 20 changes outside docs/"

d="$(planned after-close)"
change "$d" 2026-02-02 "ticket 01 of s1" src/a.py
change "$d" 2026-02-03 "close" -docs/plan/s1/spec.md
change "$d" 2026-02-04 "a fix to ticket 01 of s1" src/b.py
expect 0 "a change after the closing commit counts" "$d" "1 of 20 changes outside docs/"

d="$(repo before-line)"
change "$d" 2026-01-10 "plan s1" docs/plan/s1/spec.md docs/plan/s1/01-a.md
change "$d" 2026-01-11 "ticket 01 of s1" src/a.py -docs/plan/s1/01-a.md
change "$d" 2026-01-12 "close" -docs/plan/s1/spec.md
overview "$d" "**Last design revision:** 2026-02-01, due after 20 changes."
commit "$d" 2026-02-01 "revision"
change "$d" 2026-02-02 "other" src/b.py
expect 0 "a spec closed before the line leaves out nothing" "$d" "1 of 20 changes outside docs/ since 2026-02-01 — not yet due"
out="$(bash "$SENSOR" --root "$d" 2>&1)"
if [[ "$out" != *"left out"* ]]; then passed=$((passed + 1)); else
  failed=$((failed + 1)); echo "FAIL: a spec closed before the line is named as left out" >&2; fi

d="$(planned wrapped)"
change "$d" 2026-02-02 "$(printf 'land a\n\nLands ticket 01 of\ns1, wrapped.')" src/a.py
change "$d" 2026-02-03 "$(printf 'tickets\t01,02 of s1')" src/b.py
change "$d" 2026-02-04 "other" src/c.py
change "$d" 2026-02-05 "close" -docs/plan/s1/spec.md
expect 0 "a message names a ticket across a wrapped line, a tab, or a comma alone" "$d" "1 of 20 changes outside docs/"

# A merge of main into a ticket branch, as a host's update of the branch writes it, names the
# ticket branch as its target: what it brings in is main's, not the spec's.
d="$(planned update-branch)"
git -C "${d:?}" switch -q -c ticket/s1/01-a
change "$d" 2026-02-02 "work" src/a.py -docs/plan/s1/01-a.md
git -C "${d:?}" switch -q main
change "$d" 2026-02-03 "unrelated 1" src/u1.py
change "$d" 2026-02-04 "unrelated 2" src/u2.py
git -C "${d:?}" switch -q ticket/s1/01-a
GIT_AUTHOR_DATE="2026-02-05T12:00:00" GIT_COMMITTER_DATE="2026-02-05T12:00:00" \
  git -C "${d:?}" -c user.name=fixture -c user.email=fixture@example.invalid merge -q --no-ff \
  -m "Merge branch 'main' into ticket/s1/01-a" main
merge "$d" 2026-02-06 ticket/s1/01-a "Merge pull request #1 from o/ticket/s1/01-a"
change "$d" 2026-02-07 "close" -docs/plan/s1/spec.md
expect 0 "a merge of main into a ticket branch brings in no change of the spec" "$d" "2 of 20 changes outside docs/"

# On a branch that merged main after the closing merge, the closing merge is the one that brings
# the closer in, not the merge of main: a change on main after the closure counts.
d="$(planned back-merge)"
git -C "${d:?}" switch -q -c topic
change "$d" 2026-02-02 "on the branch" src/x.py
git -C "${d:?}" switch -q -c revise main
change "$d" 2026-02-03 "survey" src/a.py
change "$d" 2026-02-04 "close" -docs/plan/s1/spec.md
merge "$d" 2026-02-05 revise "Merge pull request #2 from o/revise"
change "$d" 2026-02-06 "after the closure" src/u.py
git -C "${d:?}" switch -q topic
GIT_AUTHOR_DATE="2026-02-07T12:00:00" GIT_COMMITTER_DATE="2026-02-07T12:00:00" \
  git -C "${d:?}" -c user.name=fixture -c user.email=fixture@example.invalid merge -q --no-ff \
  -m "Merge branch 'main' into topic" main
expect 0 "a merge of main after the closing merge brings in no change of the spec" "$d" "2 of 20 changes outside docs/"

d="$(planned two-specs)"
change "$d" 2026-02-02 "plan s2" docs/plan/s2/spec.md
change "$d" 2026-02-03 "ticket 01 of s1" src/a.py
change "$d" 2026-02-04 "ticket 01 of s2" src/b.py
change "$d" 2026-02-05 "close s1" -docs/plan/s1/spec.md
change "$d" 2026-02-06 "close s2" -docs/plan/s2/spec.md
expect 0 "the changes of two closed specs are named with both" "$d" "2 changes of the closed specs s2, s1 are left out: each spec's revision surveyed them"

d="$(planned many-specs)"
for s in s2 s3 s4; do change "$d" 2026-02-02 "plan $s" "docs/plan/$s/spec.md"; done
for s in s1 s2 s3 s4; do
  change "$d" 2026-02-03 "ticket 01 of $s" "src/$s.py"
  change "$d" 2026-02-04 "close $s" "-docs/plan/$s/spec.md"
done
expect 0 "the left-out line names three specs and the number of the rest" "$d" "4 changes of the closed specs s4, s3, s2 and 1 more are left out"

d="$(repo due-left-out)"
change "$d" 2026-01-10 "plan s1" docs/plan/s1/spec.md
overview "$d" "**Last design revision:** 2026-02-01, due after 2 changes."
commit "$d" 2026-02-01 "revision"
change "$d" 2026-02-02 "ticket 01 of s1" lib/a.py
change "$d" 2026-02-03 "other" src/a.py
change "$d" 2026-02-04 "other" src/b.py
change "$d" 2026-02-05 "close" -docs/plan/s1/spec.md
expect 0 "a due revision counts what no spec covers" "$d" "2 changes outside docs/ since 2026-02-01, due after 2 — DUE"
expect 0 "a due revision lists what no spec covers" "$d" "  - src/ (2 changes)"
out="$(bash "$SENSOR" --root "$d" 2>&1)"
if [[ "$out" != *"lib/"* ]]; then passed=$((passed + 1)); else
  failed=$((failed + 1)); echo "FAIL: a directory only a closed spec touched is listed" >&2; fi

# --- the fixups, which the rebuild of their branch folds away -----------------------------------

# lacks <name> <dir> <needle> — run the sensor; its output must not contain the needle.
lacks() {
  local out
  out="$(bash "$SENSOR" --root "$2" 2>&1)"
  if [[ "$out" != *"$3"* ]]; then passed=$((passed + 1)); return; fi
  failed=$((failed + 1))
  echo "FAIL: $1 (\"$3\" in the output)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

d="$(repo fixups)"
change "$d" 2026-01-10 "feat: one" src/a.py
change "$d" 2026-01-11 "feat: two" src/b.py
change "$d" 2026-01-12 "fixup! feat: one" src/a.py
change "$d" 2026-01-13 "squash! feat: two" src/b.py
change "$d" 2026-01-14 "amend! feat: one" src/a.py
expect 0 "a fixup, squash, or amend commit is no change" "$d" "2 of 20 changes outside docs/ since the first commit — not yet due"
expect 0 "the fixups left out are named with their number" "$d" "  3 fixups are left out: the rebuild of their branch folds each into the commit it names (NUC-design-is-revised §4)."

d="$(repo fixup-one)"
change "$d" 2026-01-10 "feat: one" src/a.py
change "$d" 2026-01-11 "fixup! feat: one" src/a.py
expect 0 "a single fixup left out is named in the singular" "$d" "  1 fixup is left out: the rebuild of its branch folds it into the commit it names"

d="$(repo fixup-lookalike)"
change "$d" 2026-01-10 "docs: fixup! in the middle" src/a.py
change "$d" 2026-01-11 "fixup: no bang" src/b.py
change "$d" 2026-01-12 "fixup!no space" src/c.py
change "$d" 2026-01-13 "Fixup! capital" src/d.py
change "$d" 2026-01-14 "  fixup! leading spaces" src/e.py
expect 0 "a subject that is no fixup's is a change" "$d" "5 of 20 changes outside docs/ since the first commit"
lacks "a history without fixups names none" "$d" "fixup"

d="$(repo fixup-docs)"
change "$d" 2026-01-10 "feat: one" src/a.py
change "$d" 2026-01-11 "fixup! docs: one" docs/x.md
expect 0 "a fixup that touches only docs/ is neither a change nor left out" "$d" "1 of 20 changes"
lacks "a fixup that touches only docs/ is not named as left out" "$d" "fixup"

d="$(repo fixup-due "**Last design revision:** none yet, due after 2 changes.")"
change "$d" 2026-01-10 "feat: one" a/x.py
change "$d" 2026-01-11 "feat: two" a/y.py
change "$d" 2026-01-12 "fixup! feat: one" b/x.py
change "$d" 2026-01-13 "amend! feat: two" b/y.py
expect 0 "a due revision counts no fixup" "$d" "2 changes outside docs/ since the first commit, due after 2 — DUE"
expect 0 "a due revision lists a directory with its changes, not its fixups" "$d" "  - a/ (2 changes)"
lacks "a due revision lists no directory only fixups touched" "$d" "  - b/"
expect 0 "a due revision names the fixups it left out" "$d" "  2 fixups are left out"

d="$(planned fixup-spec)"
change "$d" 2026-02-02 "ticket 01 of s1" lib/a.py
change "$d" 2026-02-03 "fixup! ticket 01 of s1" lib/a.py
change "$d" 2026-02-04 "other" src/a.py
change "$d" 2026-02-05 "close" -docs/plan/s1/spec.md
expect 0 "a fixup a closed spec covers is counted once, as a fixup" "$d" "1 of 20 changes outside docs/ since 2026-02-01"
expect 0 "the spec's line leaves the fixup to the fixups' line" "$d" "  1 change of the closed spec s1 is left out"
expect 0 "the fixups' line names the fixup the spec also covers" "$d" "  1 fixup is left out"
expect 0 "the fixups' line follows the spec's" "$d" "surveyed it (NUC-design-is-revised §4).
  1 fixup is left out"

# --- summary ---------------------------------------------------------------------------------

summary "Design revision sensor self-test"
