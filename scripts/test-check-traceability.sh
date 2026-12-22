#!/usr/bin/env bash
#
# Self-test of scripts/check-traceability.sh.
# Verifies: NUC-decisions-cite-tests NUC-checks-are-bash
#
# Each case builds a throwaway git repository under a temporary directory — a specification with
# the two criteria sections, a few ADRs, and a file carrying markers — runs the check against it,
# and asserts the exit code and, for a failing case, the message that names the violation.
#
# The marker text inside fixtures is assembled by 'mark', never written literally, so that the
# check does not read this script's own fixtures as citations when it runs over the repository.
#
# No '# Inputs:' line: while TEMPLATE-SETUP.md exists, a case reads the whole tree, so
# scripts/check-all.sh runs this self-test in its --changed mode too.
#
# Usage:
#     scripts/test-check-traceability.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-traceability.sh"

# mark <ids...> — the marker line for the given identifiers.
mark() { printf 'Verifies: %s\n' "$*"; }

# adr_id <n> — the identifier SEC-decision-<n>, assembled so that this file carries no literal
# one: a map rewrites every literal one in the tree.
adr_id() { printf '%s-decision-%s' SEC "$((10#$1))"; }

# repo <name> — create an empty fixture repository and print its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/docs/adr" "$dir/tests"
  git -C "${dir:?}" init -q
  echo "$dir"
}

# spec <dir> <goals...> — write the specification; each argument is one list item of the Goals
# section. Quality Goals get one uncited item unless SPEC_QUALITY is set.
spec() {
  local dir="$1"; shift
  {
    echo "# Specification"
    echo
    echo "## Goals / Success Criteria"
    echo
    printf -- '- %s\n' "$@"
    echo
    echo "## Quality Goals"
    echo
    echo "${SPEC_QUALITY:-- **Q-1** — fast enough.}"
    echo
    echo "## Non-Goals"
    echo
    echo "- none"
  } > "$dir/docs/SPECIFICATION.md"
}

# adr <dir> <number> <status emoji + word> [enforcement text]
adr() {
  local dir="$1" n="$2" status="$3" enforcement="${4:-Review only.}"
  {
    echo "# $(adr_id "$n"): decision $n"
    echo
    echo "- **Status:** $status"
    echo
    echo "## Decision"
    echo
    echo "We will."
    echo
    echo "## Enforcement"
    echo
    echo "$enforcement"
  } > "$dir/docs/adr/$(adr_id "$n").md"
}

# expect <pass|fail> <name> <dir> [needle] — run the check; when a needle is given, its output must
# contain it.
expect() {
  local want="$1" name="$2" dir="$3" needle="${4:-}"
  local out rc
  git -C "${dir:?}" add -A
  out="$(bash "$CHECK" --root "$dir" 2>&1)"; rc=$?
  if output_holds "$out" "$needle" && [[ ( "$want" == "pass" && $rc -eq 0 ) || ( "$want" == "fail" && $rc -ne 0 ) ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected $want${needle:+ with needle \"$needle\"}, exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# --- cases ---------------------------------------------------------------------------------

d="$(repo covered)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted"
{ mark "$(adr_id 1)"; mark G-1; } > "$d/tests/t.txt"
expect pass "accepted ADR and criterion both cited" "$d"

d="$(repo comma-list)"
spec "$d" "**G-1** — it works." "**G-2** — it also works."
adr "$d" 0001 "🟢 accepted"
mark "$(adr_id 1), G-1 G-2" > "$d/tests/t.txt"
expect pass "several identifiers on one marker line" "$d"

d="$(repo uncited-adr)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted"
mark G-1 > "$d/tests/t.txt"
expect fail "accepted ADR without a citing test" "$d" "[traceability/coverage:uncited] @ $(adr_id 1)"

d="$(repo proposed-out-of-scope)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟡 proposed"
mark G-1 > "$d/tests/t.txt"
expect pass "proposed ADR needs no citation" "$d"

d="$(repo exempt)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "**Not mechanically decidable:** only a human can flip the status."
mark G-1 > "$d/tests/t.txt"
expect pass "accepted ADR with a reasoned exemption" "$d"

d="$(repo uncited-criterion)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟡 proposed"
: > "$d/tests/t.txt"
expect pass "criterion without a citing test is listed, not failed" "$d" "criteria without a test: G-1 Q-1"

d="$(repo wrapped-criterion)"
spec "$d" "**G-1** — a criterion whose text
  wraps onto a second line."
adr "$d" 0001 "🟡 proposed"
mark "G-1 Q-1" > "$d/tests/t.txt"
expect pass "a wrapped criterion is read like any other" "$d"

# Assembled so that check-docs.sh does not read this fixture as a stale reference.
unknown="$(adr_id 42)"
d="$(repo unknown-adr)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟡 proposed"
mark "G-1 $unknown" > "$d/tests/t.txt"
expect fail "marker citing an ADR that does not exist" "$d" "[traceability/citations:missing] @ $unknown"

# The numbered form of the retired ADRs is no identifier any more.
numbered="$(printf '%s-%04d' ADR 1)"
d="$(repo numbered-form)"
spec "$d" "**G-1** — it works."
mark "G-1 $numbered" > "$d/tests/t.txt"
expect fail "marker citing the numbered form" "$d" "[traceability/citations:malformed] @ $numbered"

d="$(repo superseded-adr)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "⚪ superseded by $(adr_id 2)"
adr "$d" 0002 "🟢 accepted"
mark "G-1 $(adr_id 1) $(adr_id 2)" > "$d/tests/t.txt"
expect fail "marker citing a superseded ADR" "$d" "[traceability/citations:inactive] @ $(adr_id 1)"

d="$(repo named-test)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "\`a_named_test_is_defined\` and \`a_setting_is_named\` decide it."
{ mark "$(adr_id 1)"; mark G-1; echo "    async fn a_named_test_is_defined() {}"; } > "$d/tests/t.rs"
printf 'struct C {\n    pub a_setting_is_named: u8,\n}\n' > "$d/tests/c.rs"
expect pass "an Enforcement naming a test and a setting that are defined" "$d"

d="$(repo named-test-missing)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "\`a_test_that_is_gone\` decides it."
{ mark "$(adr_id 1)"; mark G-1; echo "// fn a_test_that_is_gone() was renamed"; } > "$d/tests/t.rs"
echo "# a_test_that_is_gone = 1" > "$d/tests/c.toml"
echo "fn a_test_that_is_gone() {}" > "$d/tests/notes.md"
expect fail "an Enforcement naming a test no file defines, a comment or Markdown naming it" "$d" \
  "[traceability/named-tests:undefined]"

expect fail "the finding names the ADR's file and the line that names the test" "$d" \
  "docs/adr/$(adr_id 1).md:11: its Enforcement names 'a_test_that_is_gone'"

# A name before "in `<path>`", alone or in a run joined by ',' and 'and' over lines, is defined in
# that file; a tracked file whose path ends in '/<path>' is it.
d="$(repo named-test-in-its-file)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' \
  "- \`a_test_in_its_file\` in \`tests/t.rs\` decides it." \
  "- \`one_two_three_four\`, \`five_six_seven_eight\` and" \
  "  \`nine_ten_eleven_twelve\` in" \
  "  \`t.rs\` decide it too." \
  "- \`a_test_defined_twice\` in \`tests/c.rs\`.")"
{
  mark "$(adr_id 1)"; mark G-1
  printf 'fn %s() {}\n' a_test_in_its_file one_two_three_four five_six_seven_eight \
    nine_ten_eleven_twelve a_test_defined_twice
} > "$d/tests/t.rs"
echo "fn a_test_defined_twice() {}" > "$d/tests/c.rs"
expect pass "an Enforcement naming tests in the files that define them, a run over lines included" \
  "$d"

d="$(repo named-test-elsewhere)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' \
  "Review holds the rest." \
  "- \`a_test_in_another_file\` in \`tests/c.rs\` decides it.")"
{ mark "$(adr_id 1)"; mark G-1; echo "fn a_test_in_another_file() {}"; } > "$d/tests/t.rs"
echo "fn another_test_of_this_file() {}" > "$d/tests/c.rs"
expect fail "an Enforcement naming a test in a file that does not define it" "$d" \
  "[traceability/named-tests:elsewhere] @ a_test_in_another_file @ tests/c.rs"
expect fail "the finding names the line and the file that defines the test" "$d" \
  "docs/adr/$(adr_id 1).md:12: its Enforcement names 'a_test_in_another_file' in 'tests/c.rs', which does not define it; tests/t.rs does"

d="$(repo named-test-paragraph)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' "The test \`a_test_in_another_file\` in" "\`tests/c.rs\` decides it.")"
{ mark "$(adr_id 1)"; mark G-1; echo "fn a_test_in_another_file() {}"; } > "$d/tests/t.rs"
echo "fn another_test_of_this_file() {}" > "$d/tests/c.rs"
expect fail "a paragraph that breaks right after 'in' still names the file" "$d" \
  "[traceability/named-tests:elsewhere] @ a_test_in_another_file @ tests/c.rs"

d="$(repo named-test-run-elsewhere)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" \
  "\`one_two_three_four\` and \`five_six_seven_eight\` in \`tests/c.rs\` decide it."
{ mark "$(adr_id 1)"; mark G-1; echo "fn one_two_three_four() {}"; } > "$d/tests/t.rs"
echo "fn five_six_seven_eight() {}" > "$d/tests/c.rs"
expect fail "the first name of a run joined by 'and' is read in the run's file" "$d" \
  "[traceability/named-tests:elsewhere] @ one_two_three_four @ tests/c.rs"

# Only a run that ends in "in `<path>`" names a file: a name the prose separates from it, a word
# without an extension, and a file named elsewhere in the item are not read.
d="$(repo named-test-no-file)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' \
  "- \`one_two_three_four\` (clause 1), \`five_six_seven_eight\` in \`tests/c.rs\`." \
  "- \`nine_ten_eleven_twelve\` runs in \`tests/c.rs\`; in \`tests/c.rs\` too." \
  "- \`a_test_beside_a_word\` in \`tests\`.")"
{
  mark "$(adr_id 1)"; mark G-1
  printf 'fn %s() {}\n' one_two_three_four nine_ten_eleven_twelve a_test_beside_a_word
} > "$d/tests/t.rs"
echo "fn five_six_seven_eight() {}" > "$d/tests/c.rs"
expect pass "a name the text does not join to 'in \`<path>\`' is read in any file" "$d"

# A path, or a run of paths joined by ',' and 'and', then a colon places the names after it in
# the same list item in one of them; a path linked to its file is read by its link, and a directory
# holds what lies below it. A name followed by "(`<path>`)" is placed as by "in `<path>`".
d="$(repo named-test-listed)"
spec "$d" "**G-1** — it works."
mkdir -p "$d/src/deep"
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' \
  "- [\`c.rs\`](../../tests/c.rs#L1):" \
  "  \`one_two_three_four\`," \
  "  \`five_six_seven_eight\`." \
  "-" \
  "  \`a_test_in_no_list\` decides it." \
  "- In \`src/\` and [\`tests/t.rs\`](../../tests/t.rs):" \
  "  \`a_test_below_the_directory\` and \`a_test_in_the_second_file\`;" \
  "  \`nine_ten_eleven_twelve\` (\`tests/c.rs\`)." \
  "- \`tests/t.rs\`: \`a_test_in_the_second_file\`. Beside \`tests/c.rs\` stands" \
  "  \`a_test_after_another_path\`.")"
{
  mark "$(adr_id 1)"; mark G-1
  printf 'fn %s() {}\n' a_test_in_the_second_file a_test_in_no_list
} > "$d/tests/t.rs"
printf 'fn %s() {}\n' one_two_three_four five_six_seven_eight nine_ten_eleven_twelve \
  a_test_after_another_path > "$d/tests/c.rs"
echo "fn a_test_below_the_directory() {}" > "$d/src/deep/m.rs"
expect pass "names listed under the files that define them" "$d"

d="$(repo named-test-listed-elsewhere)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' \
  "Review holds the rest." \
  "- [\`c.rs\`](../../tests/c.rs):" \
  "  \`one_two_three_four\` and" \
  "  \`a_test_that_moved_away\`.")"
{ mark "$(adr_id 1)"; mark G-1; echo "fn a_test_that_moved_away() {}"; } > "$d/tests/t.rs"
echo "fn one_two_three_four() {}" > "$d/tests/c.rs"
expect fail "a name listed under a file that does not define it" "$d" \
  "docs/adr/$(adr_id 1).md:14: its Enforcement names 'a_test_that_moved_away' in 'tests/c.rs', which does not define it; tests/t.rs does"

d="$(repo named-test-parenthesised-elsewhere)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted" "$(printf '%s\n' \
  "Review holds the rest." \
  "- \`one_two_three_four\` and \`five_six_seven_eight\` (\`tests/c.rs\`) decide it.")"
{ mark "$(adr_id 1)"; mark G-1; echo "fn one_two_three_four() {}"; } > "$d/tests/t.rs"
echo "fn five_six_seven_eight() {}" > "$d/tests/c.rs"
expect fail "a name placed by (\`<path>\`) in a file that does not define it" "$d" \
  "[traceability/named-tests:elsewhere] @ one_two_three_four @ tests/c.rs"

d="$(repo named-test-proposed)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟡 proposed" "\`a_test_still_to_come\` will decide it."
mark G-1 > "$d/tests/t.rs"
expect pass "a proposed ADR may name a test still to come" "$d"

# --- cases: identifiers of the new form, read from the fixture table ----------------------

# Verifies: NUC-adrs-are-named-by-category
# The table's format and its notation are those of scripts/fixtures/check-docs-record.txt, with
# four fields, no check number, and the steps its header names.
TABLE="$ROOT/scripts/fixtures/check-traceability.txt"
# The table writes the ADR on the checks in its own notation, which no map moves; it stands for the
# identifier the check names, which must be a file of this tree.
checks_adr="$(sed -n 's/^CHECKS_ADR="\(.*\)"$/\1/p' "$CHECK")"
check "the check names the ADR on the checks by a file of this tree" test -f "$ROOT/docs/adr/$checks_adr.md"
n=0
while IFS= read -r line; do
  table_row "$line" "^(pass|fail) \\| " || continue
  n=$((n + 1))
  line="$(table_hyphens "${line//NUC:checks-are-bash/$checks_adr}")"
  IFS=$'\x1f' read -r want needle name tree <<< "${line// | /$'\x1f'}"
  d="$(repo "table-$n")"
  while IFS= read -r s; do
    read -r op id arg <<< "$s"
    case "$op" in
      spec) spec "$d" "${s#spec }" ;;
      adr)
        file="$id" status="🟢 accepted"
        [[ "$arg" == superseded:* ]] && status="⚪ superseded by ${arg#superseded:}"
        [[ "$arg" == proposed ]] && status="🟡 proposed"
        printf '# %s: decision\n\n- **Status:** %s\n\n## Enforcement\n\nReview only.\n' "$id" "$status" \
          > "$d/docs/adr/$file.md" ;;
      mark) mkdir -p "$(dirname "$d/$id")"; mark "${s#mark "$id" }" > "$d/$id" ;;
      file) mkdir -p "$(dirname "$d/$id")"; echo "text" > "$d/$id" ;;
      text) mkdir -p "$(dirname "$d/$id")"; arg="${s#text "$id" }"; printf '%s\n' "${arg// ⏎ /$'\n'}" > "$d/$id" ;;
      *) echo "fixture table: unknown step '$op'" >&2; exit 1 ;;
    esac
  done <<< "${tree//; /$'\n'}"
  git -C "${d:?}" add -A
  out="$(bash "$CHECK" --root "$d" 2>&1)"
  table_case "$name" "$want" "$needle" "$?" "$out"
done < "$TABLE"
((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }

d="$(repo markdown-not-counted)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted"
{ mark "$(adr_id 1)"; mark G-1; } > "$d/tests/notes.md"
expect fail "markers in Markdown do not count" "$d" "[traceability/coverage:uncited] @ $(adr_id 1)"

d="$(repo ignored-not-counted)"
spec "$d" "**G-1** — it works."
adr "$d" 0001 "🟢 accepted"
echo "build/" > "$d/.gitignore"
mkdir -p "$d/build"
{ mark "$(adr_id 1)"; mark G-1; } > "$d/build/t.txt"
expect fail "markers in gitignored files do not count" "$d" "[traceability/coverage:uncited] @ $(adr_id 1)"

# --- the template's own promise ------------------------------------------------------------
#
# The base ships each NUC- ADR with a citing test or an exemption, so a project whose base is
# accepted, as the human accepts it in the template, stays green while the setup proposes the
# project's own ADRs: those await the tests of the golden path, and a proposed one in the copy shows
# that they stay proposed.

if [[ -f "$ROOT/TEMPLATE-SETUP.md" ]]; then
  d="$work/template-accepted"
  mkdir -p "$d"
  while IFS= read -r -d '' rel; do
    [[ -f "$ROOT/$rel" ]] || continue
    mkdir -p "$d/$(dirname "$rel")"
    cp "$ROOT/$rel" "$d/$rel"
  done < <(git -C "$ROOT" ls-files --cached --others --exclude-standard -z)
  git -C "${d:?}" init -q
  # Assembled, so this file cites no ADR that does not exist here.
  category=OPS
  founding="$category-a-founding-decision"
  cat > "$d/docs/adr/$founding.md" <<ADR
# $founding: A founding decision of the project, proposed in setup step 4

- **Status:** 🟡 proposed
- **Date:** 2026-01-01
- **Deciders:** Fixture Owner
- **Applies to:** the code

## Enforcement

The golden path's test will cite this ADR.
ADR
  for f in "$d"/docs/adr/NUC-*.md; do
    sed 's/🟡 proposed/🟢 accepted/' "$f" > "$f.tmp" && mv "$f.tmp" "$f"
  done
  expect pass "the base, once accepted, passes while the setup proposes the project's ADRs" "$d"
fi

# --- summary -------------------------------------------------------------------------------

summary "Traceability self-test"
