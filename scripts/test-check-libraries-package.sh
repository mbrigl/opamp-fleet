#!/usr/bin/env bash
#
# Self-test of scripts/check-libraries-package.sh.
# Verifies: DEV-libraries-packaged-before-published NUC-checks-run-by-nuc
#
# The cases stand in the table scripts/fixtures/check-libraries-package.txt: each builds a
# throwaway git repository holding a workspace of small crates without a dependency outside it,
# so cargo packages them offline, runs the check with --package against it, and asserts the exit
# code, the rule key, and the manifest or the crate the finding names. Then the check without
# --package, the arguments it refuses, the table of nuc.toml that runs it, and the CI job that
# packages.
#
# Usage:
#     scripts/test-check-libraries-package.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
CHECK="$ROOT/scripts/check-libraries-package.sh"
TABLE="$ROOT/scripts/fixtures/check-libraries-package.txt"

# The fixtures name no crate of a registry; cargo reads no index for them.
export CARGO_NET_OFFLINE=true
# One target directory for every fixture, so a crate built once is not built again, and a cargo
# home of its own: the fixtures need nothing of the shared one, and its lock on the package cache
# would hold up the checks that run beside this self-test in nuc gate.
export CARGO_TARGET_DIR="$work/target" CARGO_HOME="$work/cargo-home"

# The package lines '%full' stands for.
full='publish = true
description = "A library"
license = "Apache-2.0"
repository = "https://example.invalid/fixture"'

# workspace <name> — an empty workspace in a fresh git repository, printed as its path.
workspace() {
  local dir="$work/$1"
  mkdir -p "$dir/crates"
  git -C "$dir" init -q
  cat > "$dir/Cargo.toml" <<'EOF'
[workspace]
resolver = "2"
members = ["crates/*"]

[workspace.package]
description = "A crate of the workspace"
license = "Apache-2.0"
repository = "https://example.invalid/fixture"
EOF
  echo "$dir"
}

# commit <workspace> — lock the workspace and commit it, as cargo packages a clean tree.
commit() {
  fixture "$1"
  cargo generate-lockfile --offline --manifest-path "$1/Cargo.toml" -q 2>/dev/null
  git -C "$1" add -A
  git -C "$1" -c user.name=fixture -c user.email=fixture@example.invalid commit -qm fixture
}

# --- cases of the table ----------------------------------------------------------------------

n=0
while IFS= read -r line; do
  table_row "$line" "^(pass|fail) \\| " || continue
  n=$((n + 1))
  IFS=$'\x1f' read -r want field name tree <<< "${line// | /$'\x1f'}"
  d="$(workspace "table-$n")"
  while IFS= read -r step; do
    read -r op id _ <<< "$step"
    text="${step#"$op $id"}" text="${text# }"
    text="${text//%full/$full}" text="${text// ⏎ /$'\n'}"
    case "$op" in
      lib)
        mkdir -p "$d/crates/$id/src"
        printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n%s\n' "$id" "$text" \
          > "$d/crates/$id/Cargo.toml"
        echo 'pub fn one() -> u8 { 1 }' > "$d/crates/$id/src/lib.rs" ;;
      dep)
        printf '\n[dependencies]\n%s\n' "$text" >> "$d/crates/$id/Cargo.toml" ;;
      text)
        mkdir -p "$(dirname "$d/$id")"
        printf '%s\n' "$text" > "$d/$id" ;;
      *) echo "fixture table: unknown step '$step'" >&2; exit 2 ;;
    esac
  done <<< "${tree// ;; /$'\n'}"
  commit "$d"
  out="$(bash "$CHECK" --root "$d" --package 2>&1)"
  table_case "$name" "$want" "$field" "$?" "$out"
done < "$TABLE"
((n > 0)) || { echo "FAIL: no case read from $TABLE" >&2; failed=$((failed + 1)); }

# --- cases: without --package ----------------------------------------------------------------

d="$(workspace metadata-only)"
mkdir -p "$d/crates/lib-a/src"
printf '[package]\nname = "lib-a"\nversion = "0.1.0"\nedition = "2021"\n%s\ninclude = ["src/lib.rs"]\n' \
  "$full" > "$d/crates/lib-a/Cargo.toml"
echo 'mod more;' > "$d/crates/lib-a/src/lib.rs"
commit "$d"
out="$(bash "$CHECK" --root "$d" 2>&1)"
check "without --package, a library that does not package passes on its metadata" \
  test $? -eq 0
check "without --package, the check says the packaging runs in CI" \
  output_holds "$out" "the packaging runs in CI"

# --- cases: the arguments and the runner -----------------------------------------------------

check "an argument it does not read exits 2" \
  bash -c '"$@" >/dev/null 2>&1; test $? -eq 2' _ bash "$CHECK" --root "$d" --other
check "nuc.toml declares the self-test" \
  declared "Libraries package self-test" bash scripts/test-check-libraries-package.sh
check "nuc.toml declares the check, the metadata alone" \
  declared "Libraries package" bash scripts/check-libraries-package.sh
check "a CI job packages the libraries" \
  grep -qE '^[[:space:]]+run: bash scripts/check-libraries-package\.sh --package$' \
  "$ROOT/.github/workflows/ci.yml"

summary "Libraries package self-test"
