#!/usr/bin/env bash
#
# Runs the interop scenarios against the two oracles of API-protocol-checked-by-two-oracles: both
# ends against opamp-go, on both transports, and the Supervisor Endpoint against a released
# otelcol-contrib with its opampextension (API-protocol-checked-by-two-oracles §9). Each part
# builds its test first, so that a compile failure does not read as an interop failure, and then
# runs it. The 'interop' job of .github/workflows/interop.yml runs it on a schedule;
# interop/README.md says what the opamp-go part covers and how a red run is triaged.
#
# The opamp-go part formats and vets the Go harness under interop/ first. Without a Go toolchain,
# which nothing else here needs, it says so and skips, except in a CI run (CI=true), where it
# fails. The Collector part runs the otelcol-contrib that OTELCOL_CONTRIB names, or the first on
# the PATH, and skips or fails the same way without one
# (API-protocol-checked-by-two-oracles §21); scripts/lib/otelcol.sh pins it.
#
# Needs the Rust toolchain of rust-toolchain.toml, Go as interop/go.mod names it, and the
# otelcol-contrib scripts/lib/otelcol.sh pins.
#
# Usage:
#     scripts/check-interop.sh [--root <dir>]
# Exit code 0 when everything passes; the first failing command ends the run.
# It exits 2 on an argument it does not read or a root that is no directory.

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-interop.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

log="$(mktemp)"
trap 'rm -f "$log"' EXIT

# expect_one <test> — fails unless the run logged in "$log" passed exactly one test: a renamed test
# would leave a filter matching nothing, and a run of none passes.
expect_one() {
  if ! grep -q '^test result: ok\. 1 passed;' "$log"; then
    echo "the run did not run exactly its one test, $1" >&2
    exit 1
  fi
}

opamp_go() {
  if ! command -v go >/dev/null; then
    if [[ "${CI:-}" == "true" ]]; then
      echo "ERROR: go not found in a CI run (interop/go.mod names the version)." >&2
      exit 1
    fi
    echo "Skipped: no Go toolchain (interop/go.mod names the version)."
    return 0
  fi

  unformatted="$(cd interop && gofmt -l .)"
  [[ -z "$unformatted" ]] || { echo "gofmt would change:" >&2; echo "$unformatted" >&2; exit 1; }
  (cd interop && go vet ./...)

  echo "Building the interop test"
  cargo test -p fleet-agent --test interop_opamp_go --locked --no-run
  echo "Running both ends against opamp-go"
  cargo test -p fleet-agent --test interop_opamp_go --locked -- --ignored --nocapture --test-threads=1
  # Once more with the release artifacts' feature: the Server serves its ML-DSA chain beside the
  # classical one, and opamp-go still connects over the classical chain
  # (SEC-agent-plane-ml-dsa-chains §9).
  pq_features="fleet-agent/post-quantum,fleet-server/post-quantum"
  echo "Building the interop test with post-quantum"
  cargo test -p fleet-agent --features "$pq_features" --test interop_opamp_go --locked --no-run
  echo "Running both ends against opamp-go with post-quantum"
  # The run names its one test, so it must run exactly that one.
  cargo test -p fleet-agent --features "$pq_features" --test interop_opamp_go --locked -- --ignored --exact opamp_go_client_against_our_server_serving_both_chains --nocapture --test-threads=1 2>&1 | tee "$log"
  expect_one opamp_go_client_against_our_server_serving_both_chains
}

collector() {
  local binary="${OTELCOL_CONTRIB:-}"
  # A path named on purpose that runs nothing is a mistake, not a missing tool, so it never skips.
  if [[ -n "$binary" && ! -x "$binary" ]]; then
    echo "ERROR: OTELCOL_CONTRIB names $binary, which is no executable file." >&2
    exit 1
  fi
  if [[ -z "$binary" ]]; then
    binary="$(command -v otelcol-contrib || true)"
  fi
  if [[ -z "$binary" || ! -x "$binary" ]]; then
    if [[ "${CI:-}" == "true" ]]; then
      echo "ERROR: no otelcol-contrib in a CI run (scripts/lib/otelcol.sh pins it)." >&2
      exit 1
    fi
    echo "Skipped: no otelcol-contrib (scripts/lib/otelcol.sh pins it; set OTELCOL_CONTRIB or put it on the PATH)."
    return 0
  fi
  echo "Building the Collector interop test"
  cargo test -p fleet-agent --test interop_collector --locked --no-run
  echo "Running the Supervisor Endpoint against $("$binary" --version)"
  # The test binary holds one test, and an #[ignore] it lost would leave --ignored running none.
  OTELCOL_CONTRIB="$binary" cargo test -p fleet-agent --test interop_collector --locked -- --ignored --nocapture 2>&1 | tee "$log"
  expect_one otelcol_contrib_reports_through_the_supervisor_endpoint
}

opamp_go
collector
