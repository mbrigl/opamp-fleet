#!/usr/bin/env bash
#
# Self-test of scripts/check-glibc-floor.sh.
#
# Each case hands the check binaries whose dynamic symbol table a stand-in 'objdump' prints from a
# fixture, and asserts the exit code and, for a failing case, the version the message names. The
# versions compare as versions, so GLIBC_2.3 is below the floor and GLIBC_2.29 above it, and a
# binary that names no glibc version fails.
#
# Inputs: scripts/check-glibc-floor.sh scripts/lib/
#
# Usage:
#     scripts/test-check-glibc-floor.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
# The copies here run outside any run of the gate, so none waits for its builds.
unset NUC_GATE_LOCK_HOLDER CHECK_ALL_LOCK_HOLDER

CHECK="$ROOT/scripts/check-glibc-floor.sh"

# The stand-in prints the fixture named like the binary it is asked about, '<binary>.syms'.
mkdir -p "$work/bin"
cat > "$work/bin/objdump" <<'STUB'
#!/usr/bin/env bash
[[ "$1" == -T ]] || exit 9
cat "$2.syms"
STUB
chmod +x "$work/bin/objdump"

# binary <name> <version>... — a binary whose symbols carry these versions, printed as its path.
binary() {
  local path="$work/$1" v
  shift
  : > "$path"
  {
    echo "$path:     file format elf64-x86-64"
    echo
    echo "DYNAMIC SYMBOL TABLE:"
    for v in "$@"; do
      printf '0000000000000000      DF *UND*  0000000000000000 (%s) some_symbol\n' "$v"
    done
  } > "$path.syms"
  echo "$path"
}

# expect <pass|fail|usage> <name> [needle] <binary>... — run the check on the binaries; a failing
# case must name the needle.
expect() {
  local want="$1" name="$2" needle="$3" out rc ok=0
  shift 3
  out="$(PATH="$work/bin:$PATH" bash "$CHECK" "$@" 2>&1)"; rc=$?
  case "$want" in
    pass) ((rc == 0)) && ok=1 ;;
    fail) ((rc == 1)) && [[ "$out" == *"$needle"* ]] && ok=1 ;;
    usage) ((rc == 2)) && [[ "$out" == *"$needle"* ]] && ok=1 ;;
  esac
  check "$name" test "$ok" -eq 1
  ((ok)) || while IFS= read -r l; do printf '    %s\n' "$l"; done <<< "$out" >&2
}

expect pass "a binary at the floor" "" \
  "$(binary at GLIBC_2.2.5 GLIBC_2.17 GLIBC_2.28 GLIBC_PRIVATE)"
expect pass "GLIBC_2.3 is below the floor, compared as a version" "" "$(binary old GLIBC_2.3)"
expect fail "a binary one version above the floor" "asks for GLIBC_2.29" \
  "$(binary above GLIBC_2.2.5 GLIBC_2.29)"
expect fail "a plain build's GLIBC_2.34" "asks for GLIBC_2.34" \
  "$(binary plain GLIBC_2.17 GLIBC_2.34 GLIBC_2.28)"
expect fail "a binary that names no glibc version" "asks for no glibc" "$(binary none)"
expect fail "the second of two binaries above the floor" "second asks for GLIBC_2.30" \
  "$(binary first GLIBC_2.28)" "$(binary second GLIBC_2.30)"
expect usage "an option it does not read" "unknown argument '--verbose'" --verbose

summary "glibc floor check self-test"
