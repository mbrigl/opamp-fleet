#!/usr/bin/env bash
#
# Self-test of scripts/check-named-test-markers.sh. Verifies: NUC-decisions-cite-tests
#
# Each case builds a throwaway git repository under a temporary directory: ADRs whose Enforcement
# names tests, and a Rust file that defines them. It runs the check against it, and asserts the
# exit code and, for a failing case, the record and the test the finding names. The marker text
# and the ADR identifiers inside the fixtures are assembled, never written literally, so that the
# traceability check does not read this script's fixtures as citations. Last, the two lines of
# scripts/check-all.sh that run the check.
#
# Inputs: scripts/check-named-test-markers.sh scripts/lib/ scripts/check-all.sh
#
# Usage:
#     scripts/test-check-named-test-markers.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-named-test-markers.sh"

KEY="traceability/named-test-markers:unmarked"

# mark <ids...> — the marker for the given identifiers.
mark() { printf 'Verifies: %s\n' "$*"; }

# adr_id <n> — the identifier SEC-decision-<n>, assembled so that this file carries no literal one.
adr_id() { printf '%s-decision-%s' SEC "$1"; }

# repo <name> — create an empty fixture repository and print its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/docs/adr" "$dir/src"
  git -C "${dir:?}" init -q
  echo "$dir"
}

# adr <dir> <number> <status emoji + word> <names...> — write one ADR whose Enforcement names
# each name in backticks.
adr() {
  local dir="$1" n="$2" status="$3" name
  shift 3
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
    for name in "$@"; do echo "- \`$name\` decides it."; done
  } > "$dir/docs/adr/$(adr_id "$n").md"
}

# expect <pass|fail> <name> <dir> [needle] — run the check; a needle is read as output_holds reads
# it.
expect() {
  local want="$1" name="$2" dir="$3" needle="${4:-}"
  local out rc
  fixture "$dir"
  git -C "$dir" add -A
  out="$(bash "$CHECK" --root "$dir" 2>&1)"; rc=$?
  if output_holds "$out" "$needle" && [[ ( "$want" == "pass" && $rc -eq 0 ) || ( "$want" == "fail" && $rc -ne 0 ) ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected $want${needle:+ with needle \"$needle\"}, exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

T=a_named_test_is_held_to_its_mark

# --- cases: the marker -----------------------------------------------------------------------

d="$(repo marked)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// What it decides.\n/// %s\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 1)")" "$T" > "$d/src/lib.rs"
expect pass "a named test with its record's marker" "$d"

d="$(repo unmarked)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// What it decides.\n#[test]\nfn %s() {}\n' "$T" > "$d/src/lib.rs"
expect fail "a named test without a marker" "$d" "[$KEY] @ $(adr_id 1) @ $T @ src/lib.rs:3"

d="$(repo other-record)"
adr "$d" 1 "🟢 accepted" "$T"
adr "$d" 2 "🟢 accepted"
printf '/// %s\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 2)")" "$T" > "$d/src/lib.rs"
expect fail "a named test with another record's marker only" "$d" "[$KEY] @ $(adr_id 1) @ $T"

d="$(repo prefix)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// %s\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 1)0")" "$T" > "$d/src/lib.rs"
expect fail "a marker citing a longer identifier is no citation" "$d" "[$KEY] @ $(adr_id 1) @ $T"

d="$(repo comma-list)"
adr "$d" 1 "🟢 accepted" "$T"
printf '    // %s\n    #[tokio::test(flavor = "multi_thread")]\n    async fn %s() {}\n' \
  "$(mark "$(adr_id 2), G-1, $(adr_id 1)")" "$T" > "$d/src/lib.rs"
expect pass "a comment marker that lists the record among others, above an indented async test" "$d"

d="$(repo attributes-between)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// %s\n#[cfg_attr(\n    windows,\n    ignore = "not here"\n)]\n#[test]\npub(crate) fn %s() {}\n' \
  "$(mark "$(adr_id 1)")" "$T" > "$d/src/lib.rs"
expect pass "a marker above a multi-line attribute" "$d"

d="$(repo bracket-in-string)"
adr "$d" 1 "🟢 accepted" "$T"
printf '#[should_panic(expected = "index [")]\n#[test]\nfn first_test_of_the_file() {}\n\n#[test]\nfn %s() {}\n' \
  "$T" > "$d/src/lib.rs"
expect fail "a bracket inside an attribute's string does not hide a later test" "$d" "[$KEY] @ $(adr_id 1) @ $T @ src/lib.rs:6"

d="$(repo blank-line)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// %s\n\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 1)")" "$T" > "$d/src/lib.rs"
expect fail "a marker parted from the test by a blank line" "$d" "[$KEY] @ $(adr_id 1) @ $T"

d="$(repo item-before)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// %s\nconst X: u8 = 1;\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 1)")" "$T" > "$d/src/lib.rs"
expect fail "a marker of the item before" "$d" "[$KEY] @ $(adr_id 1) @ $T"

d="$(repo marker-in-body)"
adr "$d" 1 "🟢 accepted" "$T"
printf '#[test]\nfn %s() {\n    // %s\n}\n' "$T" "$(mark "$(adr_id 1)")" > "$d/src/lib.rs"
expect fail "a marker inside the body" "$d" "[$KEY] @ $(adr_id 1) @ $T"

# --- cases: which records, which functions ---------------------------------------------------

for status in "🟡 proposed" "⚪ superseded by another" "🔴 rejected"; do
  word="${status#* }" word="${word%% *}"
  d="$(repo "inactive-$word")"
  adr "$d" 1 "$status" "$T"
  printf '#[test]\nfn %s() {}\n' "$T" > "$d/src/lib.rs"
  expect pass "a $word record's names are not read" "$d"
done

d="$(repo short-name)"
adr "$d" 1 "🟢 accepted" "too_short_name"
printf '#[test]\nfn too_short_name() {}\n' > "$d/src/lib.rs"
expect pass "a name of fewer than four words is not read" "$d"

d="$(repo no-test)"
adr "$d" 1 "🟢 accepted" "$T"
printf '/// A helper.\n#[cfg(unix)]\nfn %s() {}\n' "$T" > "$d/src/lib.rs"
expect pass "a named function that is no test is not held" "$d"

d="$(repo two-records)"
adr "$d" 1 "🟢 accepted" "$T"
adr "$d" 2 "🟢 accepted" "$T"
printf '/// %s\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 1)")" "$T" > "$d/src/lib.rs"
expect fail "a test two records name carries both markers" "$d" "[$KEY] @ $(adr_id 2) @ $T"

d="$(repo two-definitions)"
adr "$d" 1 "🟢 accepted" "$T"
mkdir -p "$d/tests"
printf '/// %s\n#[test]\nfn %s() {}\n' "$(mark "$(adr_id 1)")" "$T" > "$d/src/lib.rs"
printf '\n#[test]\nfn %s() {}\n' "$T" > "$d/tests/other.rs"
expect fail "each definition that is a test carries the marker" "$d" "[$KEY] @ $(adr_id 1) @ $T @ tests/other.rs:3"

d="$(repo ignored-file)"
adr "$d" 1 "🟢 accepted" "$T"
echo "target/" > "$d/.gitignore"
mkdir -p "$d/target"
printf '#[test]\nfn %s() {}\n' "$T" > "$d/target/copy.rs"
: > "$d/src/lib.rs"
expect pass "a file git ignores is not read" "$d"

# --- cases: a macro that makes tests ---------------------------------------------------------

# macro_file <marker line or empty> — a file with a macro that wraps a helper into tests.
# shellcheck disable=SC2016 # the dollars are the macro's, not the shell's
macro_file() {
  printf 'macro_rules! both {\n    ($name:ident) => {\n        mod $name {\n'
  printf '            #[tokio::test]\n            async fn local() {}\n        }\n    };\n}\n\n'
  printf '/// A case run twice.\n%s#[cfg(unix)]\nasync fn %s(via: u8) {}\nboth!(\n    #[cfg(unix)]\n    %s\n);\n' \
    "$1" "$T" "$T"
}

d="$(repo macro-unmarked)"
adr "$d" 1 "🟢 accepted" "$T"
macro_file "" > "$d/src/lib.rs"
expect fail "a helper a macro turns into tests is a test" "$d" "[$KEY] @ $(adr_id 1) @ $T @ src/lib.rs:12"

d="$(repo macro-marked)"
adr "$d" 1 "🟢 accepted" "$T"
macro_file "/// $(mark "$(adr_id 1)")"$'\n' > "$d/src/lib.rs"
expect pass "a helper a macro turns into tests, with its marker" "$d"

d="$(repo macro-no-test)"
adr "$d" 1 "🟢 accepted" "$T"
# shellcheck disable=SC2016 # the dollars are the macro's, not the shell's
printf 'macro_rules! wrap {\n    ($name:ident) => {\n        fn x() { $name(); }\n    };\n}\nfn %s() {}\nwrap!(%s);\n' \
  "$T" "$T" > "$d/src/lib.rs"
expect pass "a function passed to a macro that makes no test is not held" "$d"

# --- cases: the runner -----------------------------------------------------------------------

check "check-all.sh runs the check" \
  grep -qx -- 'run "Named test markers" scripts/check-named-test-markers.sh' "$ROOT/scripts/check-all.sh"
check "check-all.sh runs the self-test" \
  grep -qx -- 'run "Named test markers self-test" scripts/test-check-named-test-markers.sh' \
  "$ROOT/scripts/check-all.sh"

# --- summary -------------------------------------------------------------------------------

summary "Named test markers self-test"
