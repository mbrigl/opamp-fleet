# shellcheck shell=bash
# Shared by the self-tests under scripts/ (scripts/test-*.sh), sourced as their first act: the
# self-test library of the template, .agents/lib/selftest.sh, and what this project adds to it.
#
# Usage, from scripts/test-<name>.sh:
#     # shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
#     source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"
#     ...
#     summary "<Name> self-test"

# shellcheck source=.agents/lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/../../.agents/lib/selftest.sh"

# A self-test runs the checks it tests as they run outside the checks job: the variable by which
# that job skips the checks that build the product is not passed on
# (OPS-product-checks-in-ci-workflow §2).
unset FLEET_GATE_SKIPS_PRODUCT

# declared <label> <program> <argument>... — whether nuc.toml of the repository under test declares
# a [[check]] with that label whose run is that program and those arguments, on one line, as nuc
# gate runs it.
declared() {
  local label="$1" run="" word
  shift
  for word in "$@"; do run+="${run:+, }\"$word\""; done
  grep -A1 -xF -- "label = \"$label\"" "$ROOT/nuc.toml" | grep -qxF -- "run = [$run]"
}
