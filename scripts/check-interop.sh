#!/usr/bin/env bash
#
# Runs both ends against opamp-go, on both transports (API-protocol-pinned-interop-checked): the Go harness under interop/
# is formatted and vetted first, the test is built next, so that a compile failure does not read
# as an interop failure, and then run. The 'interop' job of .github/workflows/interop.yml runs it
# on a schedule; interop/README.md says what it covers and how a red run is triaged.
# Without a Go toolchain, which nothing else here needs, the check says so and skips, except in
# a CI run (CI=true), where it fails.
#
# Needs the Rust toolchain of rust-toolchain.toml and Go as interop/go.mod names it.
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

if ! command -v go >/dev/null; then
  if [[ "${CI:-}" == "true" ]]; then
    echo "ERROR: go not found in a CI run (interop/go.mod names the version)." >&2
    exit 1
  fi
  echo "Skipped: no Go toolchain (interop/go.mod names the version)."
  exit 0
fi
command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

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
# The run names its one test, so it must run exactly that one: a renamed test would leave the
# filter matching nothing, and a run of none passes.
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
cargo test -p fleet-agent --features "$pq_features" --test interop_opamp_go --locked -- --ignored --exact opamp_go_client_against_our_server_serving_both_chains --nocapture --test-threads=1 2>&1 | tee "$log"
if ! grep -q '^test result: ok\. 1 passed;' "$log"; then
  echo "the post-quantum run did not run exactly its one test," \
    "opamp_go_client_against_our_server_serving_both_chains" >&2
  exit 1
fi
