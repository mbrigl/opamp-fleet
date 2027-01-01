#!/usr/bin/env bash
#
# Self-test of scripts/check-staged.sh.
#
# Each case builds a throwaway git repository under a temporary directory: a copy of the check, of
# the check it runs and of scripts/lib/, a ROLES table of two crates, and a first commit. It
# stages a change, runs the check, and asserts the exit code and, for a failing case, the line it
# names. A change left unstaged is not read.
#
# Usage:
#     scripts/test-check-staged.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"

# repo <name> — a fixture with one commit, printed as its path.
repo() {
  local d="$work/$1"
  mkdir -p "$d/scripts/lib" "$d/crates/fleet-protocol/tests" "$d/crates/fleet-protocol/src" \
    "$d/crates/other/src" "$d/docs/manual" "$d/docs/adr"
  cp "$ROOT/scripts/check-staged.sh" "$ROOT/scripts/check-manual.sh" "$d/scripts/"
  cp "$ROOT/scripts/lib/"*.sh "$d/scripts/lib/"
  mkdir -p "$d/scripts/lib"
  cp "$ROOT/scripts/lib/"{bash,root,selftest}.sh "$d/scripts/lib/"
  printf '%s\n' 'const ROLES: &[(&str, &[(&str, Role)])] = &[' '    (' '        "fleet-protocol",' \
    '        &[' '            ("", Root),' '            ("stores", Core),' '        ],' '    ),' \
    '];' > "$d/crates/fleet-protocol/tests/dependency_direction.rs"
  echo "pub mod stores;" > "$d/crates/fleet-protocol/src/lib.rs"
  echo "// The stores." > "$d/crates/fleet-protocol/src/stores.rs"
  echo "# Manual" > "$d/docs/manual/README.md"
  echo "# Decisions" > "$d/docs/adr/README.md"
  git -C "$d" init -q -b main
  git -C "$d" add -A
  git -C "$d" -c user.name=t -c user.email=t@localhost commit -q -m first
  echo "$d"
}

# role <dir> <module> <role> — writes a role for the module into the fixture's ROLES, after
# 'stores', without staging it.
role() {
  local file="$1/crates/fleet-protocol/tests/dependency_direction.rs"
  sed "s/(\"stores\", Core),/(\"stores\", Core),\\n            (\"$2\", $3),/" "$file" > "$file.tmp" \
    && cat "$file.tmp" > "$file" && rm "$file.tmp"
}

# expect <pass|fail> <name> <dir> [needle] — run the check; a failing case must name the needle.
expect() {
  local want="$1" name="$2" dir="$3" needle="${4:-}" out rc ok=0
  fixture "$dir"
  out="$(bash "$dir/scripts/check-staged.sh" 2>&1)"; rc=$?
  if [[ "$want" == pass ]]; then
    ((rc == 0)) && ok=1
  else
    ((rc == 1)) && [[ "$out" == *"$needle"* ]] && ok=1
  fi
  check "$name" test "$ok" -eq 1
  ((ok)) || while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

d="$(repo nothing)"
expect pass "nothing staged" "$d"

d="$(repo manual)"
echo "See SEC-audit-records-chained for why." >> "$d/docs/manual/README.md"
git -C "$d" add -A
expect fail "a staged manual that cites an ADR" "$d" "docs/manual/README.md:2"

d="$(repo no-role)"
echo "// The ports." > "$d/crates/fleet-protocol/src/ports.rs"
mkdir -p "$d/crates/fleet-protocol/src/deep"
echo "// Deep." > "$d/crates/fleet-protocol/src/deep/mod.rs"
git -C "$d" add -A
expect fail "a new module without its role" "$d" \
  "crates/fleet-protocol/src/ports.rs: the module 'ports' of fleet-protocol has no role"
expect fail "a new directory module without its role" "$d" \
  "crates/fleet-protocol/src/deep/mod.rs: the module 'deep' of fleet-protocol has no role"

d="$(repo role)"
mkdir -p "$d/crates/fleet-protocol/src/stores"
echo "// The files." > "$d/crates/fleet-protocol/src/stores/fs.rs"
echo "// Another crate's." > "$d/crates/other/src/lib.rs"
role "$d" stores::fs Adapter
git -C "$d" add -A
expect pass "a new module whose role is staged with it, and a crate ROLES does not list" "$d"

d="$(repo role-unstaged)"
echo "// The ports." > "$d/crates/fleet-protocol/src/ports.rs"
git -C "$d" add -A
role "$d" ports Core
expect fail "a role written but not staged is not read" "$d" "the module 'ports' of fleet-protocol"

summary "Staged checks self-test"
