#!/usr/bin/env bash
#
# Self-test of scripts/sensor-binding-adrs.sh. Verifies: NUC-decisions-are-proposed-then-accepted
#
# Each case builds a throwaway git repository with ADRs under docs/adr/, commits a change on
# top of a tagged base, runs the sensor against the base, and asserts the exit code and a line a
# reader would meet. The cases cover a directory path and a file path in an Applies to line, a
# path its prose only resembles, an ADR no longer in force, an ADR the change itself adds, a
# change no ADR names, nothing to compare, and a base that does not resolve; a Rust file binds the
# modules under the directory of its name, a Rust library root and a file of another kind do not.
# Paths named with --path stand in for a change, and --sections prints the header, Decision, and
# Enforcement of each ADR listed, and nothing else of it, under a banner that names the sections
# ADR_RULE_SECTIONS lists, and of each other ADR in force the items of its Applies to that no
# path in the tree decides, a glob kept, read from the ADR files and never from the index, also
# where the prose comes before a list longer than a pipe holds. A 'NUC-' ADR of the base binds
# like any other, read from its file.
# A change inside one numbered check binds the ADRs that name that check, any other line every ADR
# that names the file; the numbers the checks of scripts/check-docs.sh carry are its header items.
#
# Verifies: NUC-checks-are-bash
# Inputs: scripts/sensor-binding-adrs.sh scripts/lib/ scripts/check-docs.sh
#
# Usage:
#     scripts/test-sensor-binding-adrs.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
SENSOR="$ROOT/scripts/sensor-binding-adrs.sh"

# commit <dir> <message> — commit everything in the fixture.
commit() {
  fixture "$1"
  git -C "${1:?}" add -A
  git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q -m "$2"
}

# adr_id <n> — the identifier SEC-fixture-<n>, assembled so that this file carries no literal
# one: a map rewrites every literal one in the tree.
adr_id() { printf '%s-fixture-%s' SEC "$((10#$1))"; }

# adr <dir> <number> <status emoji and word> <applies to> — write an ADR header.
adr() {
  mkdir -p "$1/docs/adr"
  printf '# %s: Fixture\n\n- **Status:** %s\n- **Applies to:** %s\n' "$(adr_id "$2")" "$3" "$4" \
    > "$1/docs/adr/$(adr_id "$2").md"
}

# repo <name> — a repository with three ADRs and some files, its first commit tagged 'base'.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/docs/plan" "$dir/src"
  git -C "${dir:?}" init -q -b main
  # shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
  adr "$dir" 0001 "🟢 accepted" 'the plan under `docs/plan/` and `README.md`'
  # shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
  adr "$dir" 0002 "⚪ superseded by $(adr_id 3)" 'everything under `src/`'
  # shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
  adr "$dir" 0003 "🟡 proposed" 'the code under `src/`, and the `pull request` template'
  printf 'readme\n' > "$dir/README.md"
  printf 'readme of the plan\n' > "$dir/docs/plan/README.md"
  printf 'code\n' > "$dir/src/app.sh"
  commit "$dir" "base"
  git -C "${dir:?}" tag base
  echo "$dir"
}

# expect <exit code> <name> <dir> <needle> [base] — expect_with against the given base (default
# 'base') and HEADREF, if set.
expect() { expect_with "$1" "$2" "$3" "$4" "${5-base}" ${HEADREF:+"$HEADREF"}; }

# expect_with <exit code> <name> <dir> <needle> <argument>... — run the sensor in the repository
# with the given arguments; the output must contain the needle.
expect_with() {
  local want="$1" name="$2" dir="$3" needle="$4" out rc
  shift 4
  fixture "$dir"
  out="$(bash "$SENSOR" --root "$dir" "$@" 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# lacks_with <name> <dir> <needle> <argument>... — with the given arguments, the sensor's output
# must not contain the needle.
lacks_with() {
  local name="$1" dir="$2" needle="$3" out
  shift 3
  fixture "$dir"
  out="$(bash "$SENSOR" --root "$dir" "$@" 2>&1)"
  if [[ "$out" != *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (\"$needle\" in the output)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# reject <name> <dir> <needle> — lacks_with against the base.
reject() { lacks_with "$1" "$2" "$3" base; }

# --- cases -----------------------------------------------------------------------------------

d="$(repo same)"
expect 0 "base and head the same is nothing to compare" "$d" "nothing to compare"
expect 2 "a base that does not resolve fails" "$d" "does not resolve" "no-such-ref"

d="$(repo dir)"
printf 'more\n' >> "$d/docs/plan/README.md"
commit "$d" "touch the plan"
expect 0 "a path under a directory of Applies to binds" "$d" "- $(adr_id 1) (docs/adr/$(adr_id 1).md) — docs/plan/README.md"
expect 0 "one ADR in force names the change" "$d" "1 ADR(s) in force name one of them"

d="$(repo file)"
printf 'more\n' >> "$d/README.md"
commit "$d" "touch the readme"
expect 0 "a file named in Applies to binds" "$d" "- $(adr_id 1) (docs/adr/$(adr_id 1).md) — README.md"

d="$(repo rust-module)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" 'the graph of `crates/engine/src/graph.rs`'
mkdir -p "$d/crates/engine/src/graph"
printf 'mod\n' > "$d/crates/engine/src/graph/hit.rs"
commit "$d" "a module of the graph"
expect 0 "a Rust file binds the modules under the directory of its name" "$d" \
  "- $(adr_id 4) (docs/adr/$(adr_id 4).md) — crates/engine/src/graph/hit.rs"

# base <dir> — fold what the fixture added into the base commit and tag it again.
base() {
  git -C "${1:?}" add -A
  git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q --amend -m base
  git -C "${1:?}" tag -f base >/dev/null
}

d="$(repo rust-root)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" 'the crate root `crates/engine/src/lib.rs` and `build.rs`'
mkdir -p "$d/crates/engine/src/lib" "$d/build"
printf 'x\n' > "$d/crates/engine/src/lib/part.rs"
printf 'x\n' > "$d/build/asset.txt"
base "$d"
printf 'more\n' >> "$d/crates/engine/src/lib/part.rs"
printf 'more\n' >> "$d/build/asset.txt"
commit "$d" "files under directories named like a library root and a build script"
expect 0 "a Rust library root or build script binds no directory of its name" "$d" \
  "no ADR in force names one of them"

d="$(repo other-kind)"
mkdir -p "$d/tools/app"
printf 'x\n' > "$d/tools/app/part.sh"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" 'the script `tools/app.sh`'
base "$d"
printf 'more\n' >> "$d/tools/app/part.sh"
commit "$d" "a file under a directory named like a script"
expect 0 "a file of another kind binds no directory of its name" "$d" \
  "no ADR in force names one of them"

d="$(repo prefix)"
printf 'x\n' > "$d/README.md.bak"
commit "$d" "a file that only begins like one"
expect 0 "a file named in Applies to binds only itself" "$d" "no ADR in force names one of them"

d="$(repo code)"
printf 'more\n' >> "$d/src/app.sh"
commit "$d" "touch the code"
expect 0 "a proposed ADR binds" "$d" "- $(adr_id 3) (docs/adr/$(adr_id 3).md) — src/app.sh"
reject "a superseded ADR does not bind" "$d" "$(adr_id 2)"
reject "a backticked phrase with a space is no path" "$d" "pull request"

d="$(repo added)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟡 proposed" 'the tools under `tools/`'
mkdir -p "$d/tools" && printf 'tool\n' > "$d/tools/t.sh"
commit "$d" "a new ADR with its first tool"
expect 0 "an ADR the change adds is read as the head has it" "$d" "- $(adr_id 4) (docs/adr/$(adr_id 4).md) — tools/t.sh"

d="$(repo none)"
printf 'notes\n' > "$d/NOTES.txt"
commit "$d" "notes"
expect 0 "a change no ADR names says so" "$d" "1 path(s) changed; no ADR in force names one of them"

d="$(repo many)"
for n in 1 2 3 4 5; do printf '%s\n' "$n" > "$d/src/f$n.sh"; done
commit "$d" "five files"
expect 0 "more than three hits are counted, not listed" "$d" "src/f1.sh src/f2.sh src/f3.sh, and 2 more"

d="$(repo worktree)"
printf 'more\n' >> "$d/src/app.sh"
expect 0 "an uncommitted change binds before the first commit" "$d" "- $(adr_id 3) (docs/adr/$(adr_id 3).md) — src/app.sh"
printf 'new\n' > "$d/src/new.sh"
expect 0 "an untracked file is part of the change" "$d" "src/app.sh src/new.sh"
HEADREF=HEAD expect 0 "with a head, the working tree is not read" "$d" "nothing to compare"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0001 "🔴 rejected" 'the plan under `docs/plan/` and `README.md`'
printf 'more\n' >> "$d/README.md"
reject "the working tree's own ADRs are read without a head" "$d" "$(adr_id 1)"

d="$(repo names)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" 'the `Makefile`, the hooks under `.githooks`, `docs/über.md`, and the `plan-feature` skill'
mkdir -p "$d/.githooks" && printf 'all:\n' > "$d/Makefile" && printf 'x\n' > "$d/.githooks/pre-push"
printf 'ü\n' > "$d/docs/über.md"
commit "$d" "names"
git -C "${d:?}" tag -f base >/dev/null
printf 'more\n' >> "$d/Makefile"
expect 0 "a file without an extension binds" "$d" "$(adr_id 4) (docs/adr/$(adr_id 4).md) — Makefile"
git -C "${d:?}" checkout -q -- Makefile
printf 'more\n' >> "$d/.githooks/pre-push"
expect 0 "a directory written without its slash binds what is under it" "$d" "— .githooks/pre-push"
git -C "${d:?}" checkout -q -- .githooks
printf 'more\n' >> "$d/docs/über.md"
expect 0 "a path outside ASCII binds" "$d" "— docs/über.md"
git -C "${d:?}" checkout -q -- docs
rm "$d/Makefile"
expect 0 "a deleted file binds" "$d" "$(adr_id 4) (docs/adr/$(adr_id 4).md) — Makefile"

d="$(repo named)"
expect_with 0 "a named path binds before anything changed" "$d" \
  "1 path(s) named; 1 ADR(s) in force name one of them" --path src/app.sh
expect_with 0 "a named path lists the ADR that names it" "$d" \
  "- $(adr_id 3) (docs/adr/$(adr_id 3).md) — src/app.sh" --path ./src/app.sh
expect_with 0 "a named directory binds an ADR that names a path under it" "$d" \
  "- $(adr_id 1) (docs/adr/$(adr_id 1).md) — docs/" --path docs/
expect_with 2 "--path without a path fails" "$d" "--path needs a path" --path
expect_with 2 "--path with a base as well fails, not ignoring the base" "$d" \
  "unknown argument 'HEAD'" --path src/app.sh HEAD

# A path only an ADR of the base names lists that ADR, read from its file.
d="$(repo base-adr)"
nuc=NUC
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
printf '# %s: Base\n\n- **Status:** 🟡 proposed\n- **Applies to:** `scripts/base.sh`\n' "$nuc-base-rule" \
  > "$d/docs/adr/$nuc-base-rule.md"
expect_with 0 "a path only a base ADR names lists it" "$d" \
  "- $nuc-base-rule (docs/adr/$nuc-base-rule.md) — scripts/base.sh" --path scripts/base.sh

d="$(repo sections)"
{
  printf '\n## Context\n\nWhy it came up.\n\n## Decision\n\nWe will plan in the tree.\n'
  printf '\n## Alternatives considered\n\n- None.\n\n## Enforcement\n\nA sensor lists it.\n'
} >> "$d/docs/adr/$(adr_id 1).md"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0005 "🟢 accepted" '`tools/`, `lib/x.sh`, and `Makefile`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0008 "🟢 accepted" 'the tests `t/*.sh`, the rule `x/y` of `README.md`, and every hook'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0009 "🟢 accepted" '`src/app.sh` and every hook that calls it'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0010 "🟢 accepted" '`src/`, *every hook*, and the CI'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0011 "🟢 accepted" '`gen/x.sh` or `gen/y.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0012 "🟢 accepted" 'every hook, and `nuc` or a binary in its place, and `Verifies:` and its marker'
nuc=NUC
printf '# %s: Base\n\n- **Status:** 🟡 proposed\n- **Applies to:** every ADR\n' "$nuc-base-rule" \
  > "$d/docs/adr/$nuc-base-rule.md"
printf '# ADRs\n\n## Mechanics\n\nHow the record is kept.\n\n### Binding\n\n| [ZZZ-gone-row](ZZZ-gone-row.md) | Gone | a row only |\n' \
  > "$d/docs/adr/README.md"
base "$d"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
expect_with 0 "--sections prints the Applies to of an ADR in force with prose, whole" "$d" \
  "- $(adr_id 3): "'the code under `src/`, and the `pull request` template' --sections --path README.md
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
expect_with 0 "--sections keeps the paths of an Applies to with prose" "$d" \
  "- $(adr_id 8): "'the tests `t/*.sh`, the rule `x/y` of `README.md`, and every hook' --sections --path NOTES.txt
expect_with 0 "--sections keeps the path the prose refers back to" "$d" \
  "- $(adr_id 9): \`src/app.sh\` and every hook that calls it" --sections --path NOTES.txt
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
expect_with 0 "--sections keeps a path before an item in asterisks" "$d" \
  "- $(adr_id 10): "'`src/`, *every hook*, and the CI' --sections --path NOTES.txt
lacks_with "--sections leaves out paths alone joined by or" "$d" "- $(adr_id 11):" \
  --sections --path NOTES.txt
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
expect_with 0 "--sections prints an Applies to without paths of the tree whole" "$d" \
  "- $(adr_id 12): "'every hook, and `nuc` or a binary in its place, and `Verifies:` and its marker' \
  --sections --path NOTES.txt
lacks_with "--sections leaves out an ADR it lists" "$d" "- $(adr_id 1):" --sections --path README.md
lacks_with "--sections leaves out an ADR whose Applies to is paths alone" "$d" "- $(adr_id 5):" \
  --sections --path README.md
expect_with 0 "--sections prints the header" "$d" "- **Applies to:** the plan" --sections --path README.md
expect_with 0 "--sections prints the Decision" "$d" "We will plan in the tree." --sections --path README.md
expect_with 0 "--sections prints the Enforcement" "$d" "A sensor lists it." --sections --path README.md
lacks_with "--sections leaves out the Context" "$d" "Why it came up." --sections --path README.md
lacks_with "--sections leaves out the Alternatives" "$d" "- None." --sections --path README.md
lacks_with "--sections leaves out the mechanics of the index" "$d" "How the record is kept." \
  --sections --path README.md
lacks_with "--sections reads no row of the index" "$d" "a row only" --sections --path README.md
lacks_with "--sections leaves out a dead ADR" "$d" "everything under" --sections --path README.md
expect_with 0 "--sections prints the Applies to of a base ADR, read from its file" "$d" \
  "- $nuc-base-rule: every ADR" --sections --path README.md
expect_with 0 "--sections points at the ADRs it prints, not at the index" "$d" \
  "Read these, and the ADRs whose Applies to is prose, below:" --sections --path README.md
lacks_with "--sections sends no session to the index" "$d" "Read the index" --sections --path NOTES.txt
expect_with 0 "without --sections the index is named" "$d" "Read the index" --path NOTES.txt
lacks_with "without --sections nothing of an ADR is printed" "$d" "We will plan" --path README.md
mv "$d/docs/adr" "$d/adr.away"
expect_with 0 "--sections says so when it finds no ADR in force" "$d" "No ADR in force found in docs/adr/" \
  --sections --path README.md
mv "$d/adr.away" "$d/docs/adr"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
expect_with 0 "--sections prints the ADRs with prose when nothing changed" "$d" \
  "- $(adr_id 3): "'the code under `src/`, and the `pull request` template' --sections base

# An Applies to whose prose comes before a list longer than a pipe holds: a grep that exits at
# the prose before the list is written cuts the writer off, and the ADR goes unlisted. Each pad
# of 70,000 characters is longer than a pipe of 64 KiB holds, so the writer is cut off on every
# run; two pads of 40,000 let it pass with the cut restored. Longer pads only cost time: the
# field is read by pattern removals that are quadratic in the length of the line.
d="$(repo sections-long)"
pad="$(printf '%*s' 70000 '' | tr ' ' z)"
adr "$d" 0007 "🟢 accepted" "every document, \`$pad\`, and \`$pad\`"
base "$d"
expect_with 0 "--sections prints prose before a list longer than a pipe holds" "$d" \
  "- $(adr_id 7): every document" --sections --path README.md

# The Binding table grouped under subheadings: the rows under each are read, up to the next heading
# of the index's own level.
d="$(repo sections-grouped)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
{
  printf '# ADRs\n\n## Index\n\n### Binding\n\nThe decisions in force.\n\n#### Template\n\n'
  printf '| ADR | Title | Applies to | Status |\n|-----|-------|-----|-----|\n'
  printf '| [0001](0001-fixture.md) | Fixture | the plan under `docs/plan/` and `README.md` | 🟢 |\n'
  printf '\n#### Code\n\n| ADR | Title | Applies to | Status |\n|-----|-------|-----|-----|\n'
  printf '| [0003](0003-fixture.md) | Code | the code under `src/`, and the `pull request` template | 🟡 |\n'
  printf '\n### Superseded and rejected\n\n| [0002](0002-fixture.md) | Old | prose too | ⚪ |\n'
} > "$d/docs/adr/README.md"
base "$d"
expect_with 0 "--sections reads the rows of every group under Binding" "$d" \
  "- $(adr_id 3): the code under" --sections --path README.md
lacks_with "--sections reads no row past Binding" "$d" "- $(adr_id 2):" --sections --path README.md

# The banner of an ADR's sections names the sections ADR_RULE_SECTIONS lists, as a copy of the
# sensor whose library lists three of them prints.
d="$(repo sections-named)"
printf '\n## Decision\n\nWe will plan.\n\n## Consequences\n\nIt costs.\n\n## Enforcement\n\nA sensor.\n' \
  >> "$d/docs/adr/$(adr_id 1).md"
base "$d"
mkdir -p "$d/scripts" && cp "$SENSOR" "$d/scripts/" && cp -R "$ROOT/scripts/lib" "$d/scripts/"
lib="$d/scripts/lib/adr.sh"
sed "s/^ADR_RULE_SECTIONS=.*/ADR_RULE_SECTIONS='Decision|Consequences|Enforcement'/" "$lib" > "$lib.tmp" \
  && cat "$lib.tmp" > "$lib" && rm "$lib.tmp"
SENSOR="$d/scripts/sensor-binding-adrs.sh" expect_with 0 "--sections names the sections it prints" "$d" \
  "): the header, the Decision, the Consequences, and the Enforcement ===" --sections --path README.md
SENSOR="$d/scripts/sensor-binding-adrs.sh" expect_with 0 "--sections prints each section it names" "$d" \
  "It costs." --sections --path README.md
expect_with 0 "--sections names the two sections of the template" "$d" \
  "): the header, the Decision, and the Enforcement ===" --sections --path README.md

d="$(repo checks)"
checks() {
  printf 'check_a() {  # t/a\n  :\n}\nh() {\n  %s\n}\ncheck_b() {  # t/b\n  %s\n}\n' \
    "$2" "$3" > "$1/scripts/c.sh"
}
mkdir -p "$d/scripts" && checks "$d" : :
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" 'the rule `t/a` of `scripts/c.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0005 "🟢 accepted" 'the rules `t/b` and `t/c` of `scripts/c.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0006 "🟢 accepted" 'the rules `t/c`, `t/d`, and `t/b` of `scripts/c.sh`'
base "$d"
checks "$d" : true
expect 0 "a change inside one check binds the ADR that names its rule" "$d" "- $(adr_id 5) (docs"
expect 0 "a rule named last of three binds as one named first" "$d" "- $(adr_id 6) (docs"
reject "a change inside one check binds no ADR that names only another rule" "$d" "- $(adr_id 4) ("
checks "$d" true :
expect 0 "a change between two checks binds every ADR that names the file" "$d" "- $(adr_id 4) ("
expect 0 "a change between two checks binds the other ADR too" "$d" "- $(adr_id 5) ("
checks "$d" : : && printf '%s\n' "$(sed '$d' "$d/scripts/c.sh")" > "$d/scripts/c.sh.new"
mv "$d/scripts/c.sh.new" "$d/scripts/c.sh"
expect 0 "a deleted last line, its next line past the end, binds every ADR" "$d" "- $(adr_id 4) ("
checks "$d" : true && sed '2d' "$d/scripts/c.sh" > "$d/c.new" && mv "$d/c.new" "$d/scripts/c.sh"
expect 0 "a deletion inside a check binds its ADR beside an edit in another" "$d" "- $(adr_id 4) ("
# A rule key in backticks is no path: a change at a path of its name binds no ADR by it.
checks "$d" : : && mkdir -p "$d/t" && echo x > "$d/t/b"
reject "a rule key is no path of its own" "$d" "- $(adr_id 5) ("
rm -r "$d/t"

# An old key the item of a rule carries in the header names that rule's check.
d="$(repo old-keys)"
olds() {
  printf '#   t/a\n#   t/b (was: t/old, t/older)\nset -u\n' > "$1/scripts/c.sh"
  printf 'check_a() {  # t/a\n  %s\n}\ncheck_b() {  # t/b\n  %s\n}\n' "$2" "$3" >> "$1/scripts/c.sh"
}
mkdir -p "$d/scripts" && olds "$d" : :
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" 'the rule `t/older` of `scripts/c.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0005 "🟢 accepted" 'the rule `t/a` of `scripts/c.sh`'
base "$d"
olds "$d" : true
expect 0 "an old key binds the check of the item that carries it" "$d" "- $(adr_id 4) (docs"
reject "a change in that check binds no ADR that names another rule" "$d" "- $(adr_id 5) ("
olds "$d" true :
reject "an old key binds no other check" "$d" "- $(adr_id 4) ("

# --- the paths a successor drops -------------------------------------------------------------

# successor <dir> <number> <status> <applies to> <predecessor>... — write an ADR header that
# supersedes the predecessors, its Supersedes field wrapped after the first.
successor() {
  local dir="$1" n="$2" status="$3" applies="$4" first=1 p
  shift 4
  adr "$dir" "$n" "$status" "$applies"
  for p in "$@"; do
    if ((first)); then
      printf -- '- **Supersedes:** [%s](%s.md)' "$(adr_id "$p")" "$(adr_id "$p")"
      first=0
    else
      printf ',\n  [%s](%s.md)' "$(adr_id "$p")" "$(adr_id "$p")"
    fi
  done >> "$dir/docs/adr/$(adr_id "$n").md"
  echo >> "$dir/docs/adr/$(adr_id "$n").md"
}

d="$(repo drops)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" '`a.sh` and `b.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
successor "$d" 0005 "🟡 proposed" '`a.sh`' 4
commit "$d" "a successor"
drop="b.sh — in the Applies to of $(adr_id 4), not of its successor $(adr_id 5)"
expect_with 0 "a proposed successor's drop is reported for a named path" "$d" "  - $drop" --path src/app.sh
expect 0 "a proposed successor's drop is reported for a change" "$d" "  - $drop"
reject "a path the successor names is no drop" "$d" "a.sh — in the Applies to"

d="$(repo drops-two)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" '`a.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0005 "🟢 accepted" '`lib/` and `c.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
successor "$d" 0006 "🟡 proposed" '`lib/x.sh` and `a.sh`' 4 5
commit "$d" "a successor of two"
expect 0 "a drop of the second predecessor, in a wrapped field, is reported" "$d" \
  "  - c.sh — in the Applies to of $(adr_id 5), not of its successor $(adr_id 6)"
expect 0 "a directory the successor names only a part of is a drop" "$d" \
  "  - lib/ — in the Applies to of $(adr_id 5), not of its successor $(adr_id 6)"

d="$(repo drops-bare)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" '`a.sh` and `b.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0005 "🟢 accepted" '`c.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0006 "🟡 proposed" '`a.sh`'
printf -- '- **Supersedes:** %s and [the other](%s.md)\n' "$(adr_id 4)" "$(adr_id 5)" \
  >> "$d/docs/adr/$(adr_id 6).md"
commit "$d" "a successor that names its predecessors bare and by a link of other text"
expect 0 "a predecessor named bare is read" "$d" \
  "  - b.sh — in the Applies to of $(adr_id 4), not of its successor $(adr_id 6)"
expect 0 "a predecessor named by a link of other text is read" "$d" \
  "  - c.sh — in the Applies to of $(adr_id 5), not of its successor $(adr_id 6)"

d="$(repo drops-wrapped)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" '`a.sh` and `b.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0005 "🟢 accepted" '`c.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0006 "🟡 proposed" '`a.sh`'
printf -- '- **Supersedes:** %s and\n  [the other](%s.md)\n' "$(adr_id 4)" "$(adr_id 5)" \
  >> "$d/docs/adr/$(adr_id 6).md"
commit "$d" "a successor that names one predecessor bare, and one by a link of other text on a second line"
expect 0 "a predecessor named bare on the field's first line is read" "$d" \
  "  - b.sh — in the Applies to of $(adr_id 4), not of its successor $(adr_id 6)"
expect 0 "a predecessor named by a link of other text on a continuation line is read" "$d" \
  "  - c.sh — in the Applies to of $(adr_id 5), not of its successor $(adr_id 6)"

# A category the index defines, not one of the fixed ones: the sensor reads the field by the
# categories of the index as the change has it, in the working tree and at a head alike.
d="$(repo drops-category)"
cat > "$d/docs/adr/README.md" << 'EOF2'
# Architecture Decision Records

## Categories

- **DOM** The domain.
EOF2
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
printf '# DOM-old-one: Old\n\n- **Status:** 🟢 accepted\n- **Applies to:** `x.sh` and `y.sh`\n' \
  > "$d/docs/adr/DOM-old-one.md"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
printf '# DOM-new-one: New\n\n- **Status:** 🟡 proposed\n- **Applies to:** `x.sh`\n- **Supersedes:** [DOM-old-one](DOM-old-one.md)\n' \
  > "$d/docs/adr/DOM-new-one.md"
commit "$d" "a successor of a category the index defines"
expect 0 "a predecessor of a category the index defines is read" "$d" \
  "  - y.sh — in the Applies to of DOM-old-one, not of its successor DOM-new-one"
HEADREF=HEAD expect 0 "a predecessor of a category the index defines is read at a head" "$d" \
  "  - y.sh — in the Applies to of DOM-old-one, not of its successor DOM-new-one"

d="$(repo drops-none)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "🟢 accepted" '`a.sh` and `lib/x.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
successor "$d" 0005 "🟡 proposed" '`a.sh`, `lib/`, and `d.sh`' 4
commit "$d" "a successor that names every path"
reject "a successor that names every path, or a directory above it, drops none" "$d" "in the Applies to of"

d="$(repo drops-accepted)"
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
adr "$d" 0004 "⚪ superseded by $(adr_id 5)" '`a.sh` and `b.sh`'
# shellcheck disable=SC2016  # the backticks are literal Markdown, not a command substitution
successor "$d" 0005 "🟢 accepted" '`a.sh`' 4
commit "$d" "an accepted successor"
reject "an accepted successor's drop was judged at its proposal" "$d" "in the Applies to of"

# --- summary ---------------------------------------------------------------------------------

summary "Binding ADRs sensor self-test"
