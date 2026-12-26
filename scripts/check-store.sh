#!/usr/bin/env bash
#
# Runs the tests of one of the Server's external stores against a real one: 's3' against an
# S3-compatible object store (SRV-state-stores-contract-pair), 'postgres' against PostgreSQL over TLS (SRV-state-stores-contract-pair). A
# plain `cargo test` skips them; the 's3-store' and 'postgres-store' jobs of
# .github/workflows/ci.yml start the store and run this. Locally, the development stack of
# observability/compose.yaml provides both; without a store named the check says so and skips,
# except in a CI run (CI=true), where it fails.
#
# The store is named through the environment the tests read: FLEET_TEST_S3_ENDPOINT,
# FLEET_TEST_S3_BUCKET, FLEET_TEST_S3_ACCESS_KEY_ID, and FLEET_TEST_S3_SECRET_ACCESS_KEY_FILE, or
# FLEET_TEST_POSTGRES_HOST, _PORT, _DBNAME, _USER, _PASSWORD_FILE, and _CA_FILE; 'postgres' needs a
# bucket named too, for a Server on both stores, and runs the whole of fleet-server-ha, where every
# test that opens the database stands (SRV-ha-server-own-crate §9). FLEET_TEST_SERVER_IMAGE
# names the Server's image for the test that runs it read-only on both stores; it skips without one,
# except in a CI run. Skipped is not passed: once a store is named, a test that records it skipped
# (scripts/lib/store-skips.sh) fails the run, named. The G-20 tests are the exception:
# scripts/check-g20.sh runs them, and they skip here even where the stack is named.
#
# Usage:
#     scripts/check-store.sh [--root <dir>] s3|postgres
# Exit code 0 when every test of the store passed against it, 1 otherwise, 2 on a wrong argument
# or a root that is no directory.

# The checks job of checks.yml runs the gate with FLEET_GATE_SKIPS_PRODUCT set, and a job of its
# own runs this check (OPS-product-checks-in-ci-workflow §2).
if [[ -n "${FLEET_GATE_SKIPS_PRODUCT:-}" ]]; then
  echo "skipped — a job of its own runs it in CI"
  exit 0
fi

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
# shellcheck source-path=SCRIPTDIR source=lib/build.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/build.sh"
usage="scripts/check-store.sh [--root <dir>] s3|postgres"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
set -- "${ARGS[@]}"
rest_args "${BASH_SOURCE[0]}" "$usage" 1 "$@"

case "${1:-}" in
  s3) named="${FLEET_TEST_S3_ENDPOINT:-}" ;;
  postgres) named="${FLEET_TEST_POSTGRES_HOST:-}" ;;
  *) echo "check-store.sh: name s3 or postgres — usage: $usage" >&2; exit 2 ;;
esac
if [[ -z "$named" ]]; then
  if [[ "${CI:-}" == "true" ]]; then
    echo "ERROR: no $1 store is named in the environment of a CI run." >&2
    exit 1
  fi
  echo "Skipped: no $1 store is named in the environment."
  exit 0
fi

# Before the tests, the check probes each named store at its own protocol. A TCP connect is not
# enough: the Dev Container's forwards (.devcontainer/forward-otlp.sh) accept a connection while
# the host's stack is down and close it at once, and the tests then fail as a code error would.
# PostgreSQL answers an SSLRequest with one byte, 'S' or 'N'. An S3 endpoint answers an HTTP
# request with a status line. Bash's /dev/tcp makes the probe, so it needs neither psql nor curl;
# it cannot speak TLS, so it probes an S3 endpoint only of the form http://<host>:<port>, which CI
# and the Dev Container name. 'postgres' probes its bucket's endpoint too.
#
# answers <host> <port> <request> <count> <answer pattern> — whether the store at <host>:<port>
# answers the request with <count> bytes that match the pattern, within 10 seconds.
answers() {
  local answer
  # shellcheck disable=SC2016 # the inner shell expands its own arguments
  answer="$(timeout 10 bash -c '
    exec 3<>"/dev/tcp/$1/$2" || exit 1
    printf "$3" >&3
    IFS= read -r -N "$4" -t 5 -u 3 answer
    printf "%s" "$answer"' _ "$1" "$2" "$3" "$4" 2>/dev/null)"
  # shellcheck disable=SC2053 # the pattern is the argument
  [[ "$answer" == $5 ]]
}
# probe <host> <port> <request> <count> <answer pattern> — fail when the store does not answer.
probe() {
  answers "$@" && return 0
  echo "ERROR: the store at $1:$2 does not answer: nothing listens there, or a listener closes the" >&2
  echo "connection at once, as a forward to a store that is down does. Start the store first." >&2
  exit 1
}
# probe_s3 <endpoint> — probe an endpoint of the form http://<host>:<port>; any other form is not
# probed, and the check says so.
probe_s3() {
  if [[ ! "$1" =~ ^http://([^/:]+):([0-9]+)(/.*)?$ ]]; then
    echo "Note: the S3 endpoint $1 is not of the form http://<host>:<port>, so it is not probed."
    return 0
  fi
  probe "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" \
    "HEAD / HTTP/1.0\r\nHost: ${BASH_REMATCH[1]}:${BASH_REMATCH[2]}\r\n\r\n" 5 'HTTP/'
}
if [[ "$1" == "postgres" ]]; then
  probe "$FLEET_TEST_POSTGRES_HOST" "${FLEET_TEST_POSTGRES_PORT:-5432}" \
    '\000\000\000\010\004\322\026\057' 1 '[SN]'
fi
if [[ -n "${FLEET_TEST_S3_ENDPOINT:-}" ]]; then
  probe_s3 "$FLEET_TEST_S3_ENDPOINT"
fi

command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

# The tests of several instances on one token run against SoftHSM2, as scripts/check-rust.sh
# runs the others.
# shellcheck source-path=SCRIPTDIR source=lib/softhsm.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/softhsm.sh"
SOFTHSM_DIR=""
if [[ "$1" == "postgres" ]]; then
  softhsm_env
fi
# shellcheck source-path=SCRIPTDIR source=lib/store-skips.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/store-skips.sh"
store_skips_file
log="$(mktemp)"
trap 'rm -rf "$log" "$FLEET_TEST_SKIPPED" ${SOFTHSM_DIR:+"$SOFTHSM_DIR"}' EXIT
enter_build alone
if [[ "$1" == "s3" ]]; then
  cargo test -p fleet-server-ha --lib --locked s3:: -- --nocapture 2>&1 | tee "$log"
else
  # The adapters, several Server instances on one database, each through its real listeners, and
  # `server-ha` on PostgreSQL and S3 that keeps nothing on its disk, with the bucket the
  # FLEET_TEST_S3_* variables name too, from its image among them. The whole crate, as its tests
  # start `server`, which Cargo builds for them as an example, and a run of one target builds none.
  env -u FLEET_G20_STACK cargo test -p fleet-server-ha --locked -- --nocapture 2>&1 | tee "$log"
  if store_skipped "$FLEET_TEST_SKIPPED" s3; then
    echo "the test of a Server on PostgreSQL and S3 was skipped: name a bucket too" >&2
    exit 1
  fi
  # The image run read-only needs an image built and a container runtime, which a CI run has.
  if [[ "${CI:-}" == "true" ]] && grep -q "skipped: no Server image" "$log"; then
    echo "the test of the Server's image was skipped in a CI run: name FLEET_TEST_SERVER_IMAGE" >&2
    exit 1
  fi
fi
if softhsm_skipped "$log"; then
  exit 1
fi
if store_skipped "$FLEET_TEST_SKIPPED" "$1"; then
  exit 1
fi
