#!/usr/bin/env bash
#
# Self-test of scripts/check-comment-width.sh.
#
# Verifies: NUC-checks-are-bash
#
# Each case builds a throwaway git repository under a temporary directory with a base commit,
# applies a change as a later commit, runs the check against the pair, and asserts the exit code
# and the line a reader would meet (docs/CONVENTIONS.md, "A comment wraps at 100 columns"): a
# comment or doc line over 100 columns that a change adds to Rust or shell code fails, named by
# file and line; one of 100 columns, one that cannot break, a line of code, and a wide comment that
# stood before, a rename or a move carries over, or an edit in place keeps, pass. With --worktree,
# as the pre-commit hook runs it, a wide comment staged or only written, in a file new or not,
# fails, and one already committed on the branch too. Last, base and head the same commit, an
# argument the check does not read, and the lines of scripts/check-all.sh and
# .github/workflows/checks.yml that run it.
#
# Inputs: scripts/check-comment-width.sh scripts/lib/ scripts/check-all.sh .github/workflows/checks.yml
#
# Usage:
#     scripts/test-check-comment-width.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-comment-width.sh"

# commit <dir> <message> — stage everything and commit with a fixed identity.
commit() {
  fixture "$1"
  git -C "${1:?}" add -A
  git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q -m "$2"
}

# repo <name> — a repository whose base commit, a README, is tagged 'base', printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir"
  git -C "${dir:?}" init -q -b main
  printf '# Fixture\n' > "$dir/README.md"
  commit "$dir" "base"
  git -C "${dir:?}" tag base
  echo "$dir"
}

# wide <columns> <start> — the start, then words, cut to the given number of characters.
wide() {
  local LC_ALL=C.UTF-8 text="$2"
  while ((${#text} < $1)); do text+=" word"; done
  printf '%s\n' "${text:0:$1}"
}

# unbroken <columns> <start> — the start, then path segments with no space, cut to the columns.
unbroken() {
  local text="$2"
  while ((${#text} < $1)); do text+="/segment"; done
  printf '%s\n' "${text:0:$1}"
}

# expect <exit code> <name> <dir> <needle> [base] — run the check in the repository against the
# given base (default 'base'); the output must contain the needle.
expect() {
  local want="$1" name="$2" dir="$3" needle="$4" base="${5-base}"
  local out rc
  fixture "$dir"
  out="$(bash "$CHECK" --root "$dir" "$base" 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# --- cases -----------------------------------------------------------------------------------

d="$(repo rust-doc-wide)"
mkdir -p "$d/crates/x/src"
{ wide 101 "/// A doc line"; echo "pub fn a() {}"; } > "$d/crates/x/src/lib.rs"
commit "$d" "a wide doc line"
expect 1 "a doc line of 101 columns added to Rust fails, named by file and line" "$d" \
  "crates/x/src/lib.rs:1: 101 columns"
expect 1 "the failure is counted" "$d" "1 comment line(s) added over 100 columns"

d="$(repo rust-fits)"
mkdir -p "$d/crates/x/src"
{
  wide 100 "    // A comment of a hundred columns"
  wide 100 "//! An em dash — is one column, three bytes"
  wide 120 "    let text = \"a line of code is no comment\";"
  wide 120 "    let x = 1; // a comment after code is not read"
} > "$d/crates/x/src/lib.rs"
commit "$d" "comments that fit and code"
expect 0 "100 columns, an em dash counted once, code and a comment after code pass" "$d" \
  "no comment line added over 100 columns"

d="$(repo shell-wide)"
mkdir -p "$d/scripts" "$d/.githooks"
{ echo '#!/usr/bin/env bash'; wide 105 "  # A shell comment"; echo 'true'; } > "$d/scripts/a.sh"
{ echo '#!/usr/bin/env bash'; wide 101 "# A hook's comment"; } > "$d/.githooks/pre-push"
wide 140 "# Not code at all" > "$d/notes.txt"
commit "$d" "wide shell comments"
expect 1 "a wide comment added to a shell script fails" "$d" "scripts/a.sh:2: 105 columns"
expect 1 "a wide comment added to a hook fails" "$d" ".githooks/pre-push:2: 101 columns"
expect 1 "a file neither Rust nor shell is not read" "$d" "2 comment line(s)"

d="$(repo unbreakable)"
mkdir -p "$d/crates/x/src" "$d/scripts"
{
  echo "/// See:"
  unbroken 120 "/// <https://example.invalid"
  unbroken 120 "    // crates/x/src"
  echo "/// [a link whose text has spaces]($(unbroken 110 "https://example.invalid")),"
} > "$d/crates/x/src/lib.rs"
{
  wide 150 "# Inputs: scripts/a.sh scripts/lib/ scripts/check-all.sh"
  wide 130 "# shellcheck disable=SC2016 # the backticks are the comment's own, not a command"
} > "$d/scripts/a.sh"
commit "$d" "lines that cannot break"
expect 0 "a link or a path alone, a link with spaces in its text, Inputs and a directive pass" \
  "$d" "no comment line added over 100 columns"

d="$(repo stood-before)"
mkdir -p "$d/crates/x/src" "$d/crates/x/tests"
{ wide 120 "// A wide comment that stood before"; echo "fn a() {}"; } > "$d/crates/x/src/lib.rs"
{
  wide 110 "// A wide comment a move carries"
  wide 110 "// A wide comment a change edits"
  printf 'fn kept() {}\n'
} > "$d/crates/x/src/old.rs"
{ wide 130 "// A wide comment a rename carries"; printf 'fn r%s() {}\n' 1 2 3 4; } \
  > "$d/crates/x/tests/r.rs"
commit "$d" "wide comments before the change"
git -C "${d:?}" tag before
printf 'fn b() {}\n' >> "$d/crates/x/src/lib.rs"
git -C "${d:?}" mv crates/x/tests/r.rs crates/x/tests/s.rs
printf 'fn kept() {}\n' > "$d/crates/x/src/old.rs"
{
  printf 'fn n%s() {}\n' 1 2 3 4 5 6
  printf '    %s\n' "$(wide 110 "// A wide comment a move carries")"
  wide 110 "// A wide comment a change edits, and edited"
} > "$d/crates/x/src/new.rs"
commit "$d" "a change around the wide comments"
expect 1 "a wide comment edited by the change fails" "$d" "crates/x/src/new.rs:8: 110 columns" \
  before
expect 1 "one that stood before, a rename or a move carries over, passes" "$d" \
  "1 comment line(s) added over 100 columns" before

# A map renames an identifier in place: a hunk of as many lines as it replaces keeps a line that
# was already wide and grows no wider; a line it widens, past 100 or past its old width, or a hunk
# that adds more than it removes, does not.
d="$(repo edited-in-place)"
mkdir -p "$d/crates/x/src"
{
  wide 110 "// A comment that cites OLD-name"
  echo "fn a() {}"
  wide 98 "// A comment that cites OLD-name"
  echo "fn b() {}"
  wide 105 "// A comment that cites OLD-name too"
} > "$d/crates/x/src/lib.rs"
{
  wide 120 "// A comment that cites LONG-former-identifier"
  echo "fn c() {}"
  wide 110 "// A comment that cites SAME-old"
} > "$d/crates/x/src/two.rs"
commit "$d" "comments that cite an identifier"
git -C "${d:?}" tag cited
f="$d/crates/x/src/lib.rs"
sed 's/OLD-name/NEW-and-longer-name/' "$f" > "$f.tmp" && cat "$f.tmp" > "$f" && rm "$f.tmp"
echo "// and a second line" >> "$f"
f="$d/crates/x/src/two.rs"
sed 's/LONG-former-identifier/short-id/; s/SAME-old/SAME-new/' "$f" > "$f.tmp" \
  && cat "$f.tmp" > "$f" && rm "$f.tmp"
commit "$d" "the identifier renamed in place"
expect 1 "a line widened past 100 by an edit in place fails" "$d" \
  "crates/x/src/lib.rs:3: 109 columns" cited
expect 1 "a wide line a larger hunk replaces fails" "$d" "crates/x/src/lib.rs:5: 116 columns" cited
expect 1 "a line already wide that an edit in place widens fails" "$d" \
  "crates/x/src/lib.rs:1: 121 columns" cited
expect 1 "a line already wide that an edit in place narrows or keeps as wide passes" "$d" \
  "3 comment line(s) added over 100 columns" cited

# --worktree <exit code> <name> <dir> <needle> — the check as the pre-commit hook runs it.
worktree() {
  local want="$1" name="$2" dir="$3" needle="$4" out rc
  fixture "$dir"
  out="$(bash "$CHECK" --root "$dir" --worktree 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

d="$(repo worktree)"
git -C "${d:?}" switch -q -c feature
worktree 0 "--worktree with nothing changed on a branch passes" "$d" \
  "..working tree): no comment line added"
mkdir -p "$d/crates/x/src"
{ echo "fn a() {}"; wide 100 "// A comment that fits"; } > "$d/crates/x/src/lib.rs"
git -C "${d:?}" add -A
worktree 0 "--worktree passes a staged new file whose comments fit" "$d" \
  "no comment line added over 100 columns"
wide 101 "/// A staged doc line" >> "$d/crates/x/src/lib.rs"
git -C "${d:?}" add -A
worktree 1 "--worktree fails a wide comment staged in a new file, named by file and line" "$d" \
  "crates/x/src/lib.rs:3: 101 columns"
commit "$d" "a wide comment committed on the branch"
worktree 1 "--worktree fails a wide comment already committed on the branch" "$d" \
  "crates/x/src/lib.rs:3: 101 columns"
wide 104 "// A comment only written" >> "$d/crates/x/src/lib.rs"
worktree 1 "--worktree reads a comment written and not staged" "$d" \
  "crates/x/src/lib.rs:4: 104 columns"
out="$(bash "$CHECK" --root "$d" --worktree base HEAD 2>&1)"; rc=$?
check "--worktree with a head exits 2" test "$rc" -eq 2

d="$(repo same-commit)"
expect 0 "base and head the same commit" "$d" "base and head are the same commit"

d="$(repo extra-argument)"
out="$(bash "$CHECK" --root "$d" base HEAD extra 2>&1)"; rc=$?
check "an argument the check does not read exits 2" test "$rc" -eq 2

check "check-all.sh runs the check" \
  grep -qx -- 'run "Comment width" scripts/check-comment-width.sh' "$ROOT/scripts/check-all.sh"
check "check-all.sh runs the self-test" \
  grep -qx -- 'run "Comment width self-test" scripts/test-check-comment-width.sh' \
  "$ROOT/scripts/check-all.sh"
# shellcheck disable=SC2016 # the step's "$BASE" is the text the workflow holds, not expanded here
check "checks.yml runs the check against the base" \
  grep -qx -- '        run: bash scripts/check-comment-width.sh "$BASE"' \
  "$ROOT/.github/workflows/checks.yml"

# --- summary ---------------------------------------------------------------------------------

summary "Comment width self-test"
