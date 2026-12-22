# shellcheck shell=bash
# The tests that skip for want of a store record themselves, one line '<store><TAB><test>' each, in
# the file FLEET_TEST_SKIPPED names (fleet_server::test_support::skipped). A test the harness passes
# says nothing it skipped, so the runner reads the file: scripts/check-rust.sh prints how many of
# each store's tests skipped, and scripts/check-store.sh fails naming each that skipped although
# its store is named.
# Sourced by scripts/check-rust.sh and scripts/check-store.sh.

# store_skips_file — exports FLEET_TEST_SKIPPED, a new empty file, for the caller to remove.
store_skips_file() {
  FLEET_TEST_SKIPPED="$(mktemp)"
  export FLEET_TEST_SKIPPED
}

# store_skips_count <file> — prints how many tests of each store skipped, where any did.
store_skips_count() {
  local store n
  for store in s3 postgres; do
    n="$(grep -c "^$store"$'\t' "$1" || true)"
    ((n)) || continue
    echo "$n test$( ((n == 1)) || echo s) of the $store store skipped, as no $store store is named here;" \
      "scripts/check-store.sh $store runs them against one."
  done
}

# store_skipped <file> <store> — returns 0, naming each, when a test of <store> skipped.
store_skipped() {
  local tests
  tests="$(grep "^$2"$'\t' "$1" | cut -f2 | sort -u || true)"
  [[ -n "$tests" ]] || return 1
  echo "these tests of the $2 store skipped although it is named:" >&2
  while IFS= read -r test; do echo "  - $test"; done <<< "$tests" >&2
  return 0
}
