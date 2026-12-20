#!/usr/bin/env bash
#
# Self-test of scripts/sensor-review-binding.sh.
#
# Each case builds a throwaway git repository under a temporary directory with a main tagged
# 'base' and a feat/ branch at it, commits onto that branch linearly, runs the sensor against the
# base, and asserts the exit code and the line a reader would meet. The cases cover a branch
# without commits, commits bound only by a hand-off commit when none is there, the defaults, the
# synthetic merge of CI, and the hand-off commit: bound at the head, kept by a fold, the fixes
# before it and a commit after it listed, a moved base, a missing trailer, a hand-off commit that
# changes files, and the newest of several. Others cover a merge on the branch and main taken up
# by one, and a base that does not resolve. The cases after them commit ADRs and code together
# and apart: the text of an ADR with other paths is listed, its Status, Date, and Deciders lines
# and the index are not, inside a merged branch too. The last ones hold the template's correction
# of its own accepted ADRs with their lines of the budget, which is not listed, and what it is
# not: one with any other change, of a proposed ADR, or in a derived project.
#
# Verifies: NUC-checks-are-bash
# Inputs: scripts/sensor-review-binding.sh scripts/lib/
#
# Usage:
#     scripts/test-sensor-review-binding.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SENSOR="$ROOT/scripts/sensor-review-binding.sh"

# g <dir> <git args...> — git in the fixture with a fixed identity.
g() {
  fixture "$1"
  local dir="$1"
  shift
  git -C "${dir:?}" -c user.name=fixture -c user.email=fixture@example.invalid "$@"
}

# change <dir> <path> <message> — add one line to a file and commit it.
change() {
  fixture "$1"
  mkdir -p "$(dirname "$1/$2")"
  echo "change" >> "$1/$2"
  g "$1" add -A
  g "$1" commit -q -m "$3"
}

# repo <name> — a repository with one commit on main, tagged 'base', and the integration branch
# feat/x at it checked out, printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  change "$dir" README.md "initial"
  g "$dir" tag base
  g "$dir" switch -q -c feat/x
  echo "$dir"
}

# merge <dir> <branch> <message> — merge the branch into feat/x with --no-ff and the message.
merge() {
  g "$1" switch -q feat/x
  g "$1" merge -q --no-ff -m "$3" "$2"
}

# report <name> <dir> <exit code> <needle> <absent> [args...] — run the sensor in the repository
# with the arguments (default 'base'); it must exit with the code, and its output must contain
# the needle and, unless empty, not the absent.
report() {
  local name="$1" dir="$2" want="$3" needle="$4" absent="$5" out rc
  shift 5
  (($#)) || set -- base
  fixture "$dir"
  out="$(bash "$SENSOR" --root "$dir" "$@" 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* && ( -z "$absent" || "$out" != *"$absent"* ) ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# expect <exit code> <name> <dir> <needle> — the sensor against 'base' prints the needle.
expect() { report "$2" "$3" "$1" "$4" ""; }

# reject <name> <dir> <needle> — the sensor against 'base' does not print the needle.
reject() { report "$1" "$2" 0 "" "$3"; }

# handoff_commit <dir> <reviewed> [<tree>] [<base>] — the hand-off commit at the head: an empty
# commit whose trailers name the tree and the merge base with main of the reviewed commit, or the
# values given; '-' leaves a trailer out.
handoff_commit() {
  local dir="$1" reviewed="$2" tree="${3:-}" at="${4:-}" args=()
  [[ -n "$tree" ]] || tree="$(g "$dir" rev-parse "$reviewed^{tree}")"
  [[ -n "$at" ]] || at="$(g "$dir" merge-base "$reviewed" main)"
  [[ "$tree" == - ]] || args+=(--trailer "Reviewed-tree: $tree")
  [[ "$at" == - ]] || args+=(--trailer "Reviewed-base: $at")
  g "$dir" commit -q --allow-empty -m "docs(handoff): the hand-off" "${args[@]}"
}

# --- a branch without a hand-off -------------------------------------------------------------

d="$(repo empty)"
expect 0 "a branch without commits has nothing to read" "$d" \
  "no commit since $(g "$d" rev-parse --short base) — nothing to read."

d="$(repo linear)"
change "$d" src/a.py "first linear"
change "$d" src/b.py "second linear"
expect 0 "commits without a hand-off are bound only by one, and the option is named" "$d" \
  "2 commits since $(g "$d" rev-parse --short base), bound only by a hand-off commit with the trailers Reviewed-tree and Reviewed-base (AGENTS.md, section 5)."
reject "commits without a hand-off are no finding" "$d" "  - "
reject "commits without a hand-off leave nothing that reads as clean" "$d" "nothing to read"

d="$(repo one)"
change "$d" src/a.py "work"
expect 0 "one commit is counted as one" "$d" "1 commit since"
reject "a history without ADRs mixes nothing" "$d" "mixing ADR text"

out="$(bash "$SENSOR" --root "$d" --hand-off "$work/hand-off.md" base 2>&1)"; rc=$?
check "a description given with --hand-off is refused as an argument it does not read" test "$rc" -eq 2

# Without a head or base, the branch checked out is read from its merge base with main.
d="$(repo defaults)"
change "$d" src/a.py "work"
out="$(bash "$SENSOR" --root "$d" 2>&1)"
if [[ "$out" == *"1 commit since $(g "$d" rev-parse --short base)"* ]]; then
  passed=$((passed + 1))
else
  failed=$((failed + 1))
  echo "FAIL: without arguments, the branch checked out is read from its merge base with main" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
fi

# CI checks out a synthetic merge of the pull request into its base and passes the head.
d="$(repo pull-request)"
change "$d" src/a.py "work"
handoff_commit "$d" HEAD
pr_head="$(g "$d" rev-parse feat/x)"
g "$d" switch -q --detach base
g "$d" merge -q --no-ff -m "Merge $pr_head into base" "$pr_head"
report "the pull request's head is read, not the synthetic merge" "$d" 0 \
  "binds the review at the head" "Merge $pr_head" base "$pr_head"

# --- the hand-off commit ---------------------------------------------------------------------

d="$(repo git-head)"
change "$d" src/a.py "first"
change "$d" src/b.py "second"
handoff_commit "$d" HEAD
expect 0 "a hand-off commit at the head binds the review without a description" "$d" \
  "the hand-off commit $(g "$d" rev-parse --short HEAD) binds the review at the head"
reject "a hand-off commit that binds leaves no finding" "$d" "  - "

# A fold by topic keeps the tree and the base, and the hand-off commit at the head: the review
# still binds.
h="$(g "$d" rev-parse HEAD)"
g "$d" reset -q --soft base
g "$d" commit -q -m "feat: one topic"
g "$d" cherry-pick --allow-empty --keep-redundant-commits "$h" > /dev/null
expect 0 "a fold that keeps the tree and the base keeps the review" "$d" \
  "binds the review at the head"

d="$(repo git-fixes)"
change "$d" src/a.py "reviewed"
x="$(g "$d" rev-parse HEAD)"
change "$d" src/b.py "fix one"
change "$d" src/c.py "fix two"
handoff_commit "$d" "$x"
expect 0 "fixes between the review and the hand-off commit are listed" "$d" \
  "the review saw $(g "$d" rev-parse --short "$x"); these commits change the tree after it, unreviewed:"$'\n'"    $(g "$d" rev-parse --short HEAD~2) fix one"$'\n'"    $(g "$d" rev-parse --short HEAD~1) fix two"
reject "the hand-off commit itself is not listed as unreviewed" "$d" "docs(handoff): the hand-off"$'\n'

d="$(repo git-after)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD
change "$d" src/b.py "after the hand-off"
expect 0 "a commit after the hand-off commit is listed" "$d" \
  "these commits change the tree after it, unreviewed:"$'\n'"    $(g "$d" rev-parse --short HEAD) after the hand-off"
expect 0 "the unreviewed diff is summed up" "$d" "1 file changed"

d="$(repo git-rebased)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD
g "$d" switch -q main
change "$d" other.txt "main moves"
g "$d" switch -q feat/x
g "$d" rebase -q main
report "a rebase onto a newer main needs a review of the whole branch" "$d" 0 \
  "only a review of the whole branch binds" "" main

d="$(repo git-no-tree)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD -
expect 0 "a hand-off commit without its Reviewed-tree trailer names it" "$d" \
  "its 'Reviewed-tree:' trailer names no hash"
d="$(repo git-no-base)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD "" -
expect 0 "a hand-off commit without its Reviewed-base trailer names it" "$d" \
  "its 'Reviewed-base:' trailer names no hash"

d="$(repo git-not-empty)"
change "$d" src/a.py "reviewed"
change "$d" src/b.py "staged into the hand-off"
g "$d" reset -q --soft HEAD~1
g "$d" commit -q -m "docs(handoff): with a change" \
  --trailer "Reviewed-tree: $(g "$d" rev-parse 'HEAD^{tree}')" --trailer "Reviewed-base: $(g "$d" rev-parse base)"
expect 0 "a hand-off commit that changes files binds nothing" "$d" "a hand-off commit has an empty diff"

d="$(repo git-feat)"
change "$d" src/a.py "ticket one"
handoff_commit "$d" HEAD
change "$d" src/b.py "ticket two"
handoff_commit "$d" HEAD
expect 0 "on a feat/ branch the newest hand-off commit is read" "$d" \
  "the hand-off commit $(g "$d" rev-parse --short HEAD) binds the review at the head"

# A ticket's hand-off on a feat/ branch names the feat/ branch it was reviewed against, so it
# binds a pull request into that branch, and not the whole branch into main.
d="$(repo git-ticket)"
change "$d" docs/notes.md "the feat/ branch starts"
tip="$(g "$d" rev-parse HEAD)"
change "$d" src/a.py "ticket one"
handoff_commit "$d" HEAD "" "$tip"
expect 0 "a ticket's hand-off is no hand-off of the feat/ branch" "$d" \
  "with no hand-off commit of their own"
expect 0 "the ticket's hand-off passed over is named" "$d" \
  "the hand-off commit $(g "$d" rev-parse --short HEAD): the review saw the base ${tip:0:7}"
report "a ticket's hand-off binds its pull request into the feat/ branch" "$d" 0 \
  "binds the review at the head" "" "$tip"
handoff_commit "$d" HEAD
expect 0 "the feat/ branch's own hand-off binds it into main" "$d" \
  "the hand-off commit $(g "$d" rev-parse --short HEAD) binds the review at the head"

# A fold that changes the tree, or a trailer naming a tree the branch lacks, leaves no commit
# with the reviewed tree.
d="$(repo git-fold-changed)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD
h="$(g "$d" rev-parse HEAD)"
g "$d" reset -q --soft base
printf 'changed in the fold\n' > "$d/src/a.py"
g "$d" add -A
g "$d" commit -q -m "feat: one topic, changed"
g "$d" cherry-pick --allow-empty --keep-redundant-commits "$h" > /dev/null
expect 0 "a fold that changes the tree leaves the review unbound" "$d" \
  "no commit since the base has the reviewed tree"
d="$(repo git-foreign-tree)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD 0123456789abcdef0123456789abcdef01234567
expect 0 "a trailer naming a tree the branch lacks binds nothing" "$d" \
  "no commit since the base has the reviewed tree 0123456"

# A trailer value in backticks, as Markdown writes a hash, still names it.
d="$(repo git-backticks)"
change "$d" src/a.py "reviewed"
handoff_commit "$d" HEAD "\`$(g "$d" rev-parse 'HEAD^{tree}')\`"
expect 0 "a trailer value in backticks binds" "$d" "binds the review at the head"

# --- merges on the branch --------------------------------------------------------------------

d="$(repo merged)"
g "$d" switch -q -c topic
change "$d" src/a.py "merged work"
merge "$d" topic "Merge topic"
change "$d" src/b.py "straight onto the branch"
expect 0 "a merge on the branch is a finding" "$d" \
  "1 merge between the base and the head; a feat/ branch carries none (NUC-main-only-via-pr §5), and no review is read from its message:"$'\n'"    $(g "$d" rev-parse --short HEAD~1) Merge topic"
expect 0 "the commits a merge brought count with the others" "$d" "2 commits since"
expect 0 "the headline counts the merge finding" "$d" "bound only by a hand-off commit with the trailers Reviewed-tree and Reviewed-base (AGENTS.md, section 5); 1 finding below."
handoff_commit "$d" HEAD
expect 0 "a hand-off commit at the head leaves the merge listed" "$d" "Merge topic"
expect 0 "a hand-off commit at the head covers the merged commits too" "$d" \
  "which covers the 3 commits since $(g "$d" rev-parse --short base); 1 finding below."

# The feat/ branch takes up what main gained by a merge, instead of a rebase.
d="$(repo take-up)"
change "$d" src/a.py "work"
g "$d" switch -q main
change "$d" src/m.py "on main"
g "$d" switch -q feat/x
g "$d" merge -q --no-ff -m "Merge branch 'main' into feat/x" main
expect 0 "taking up main by a merge is listed" "$d" "Merge branch 'main' into feat/x"


# --- ADRs apart from their implementation ----------------------------------------------------

# adr_repo <name> — a repository whose base carries an accepted ADR and the ADR index, with the
# integration branch feat/x checked out, printed as its path.
adr_repo() {
  local dir="$work/$1"
  mkdir -p "$dir/docs/adr"
  git -C "${dir:?}" init -q -b main
  printf '# FIX-rule-one: One\n\n- **Status:** 🟡 proposed\n- **Date:** 2026-01-01\n- **Deciders:** maintainer\n- **Applies to:** everything\n\n## Decision\n\nOne.\n' \
    > "$dir/docs/adr/FIX-rule-one.md"
  echo "| 0001 | proposed |" > "$dir/docs/adr/README.md"
  g "$dir" add -A
  g "$dir" commit -q -m "initial"
  g "$dir" tag base
  g "$dir" switch -q -c feat/x
  echo "$dir"
}

# swap <file> <sed script> — edit the file in place through a temporary file.
swap() {
  sed "$2" "$1" > "$1.tmp" && mv "$1.tmp" "$1"
}

# commit_all <dir> <message> — commit everything the working tree changed.
commit_all() {
  g "$1" add -A
  g "$1" commit -q -m "$2"
}

d="$(adr_repo adr-mixed)"
echo "More." >> "$d/docs/adr/FIX-rule-one.md"
echo "code" > "$d/a.py"
commit_all "$d" "decide and implement"
expect 0 "a commit changing ADR text and code is listed" "$d" "1 commit mixing ADR text with other paths"
expect 0 "the mixed commit names its ADR and its other path" "$d" \
  "decide and implement: changes the text of docs/adr/FIX-rule-one.md together with a.py"

d="$(adr_repo adr-new)"
printf '# FIX-rule-two: Two\n' > "$d/docs/adr/FIX-rule-two.md"
echo "code" > "$d/a.py"
commit_all "$d" "propose and implement"
expect 0 "a new ADR in a commit with code is listed" "$d" "changes the text of docs/adr/FIX-rule-two.md"

d="$(adr_repo adr-apart)"
echo "More." >> "$d/docs/adr/FIX-rule-one.md"
echo "| 0001 | proposed, revised |" > "$d/docs/adr/README.md"
commit_all "$d" "revise the ADR"
echo "code" > "$d/a.py"
commit_all "$d" "implement"
reject "ADRs and their implementation in commits apart are not listed" "$d" "mixing ADR text"

d="$(adr_repo adr-flip)"
swap "$d/docs/adr/FIX-rule-one.md" 's/🟡 proposed/🟢 accepted/; s/2026-01-01/2026-02-01/'
echo "| 0001 | accepted |" > "$d/docs/adr/README.md"
echo "code" > "$d/a.py"
commit_all "$d" "implement and accept"
reject "the flip to accepted, its date, and the index row landing with the implementation are not listed" \
  "$d" "mixing ADR text"

d="$(adr_repo adr-applies)"
swap "$d/docs/adr/FIX-rule-one.md" 's/everything/src only/'
echo "code" > "$d/a.py"
commit_all "$d" "narrow and implement"
expect 0 "another header line changed with code is text" "$d" "narrow and implement: changes the text"

d="$(adr_repo adr-decider)"
swap "$d/docs/adr/FIX-rule-one.md" 's/maintainer/maintainer, project/'
echo "code" > "$d/a.py"
commit_all "$d" "accept as our own"
reject "a decider added with other paths is not listed" "$d" "mixing ADR text"

d="$(adr_repo adr-many)"
echo "More." >> "$d/docs/adr/FIX-rule-one.md"
for f in a b c d e; do echo "code" > "$d/$f.py"; done
commit_all "$d" "a wide change"
expect 0 "a mixed commit names three other paths and counts the rest" "$d" "c.py and 2 more"

d="$(adr_repo adr-merged)"
g "$d" switch -q -c topic
echo "More." >> "$d/docs/adr/FIX-rule-one.md"
echo "code" > "$d/a.py"
commit_all "$d" "mixed on the topic"
merge "$d" topic "$(printf 'Merge topic\n\n- Reviewed at: %s\n' "$(g "$d" rev-parse topic)")"
expect 0 "a mixed commit of a merged branch is listed" "$d" "mixed on the topic: changes the text"
reject "the merge itself is not listed as mixed" "$d" "Merge topic: changes"
handoff_commit "$d" HEAD
expect 0 "a hand-off commit at the head still lists the mixed commit" "$d" \
  "mixed on the topic: changes the text"
expect 0 "a hand-off commit at the head counts the mixed commits in its headline" "$d" \
  "which covers the 2 commits since $(g "$d" rev-parse --short base); 2 findings below."

# --- the template's correction of its own ADRs -----------------------------------------------

# The identifiers of the fixture's NUC- ADRs, assembled so that check-docs.sh reads no reference.
NUC_ONE="NUC""-rule-one" NUC_TWO="NUC""-rule-two"

# template_repo <name> — the repository of adr_repo as the template's: TEMPLATE-SETUP.md, two
# accepted NUC- ADRs, their lines of the budget, and a guide that cites the first.
template_repo() {
  local dir id
  dir="$(adr_repo "$1")"
  mkdir -p "$dir/scripts"
  echo "# Template setup" > "$dir/TEMPLATE-SETUP.md"
  for id in "$NUC_ONE" "$NUC_TWO"; do
    printf '# %s: A rule\n\n- **Status:** 🟢 accepted\n\n## Decision\n\n1. One.\n' "$id" > "$dir/docs/adr/$id.md"
  done
  printf '10 AGENTS.md\n20 docs/adr/%s.md\n30 docs/adr/%s.md\n' "$NUC_ONE" "$NUC_TWO" > "$dir/scripts/budget.txt"
  printf '# Guide\n\nAs %s §1 says, it is one.\n' "$NUC_ONE" > "$dir/GUIDE.md"
  commit_all "$dir" "the template"
  g "$dir" tag -f base > /dev/null
  echo "$dir"
}

# correct <dir> — correct the first NUC- ADR and its line of the budget, uncommitted.
correct() {
  swap "$1/docs/adr/$NUC_ONE.md" 's/^1\. One\./1. One and more./'
  swap "$1/scripts/budget.txt" "s|^20 |22 |"
}

d="$(template_repo correction)"
correct "$d"
commit_all "$d" "correct the rule"
reject "the template's correction of its ADR with its line of the budget is not listed" "$d" "mixing ADR text"

d="$(template_repo correction-cited)"
correct "$d"
swap "$d/GUIDE.md" "s/^As $NUC_ONE §1 says,/As $NUC_ONE §1 now says,/"
commit_all "$d" "correct the rule and the text that cites it"
expect 0 "the template's correction with the text that cites it is listed, for the human to read" "$d" \
  "together with GUIDE.md scripts/budget.txt"

d="$(template_repo correction-proposed)"
swap "$d/docs/adr/$NUC_ONE.md" 's/🟢 accepted/🟡 proposed/'
commit_all "$d" "the rule is only proposed"
g "$d" tag -f base > /dev/null
correct "$d"
commit_all "$d" "revise the proposal"
expect 0 "a revision of a proposed ADR with its line of the budget is listed" "$d" "together with scripts/budget.txt"
swap "$d/docs/adr/$NUC_ONE.md" 's/🟡 proposed/🟢 accepted/; s/^1\. One and more\./1. One./'
swap "$d/scripts/budget.txt" "s|^22 |20 |"
commit_all "$d" "revise and accept"
expect 0 "a flip to accepted that also changes the text is listed" "$d" "revise and accept: changes the text"

d="$(template_repo correction-budget)"
correct "$d"
swap "$d/scripts/budget.txt" "s|^30 |33 |"
commit_all "$d" "correct the rule and raise another"
expect 0 "a correction with the budget line of another ADR is listed" "$d" "together with scripts/budget.txt"

d="$(template_repo correction-new-adr)"
correct "$d"
printf '# Three\n' > "$d/docs/adr/$NUC_ONE-b.md"
commit_all "$d" "correct a rule and propose one"
expect 0 "a correction in a commit with a new ADR is listed" "$d" "together with scripts/budget.txt"

d="$(template_repo correction-delete)"
g "$d" rm -q "docs/adr/$NUC_ONE.md"
swap "$d/scripts/budget.txt" "/^20 /d"
commit_all "$d" "drop the rule"
expect 0 "the template dropping an ADR with its line of the budget is listed" "$d" "together with scripts/budget.txt"

d="$(template_repo correction-project)"
swap "$d/docs/adr/FIX-rule-one.md" 's/🟡 proposed/🟢 accepted/'
commit_all "$d" "accept the project's rule"
g "$d" tag -f base > /dev/null
correct "$d"
echo "More." >> "$d/docs/adr/FIX-rule-one.md"
commit_all "$d" "correct a rule and a project ADR"
expect 0 "a correction in a commit with a project ADR's text is listed" "$d" "together with scripts/budget.txt"

d="$(template_repo correction-derived)"
g "$d" rm -q TEMPLATE-SETUP.md
g "$d" commit -q -m "the setup is done"
g "$d" tag -f base > /dev/null
correct "$d"
commit_all "$d" "a project changes a rule of the base"
expect 0 "the same commit in a derived project is listed" "$d" "together with scripts/budget.txt"

d="$(repo bad-base)"
report "a base that does not resolve" "$d" 2 "does not resolve to a commit" "" no-such-ref

# --- summary ---------------------------------------------------------------------------------

summary "Review binding sensor self-test"
