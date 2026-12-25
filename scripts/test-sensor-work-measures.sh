#!/usr/bin/env bash
#
# Self-test of scripts/sensor-work-measures.sh.
#
# Each case builds a fixture repository whose main holds merges, made at fixed dates, and runs the
# sensor on it, with no gh on the PATH. The cases assert the time from a branch's first commit to
# its merge, the rounds of review from the Measures line of its hand-off commit, the rounds unknown
# without one, the repeats among the rounds and a repeats field that is no figure, a merge whose
# subject is not GitHub's, listed by its subject, the cap of ten merges read, the option --red it
# no longer reads, the tokens beside them and a tokens field that is no figure, the count of merges
# without tokens, and the exit codes.
#
# Verifies: NUC-checks-are-bash NUC-host-is-an-adapter
# Inputs: scripts/sensor-work-measures.sh scripts/lib/
#
# Usage:
#     scripts/test-sensor-work-measures.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SENSOR="$ROOT/scripts/sensor-work-measures.sh"

# No gh on the PATH: the sensor reads git only (NUC-host-is-an-adapter §1).
PATH="$(path_without gh)"
check "the PATH of the test finds no gh" bash -c '! command -v gh'

# at <date> <dir> <git args...> — git in the fixture with an identity, its commit made at the date.
at() {
  local when="$1" dir="$2"; shift 2
  fixture "$dir"
  GIT_AUTHOR_DATE="$when" GIT_COMMITTER_DATE="$when" \
    git -C "$dir" -c user.name=t -c user.email=t@example.invalid "$@"
}

# repo <name> — a fixture with one commit on main, printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "$dir" init -q -b main
  echo base > "$dir/base.txt"
  at "2026-11-01T08:00:00Z" "$dir" add -A
  at "2026-11-01T08:00:00Z" "$dir" commit -q -m base
  echo "$dir"
}

# merged <dir> <n> <branch> <first commit date> <merge date> [hand-off] [subject] — a branch of two
# commits, the first at its date, merged into main as GitHub merges pull request <n>, or by the
# subject given. A hand-off text makes the second commit the branch's hand-off commit, reviewed
# against main.
merged() {
  local dir="$1" n="$2" branch="$3" first="$4" merge="$5" handoff="${6:-}"
  local subject="${7:-Merge pull request #$n from owner/$branch}"
  fixture "$dir"
  git -C "$dir" switch -q -c "$branch" main
  echo "$n a" > "$dir/$n.txt"
  at "$first" "$dir" add -A
  at "$first" "$dir" commit -q -m "work $n"
  echo "$n b" >> "$dir/$n.txt"
  if [[ -n "$handoff" ]]; then
    at "$merge" "$dir" commit -q -am "docs(handoff): $n" -m "$handoff" \
      --trailer "Reviewed-tree: abc1234" --trailer "Reviewed-base: $(git -C "$dir" merge-base HEAD main)"
  else
    at "$merge" "$dir" commit -q -am "fix $n"
  fi
  git -C "$dir" switch -q main
  at "$merge" "$dir" merge -q --no-ff -m "$subject" "$branch"
}

# expect <name> <dir> <rc> <needle> [args...] — run the sensor; it must exit <rc> and its output
# hold the needle as a whole line.
expect() {
  local name="$1" dir="$2" want="$3" needle="$4" out rc
  shift 4
  out="$(bash "$SENSOR" --root "$dir" "$@" 2>&1)"; rc=$?
  if [[ "$rc" == "$want" ]] && grep -qxF -- "$needle" <<< "$out"; then
    passed=$((passed + 1))
  else
    failed=$((failed + 1))
    echo "FAIL: $name (expected exit $want and the line '$needle', got exit $rc)" >&2
    while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
  fi
}

# A claimed ticket, reviewed twice, merged: 26 hours from its first commit to its merge, and the
# two rounds of the Measures line of its hand-off commit.
d="$(repo ticket)"
merged "$d" 5 ticket/spec/01-one "2026-11-02T08:00:00Z" "2026-11-03T10:00:00Z" \
  "$(printf '## Proof\n\n- Measures: tokens 1200 | checks 24 s | review rounds 2\n\n## Review\n\n- Reviewed at: abc')"
expect "a ticket reviewed twice: its time and its rounds" "$d" 0 \
  "  - #5 ticket/spec/01-one: 26 h from its first commit to its merge, 2 rounds of review, tokens unknown"
expect "the headline counts the merges read" "$d" 0 \
  "Work measures sensor: 1 merge on main, the newest 1 read; 1 of them carries no tokens."

# The rounds come from the Measures line alone: Reviewed at: lines, one that moved after a second
# round or one left empty, count none, and a '-' in the line is unknown too.
merged "$d" 6 fix/two "2026-11-04T08:00:00Z" "2026-11-04T08:30:00Z" \
  "$(printf '## Review\n\n- Reviewed at: aaa\n- Reviewed at:')"
merged "$d" 7 docs/three "2026-11-05T08:00:00Z" "2026-11-07T09:00:00Z" \
  '- Measures: tokens - | checks - | review rounds -'
expect "Reviewed at: lines without a Measures line leave the rounds unknown" "$d" 0 \
  "  - #6 fix/two: 0 h from its first commit to its merge, rounds of review unknown, tokens unknown"
expect "a Measures line whose rounds are - leaves them unknown" "$d" 0 \
  "  - #7 docs/three: 49 h from its first commit to its merge, rounds of review unknown, tokens unknown"

# A merge without a hand-off commit keeps its time from git, and its rounds are unknown.
merged "$d" 8 fix/four "2026-11-08T08:00:00Z" "2026-11-08T12:00:00Z"
expect "a merge without a hand-off commit: its hours from git, its rounds unknown" "$d" 0 \
  "  - #8 fix/four: 4 h from its first commit to its merge, rounds of review unknown, tokens unknown"

# The Measures line in the template's form, without tokens, reads its rounds alike.
merged "$d" 9 docs/five "2026-11-09T08:00:00Z" "2026-11-09T10:00:00Z" \
  '- Measures: checks 31 s | review rounds 3'
expect "a Measures line without tokens reads its rounds" "$d" 0 \
  "  - #9 docs/five: 2 h from its first commit to its merge, 3 rounds of review, tokens unknown"

# A hand-off commit of another base, such as a ticket's on a feat/ branch, is passed over: the
# rounds are unknown.
git -C "$d" switch -q -c ticket/spec/03-three main
echo "11 a" > "$d/11.txt"
at "2026-11-11T08:00:00Z" "$d" add -A
at "2026-11-11T08:00:00Z" "$d" commit -q -m "work 11"
at "2026-11-11T09:00:00Z" "$d" commit -q --allow-empty -m "docs(handoff): three" \
  -m "- Measures: checks 20 s | review rounds 5" --trailer "Reviewed-tree: abc1234" \
  --trailer "Reviewed-base: $(git -C "$d" rev-parse HEAD)"
git -C "$d" switch -q main
at "2026-11-11T09:00:00Z" "$d" merge -q --no-ff -m "Merge pull request #11 from owner/ticket/spec/03-three" ticket/spec/03-three
expect "a hand-off commit of another base is passed over" "$d" 0 \
  "  - #11 ticket/spec/03-three: 1 h from its first commit to its merge, rounds of review unknown, tokens unknown"

# A merge whose subject is not GitHub's, as another host or a local merge writes it, is listed by
# its subject, with its time and the rounds of its hand-off commit.
merged "$d" 12 feature "2026-11-12T08:00:00Z" "2026-11-12T11:00:00Z" \
  '- Measures: checks 20 s | review rounds 1' "Merge branch 'feature' into 'main'"
expect "a merge with another subject is listed by its subject" "$d" 0 \
  "  - Merge branch 'feature' into 'main': 3 h from its first commit to its merge, 1 round of review, tokens unknown"
expect "the headline counts every merge on main" "$d" 0 \
  "Work measures sensor: 7 merges on main, the newest 7 read; 7 of them carry no tokens."

# Only the ten newest merges are read; the eleventh, the oldest, is counted and not listed.
d3="$(repo many)"
for n in 1 2 3 4 5 6 7 8 9 10 11; do
  day="$(printf '2026-11-%02d' "$n")"
  merged "$d3" "$n" "fix/m$n" "${day}T08:00:00Z" "${day}T09:00:00Z"
done
expect "eleven merges: the newest ten are read" "$d3" 0 \
  "Work measures sensor: 11 merges on main, the newest 10 read; 10 of them carry no tokens."
out="$(bash "$SENSOR" --root "$d3" 2>&1)"
check "the oldest of eleven merges is not listed" \
  test "$(grep -c '^  - #' <<< "$out")" = 10 -a -z "$(grep -F '#1 fix/m1:' <<< "$out")"

# A branch that gathers others writes the sum of their rounds, which reads as one figure; a line
# that lists several figures reads as none, never as its first.
d4="$(repo gathered)"
merged "$d4" 1 feat/sum "2026-11-01T08:00:00Z" "2026-11-01T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 6'
merged "$d4" 2 feat/list "2026-11-02T08:00:00Z" "2026-11-02T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 2 (ticket 01), 4 (tickets 02 to 06)'
expect "a gathered line reads its sum" "$d4" 0 \
  "  - #1 feat/sum: 1 h from its first commit to its merge, 6 rounds of review, tokens unknown"
expect "a line of several figures is not read as its first" "$d4" 0 \
  "  - #2 feat/list: 1 h from its first commit to its merge, rounds of review unknown, tokens unknown"

# A line that names its repeats, the rounds after the first on a change, reads them beside the
# rounds; a line without them reads as before, and repeats without rounds read as unknown.
d5="$(repo repeats)"
merged "$d5" 1 feat/tickets "2026-11-01T08:00:00Z" "2026-11-01T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 6 | repeats 2'
merged "$d5" 2 feat/clean "2026-11-02T08:00:00Z" "2026-11-02T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 4 | repeats 0'
merged "$d5" 3 feat/alone "2026-11-03T08:00:00Z" "2026-11-03T09:00:00Z" \
  '- Measures: checks 36 s | review rounds - | repeats 3'
expect "a line with repeats reads them beside its rounds" "$d5" 0 \
  "  - #1 feat/tickets: 1 h from its first commit to its merge, 6 rounds of review, 2 of them repeats, tokens unknown"
expect "a line with no repeat says so" "$d5" 0 \
  "  - #2 feat/clean: 1 h from its first commit to its merge, 4 rounds of review, 0 of them repeats, tokens unknown"
expect "repeats without rounds leave the rounds unknown" "$d5" 0 \
  "  - #3 feat/alone: 1 h from its first commit to its merge, rounds of review unknown, tokens unknown"

# No round of review is a known figure, and so is no repeat of it.
merged "$d5" 4 chore/none "2026-11-04T08:00:00Z" "2026-11-04T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 0 | repeats 0'
merged "$d5" 5 chore/bare "2026-11-05T08:00:00Z" "2026-11-05T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 0'
expect "0 rounds and 0 repeats read as such" "$d5" 0 \
  "  - #4 chore/none: 1 h from its first commit to its merge, 0 rounds of review, 0 of them repeats, tokens unknown"
expect "0 rounds without repeats read as 0" "$d5" 0 \
  "  - #5 chore/bare: 1 h from its first commit to its merge, 0 rounds of review, tokens unknown"

# A repeats field is its name and one figure: text after the figure, a second field, or as
# many repeats as rounds or more read as unknown, never as a line without repeats. A word before
# the name is no repeats field.
d6="$(repo repeats-unread)"
n=0
for line in 'review rounds 6 | repeats 2 of them' 'review rounds 6 | repeats 2 (ticket 03)' \
  'review rounds 6 | repeats 1 | repeats 2' 'review rounds 2 | repeats 5' 'review rounds 2 | repeats 2'; do
  n=$((n + 1))
  merged "$d6" "$n" "feat/u$n" "2026-11-0${n}T08:00:00Z" "2026-11-0${n}T09:00:00Z" "- Measures: checks 36 s | $line"
  expect "the line '$line' reads its repeats as unknown" "$d6" 0 \
    "  - #$n feat/u$n: 1 h from its first commit to its merge, ${line:14:1} rounds of review, repeats unknown, tokens unknown"
done
merged "$d6" 6 feat/u6 "2026-11-06T08:00:00Z" "2026-11-06T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 6 | no repeats 0'
expect "a field with a word before its name is no repeats field" "$d6" 0 \
  "  - #6 feat/u6: 1 h from its first commit to its merge, 6 rounds of review, tokens unknown"
merged "$d6" 7 feat/u7 "2026-11-07T08:00:00Z" "2026-11-07T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 6, summed | repeats 2'
expect "a rounds field with text after its figure leaves the rounds unknown" "$d6" 0 \
  "  - #7 feat/u7: 1 h from its first commit to its merge, rounds of review unknown, tokens unknown"

# The tokens field is 'tokens <fresh> + <cache reads> cached' and nothing else
# (review/after-review.md). The headline counts the merges read whose line carries no such field, so
# a gap shows on every run.
d8="$(repo tokens)"
merged "$d8" 1 feat/t1 "2026-11-01T08:00:00Z" "2026-11-01T09:00:00Z" \
  '- Measures: checks 36 s | review rounds 2 | repeats 1 | tokens 378726 + 10774136 cached'
expect "a line with tokens reads them beside its rounds" "$d8" 0 \
  "  - #1 feat/t1: 1 h from its first commit to its merge, 2 rounds of review, 1 of them repeats, tokens 378726 + 10774136 cached"
expect "a merge with tokens is no gap" "$d8" 0 \
  "Work measures sensor: 1 merge on main, the newest 1 read."
n=1
for line in 'tokens -' 'tokens 1200' 'tokens 12 + 3' 'tokens 12 + 3 cached, estimated' 'no tokens 12 + 3 cached' \
  'tokens 1 + 2 cached | tokens 3 + 4 cached'; do
  n=$((n + 1))
  merged "$d8" "$n" "feat/t$n" "2026-11-0${n}T08:00:00Z" "2026-11-0${n}T09:00:00Z" \
    "- Measures: checks 36 s | review rounds 1 | $line"
  expect "the field '$line' leaves the tokens unknown" "$d8" 0 \
    "  - #$n feat/t$n: 1 h from its first commit to its merge, 1 round of review, tokens unknown"
done
expect "the headline counts each merge without tokens" "$d8" 0 \
  "Work measures sensor: 7 merges on main, the newest 7 read; 6 of them carry no tokens."

# Nothing merged, no repository, and an unknown argument.
d2="$(repo empty)"
expect "no merge on main says so" "$d2" 0 \
  "Work measures sensor: no merge on main — nothing to report."
expect "a root that does not exist exits 2" "$work/none" 2 \
  "sensor-work-measures.sh: '$work/none' is not a directory — usage: scripts/sensor-work-measures.sh [--root <dir>]"
mkdir -p "$work/plain"
expect "a root that is no git repository exits 2" "$work/plain" 2 \
  "work measures sensor: '$work/plain' is no git repository."
out="$(bash "$SENSOR" --root 2>&1)"; rc=$?
check "--root without a directory exits 2 and reads no repository" \
  test "$rc" = 2 -a "$out" = "sensor-work-measures.sh: '--root' needs a directory — usage: scripts/sensor-work-measures.sh [--root <dir>]"
expect "an unknown argument exits 2" "$d" 2 \
  "sensor-work-measures.sh: unknown argument '--verbose' — usage: scripts/sensor-work-measures.sh [--root <dir>]" \
  --verbose

# --red left for scripts/sensor-red-commits.sh.
expect "--red is an unknown argument" "$d" 2 \
  "sensor-work-measures.sh: unknown argument '--red' — usage: scripts/sensor-work-measures.sh [--root <dir>]" \
  --red

summary "Work measures sensor self-test"
