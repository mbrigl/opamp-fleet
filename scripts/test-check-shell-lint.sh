#!/usr/bin/env bash
#
# Self-test of scripts/check-shell-lint.sh.
#
# Each case builds a throwaway git repository under a temporary directory with a copy of the check
# and of scripts/lib/, adds scripts, runs the check, and asserts its exit code and, for a failing
# case, the file it names. The cases assert:
#
#   - a clean repository passes;
#   - a finding in a script under scripts/ fails and names the file, and so does one in a
#     packaging/linux/ maintainer script without an extension, held to POSIX sh;
#   - a .conf file under packaging/linux/ and a script git ignores are not linted;
#   - a root that is no git repository fails, and an argument the check does not read exits 2.
#
# Inputs: scripts/check-shell-lint.sh scripts/lib/ .agents/lib/
#
# Usage:
#     scripts/test-check-shell-lint.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"

if ! command -v shellcheck > /dev/null 2>&1; then
  echo "Shell lint self-test FAILED: shellcheck is not on PATH." >&2
  exit 1
fi

# repo <name> — a fixture with the check, its libraries and one clean script, printed as its path.
repo() {
  local d="$work/$1"
  mkdir -p "$d/scripts/lib" "$d/packaging/linux"
  cp "$ROOT/scripts/check-shell-lint.sh" "$d/scripts/"
  cp "$ROOT/scripts/lib/"*.sh "$d/scripts/lib/"
  mkdir -p "$d/.agents/lib"
  cp "$ROOT/.agents/lib/"*.sh "$d/.agents/lib/"
  printf '%s\n' '#!/usr/bin/env bash' 'echo "clean"' > "$d/scripts/clean.sh"
  git -C "$d" init -q -b main
  echo "$d"
}

out=""
rc=0
# run <dir> [<argument>...] — run the fixture's copy of the check on itself.
run() {
  local d="$1"
  shift
  out="$(bash "$d/scripts/check-shell-lint.sh" "$@" 2>&1)"
  rc=$?
}

d="$(repo clean)"
run "$d"
check "a clean repository passes" test "$rc" -eq 0
check "the clean run counts its scripts" grep -qF "scripts)." <<< "$out"

d="$(repo script)"
# shellcheck disable=SC2016 # the fixture's script holds its own "$1"
printf '%s\n' '#!/usr/bin/env bash' 'echo $1' > "$d/scripts/bad.sh"
run "$d"
check "a finding in a script fails" test "$rc" -eq 1
check "the finding names the script" grep -qF "scripts/bad.sh" <<< "$out"

d="$(repo postinst)"
# shellcheck disable=SC2016 # the fixture's script holds its own "$1"
printf '%s\n' '#!/bin/sh' 'set -e' 'if [[ -n "$1" ]]; then echo one; fi' > "$d/packaging/linux/postinst"
run "$d"
check "a maintainer script without an extension is linted as POSIX sh" test "$rc" -eq 1
check "the finding names the maintainer script" grep -qF "packaging/linux/postinst" <<< "$out"

d="$(repo data)"
printf '%s\n' 'u fleet - "Fleet" /var/lib/fleet' > "$d/packaging/linux/fleet.conf"
printf '%s\n' 'scratch/' > "$d/.gitignore"
mkdir -p "$d/scratch"
# shellcheck disable=SC2016 # the fixture's script holds its own "$1"
printf '%s\n' '#!/usr/bin/env bash' 'echo $1' > "$d/scratch/ignored.sh"
run "$d"
check "a .conf file and an ignored script are not linted" test "$rc" -eq 0

d="$work/no-git"
mkdir -p "$d/scripts/lib"
cp "$ROOT/scripts/check-shell-lint.sh" "$d/scripts/"
cp "$ROOT/scripts/lib/"*.sh "$d/scripts/lib/"
mkdir -p "$d/.agents/lib"
cp "$ROOT/.agents/lib/"*.sh "$d/.agents/lib/"
run "$d"
check "a root that is no git repository fails" test "$rc" -eq 1

run "$(repo argument)" --verbose
check "an argument the check does not read exits 2" test "$rc" -eq 2

summary "Shell lint self-test"
