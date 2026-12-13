#!/usr/bin/env bash
#
# Self-test of scripts/check-moved-paths.sh.
#
# Each case builds a throwaway git repository under a temporary directory with a crate in a base
# commit, applies a change as a later commit, runs the check against the pair, and asserts the
# exit code and the line a reader would meet: a change that moves nothing passes without reading
# a string; a moved module's old file path, its path within the crate, and its module path in a
# Rust string or a script fail, named by file and line; the new path, a comment, code outside a
# string, a word or a cast that only spells the old module, a dot of the old path taken literally,
# and an old path written anew pass.
# Last, an argument the check does not read, and the lines of scripts/check-all.sh and
# .github/workflows/checks.yml that run it.
#
# Inputs: scripts/check-moved-paths.sh scripts/lib/ scripts/check-all.sh .github/workflows/checks.yml
#
# Usage:
#     scripts/test-check-moved-paths.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-moved-paths.sh"

# commit <dir> <message> — stage everything and commit with a fixed identity.
commit() {
  fixture "$1"
  git -C "${1:?}" add -A
  git -C "${1:?}" -c user.name=fixture -c user.email=fixture@example.invalid commit -q -m "$2"
}

# repo <name> — a repository whose base commit, a crate fleet-x with the module win32 and a
# script, is tagged 'base', printed as its path.
repo() {
  local dir="$work/$1"
  mkdir -p "$dir/crates/fleet-x/src" "$dir/scripts"
  git -C "${dir:?}" init -q -b main
  printf '[package]\nname = "fleet-x"\n' > "$dir/crates/fleet-x/Cargo.toml"
  printf 'mod win32;\n' > "$dir/crates/fleet-x/src/lib.rs"
  # Thirty lines, so that git pairs the moved file with its old path after a case adds to it.
  printf 'pub fn lock%s() {}\n' {1..30} > "$dir/crates/fleet-x/src/win32.rs"
  printf '#!/usr/bin/env bash\ntrue\n' > "$dir/scripts/run.sh"
  commit "$dir" "base"
  git -C "${dir:?}" tag base
  echo "$dir"
}

# move <dir> — move win32 under platform/, as the change of each case does.
move() {
  fixture "$1"
  mkdir -p "$1/crates/fleet-x/src/platform"
  git -C "${1:?}" mv crates/fleet-x/src/win32.rs crates/fleet-x/src/platform/win32.rs
  printf 'mod platform;\n' > "$1/crates/fleet-x/src/lib.rs"
  printf 'pub mod win32;\n' > "$1/crates/fleet-x/src/platform.rs"
}

# expect <exit code> <name> <dir> <needle> — run the check in the repository against 'base'; the
# output must contain the needle.
expect() {
  local want="$1" name="$2" dir="$3" needle="$4" out rc
  fixture "$dir"
  out="$(bash "$CHECK" --root "$dir" base 2>&1)"; rc=$?
  if [[ $rc -eq "$want" && "$out" == *"$needle"* ]]; then
    passed=$((passed + 1))
    return
  fi
  failed=$((failed + 1))
  echo "FAIL: $name (expected exit $want with \"$needle\", got exit $rc)" >&2
  while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

# --- cases -----------------------------------------------------------------------------------

d="$(repo nothing-moved)"
printf 'const P: &str = "win32::tests::lock";\n' >> "$d/crates/fleet-x/src/lib.rs"
commit "$d" "a string, no move"
expect 0 "a change that moves nothing passes without reading strings" "$d" "no Rust file moved"

d="$(repo stale)"
move "$d"
cat >> "$d/crates/fleet-x/src/platform/win32.rs" <<'EOF'
const TEST: &str = "win32::tests::lock";
const FILE: &str = "crates/fleet-x/src/win32.rs";
const WITHIN: &str = "see src/win32.rs";
const NAMED: &str = "fleet_x::win32";
EOF
printf 'cargo test -p fleet-x -- --exact win32::tests::lock\n' >> "$d/scripts/run.sh"
mkdir -p "$d/crates/fleet-y/src"
printf 'const OTHER: &str = "fleet_x::win32::lock";\n' > "$d/crates/fleet-y/src/lib.rs"
commit "$d" "the move, with strings left behind"
expect 1 "a test's module path in a Rust string fails, named by file and line" "$d" \
  "crates/fleet-x/src/platform/win32.rs:31: names crates/fleet-x/src/win32.rs, moved to crates/fleet-x/src/platform/win32.rs"
expect 1 "the old file path fails" "$d" "crates/fleet-x/src/platform/win32.rs:32:"
expect 1 "the old path within the crate fails" "$d" "crates/fleet-x/src/platform/win32.rs:33:"
expect 1 "the module path after the crate's name fails" "$d" "crates/fleet-x/src/platform/win32.rs:34:"
expect 1 "a test filter in a script fails" "$d" "scripts/run.sh:3:"
expect 1 "the module path after the crate's name in another crate fails" "$d" \
  "crates/fleet-y/src/lib.rs:1:"
expect 1 "the stale lines are counted" "$d" "6 line(s) name the old path"

d="$(repo fresh)"
move "$d"
cat >> "$d/crates/fleet-x/src/platform/win32.rs" <<'EOF'
const TEST: &str = "platform::win32::tests::lock";
const PATH: &str = "crates/fleet-x/src/platform/win32.rs";
// The old "win32::tests::lock" and crates/fleet-x/src/win32.rs, in a comment.
fn f() { let _ = win32::tests::lock; }
const WORD: &str = "the win32 API, a cast labels::text, a filter win32::";
const DOT: &str = "crates/fleet-x/src/win32Xrs"; // crates/fleet-x/src/win32.rs
EOF
printf '# win32::tests::lock in a comment\ncargo test -- platform::win32::tests::lock\n' \
  >> "$d/scripts/run.sh"
commit "$d" "the move, with the new paths"
expect 0 "the new path, a comment, code, a word, a cast, a short filter and a dot taken literally \
pass" "$d" \
  "1 Rust file(s) moved, no string names an old path"

d="$(repo written-anew)"
move "$d"
printf 'pub fn again() {}\n' > "$d/crates/fleet-x/src/win32.rs"
printf 'const P: &str = "win32::tests::again";\n' >> "$d/crates/fleet-x/src/win32.rs"
commit "$d" "the move, and a new module at the old path"
expect 0 "an old path the head has anew is not searched" "$d" "no Rust file moved"

d="$(repo extra-argument)"
out="$(bash "$CHECK" --root "$d" base HEAD extra 2>&1)"; rc=$?
check "an argument the check does not read exits 2" test "$rc" -eq 2

check "check-all.sh runs the check" \
  grep -qx -- 'run "Moved paths" scripts/check-moved-paths.sh' "$ROOT/scripts/check-all.sh"
check "check-all.sh runs the self-test" \
  grep -qx -- 'run "Moved paths self-test" scripts/test-check-moved-paths.sh' \
  "$ROOT/scripts/check-all.sh"
# shellcheck disable=SC2016 # the step's "$BASE" is the text the workflow holds, not expanded here
check "checks.yml runs the check against the base" \
  grep -qx -- '        run: bash scripts/check-moved-paths.sh "$BASE"' \
  "$ROOT/.github/workflows/checks.yml"

# --- summary ---------------------------------------------------------------------------------

summary "Moved paths self-test"
