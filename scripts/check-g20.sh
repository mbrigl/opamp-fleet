#!/usr/bin/env bash
#
# Runs the tests that decide G-20 (docs/SPECIFICATION.md): three Server instances behind a layer-4
# balancer that keeps the peer's address, on PostgreSQL and S3, one of them killed, in another run
# frozen, under 10 000 simulated Agents; the same fleet on three Agent-plane instances, one of them
# killed, while a fourth instance that opens the Operator plane alone answers each page of the
# Agents and each revocation within 2 seconds; and the presence and notifications of 100 000
# simulated Agents for ten minutes. `crates/fleet-server-ha/tests/g20.rs` holds them and says what
# they assert. The .github/workflows/g20.yml workflow starts the stores and runs this on demand.
#
# The stack is named by FLEET_G20_STACK=1 beside the FLEET_TEST_POSTGRES_* and FLEET_TEST_S3_*
# variables scripts/check-store.sh reads; the stores named alone do not run it, for it runs for
# about half an hour. Without it the check says so and skips, except in a CI run (CI=true), where
# it fails. Skipped is not passed: once the stack is named, a test that reports it skipped fails the
# run. The tests run in the release profile. The `server-ha` they start is the one that ships,
# but for the hooks of the feature `testing`, which a development dependency turns on and no test
# here uses.
#
# A shorter run on a smaller machine sets FLEET_G20_LOAD_AGENTS, FLEET_G20_AGENTS_PER_HOST,
# FLEET_G20_LOAD_SECS or FLEET_G20_RAMP_PER_SEC; the load test then says it did not decide G-20,
# and refuses them in CI. The check ends by saying so, too.
#
# Usage:
#     scripts/check-g20.sh [--root <dir>]
# Exit code 0 when the tests passed against the stack, 1 otherwise. A run whose last line says
# "G-20 not decided" passed at a size other than G-20's and decides nothing.
# It exits 2 on an argument it does not read or a root that is no directory.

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
usage="scripts/check-g20.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

if [[ "${FLEET_G20_STACK:-}" != "1" ]]; then
  if [[ "${CI:-}" == "true" ]]; then
    echo "ERROR: no G-20 stack is named in the environment of a CI run (FLEET_G20_STACK=1)." >&2
    exit 1
  fi
  echo "Skipped: no G-20 stack is named in the environment (FLEET_G20_STACK=1)."
  exit 0
fi
command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

# What G-20's sizes need, as measured: the whole stack at 100 000 Agents, the three instances at
# about 1 GiB each, the simulator and its balancer at about 1.9 GiB, and the stores beside them,
# takes about 5.8 GiB; 8 GiB leaves room above that. The CPUs are a floor, not a measurement: the
# rates were measured on 24 cores, and a host at a load of 32 on 24 cores missed them. A machine
# with less stops here, saying so, rather than failing in a way that reads as a verdict on G-20. A
# run at another size decides nothing and is not checked.
need_mib=$((8 * 1024))
need_cpus=8
if [[ -z "${FLEET_G20_LOAD_AGENTS:-}${FLEET_G20_AGENTS_PER_HOST:-}${FLEET_G20_LOAD_SECS:-}${FLEET_G20_RAMP_PER_SEC:-}" ]]; then
  have_mib="$(awk '/^MemAvailable:/ { print int($2 / 1024) }' /proc/meminfo)"
  have_cpus="$(nproc)"
  if (( have_mib < need_mib || have_cpus < need_cpus )); then
    echo "ERROR: G-20 needs ${need_mib} MiB of memory available and ${need_cpus} CPUs; this machine" \
      "has ${have_mib} MiB and ${have_cpus}. G-20 runs on a machine with both." >&2
    exit 1
  fi
  echo "Capacity: ${have_mib} MiB available, ${have_cpus} CPUs"
fi

# A connection takes a descriptor in the simulator, two in the balancer and one in an instance.
wanted=1048576
if [[ "$(ulimit -Hn)" != unlimited && "$(ulimit -Hn)" -lt "$wanted" ]] && command -v sudo >/dev/null \
  && sudo -n true 2>/dev/null; then
  sudo -n prlimit --pid $$ --nofile="$wanted:$wanted" || true
fi
ulimit -n "$(ulimit -Hn)"
echo "File descriptors: $(ulimit -n)"

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
enter_build beside
echo "Building the tests and the Server (release)"
cargo test --release -p fleet-server-ha --test g20 --locked --no-run
cargo test --release -p fleet-server-ha --test g20 --locked -- --nocapture --test-threads=1 2>&1 | tee "$log"
if grep -q "skipped: no G-20 stack" "$log"; then
  echo "a G-20 test was skipped although the stack is named" >&2
  exit 1
fi
# The note may follow the test's name on its line, as the harness prints them.
if note="$(grep -m1 -o "NOTE: .*does not decide G-20" "$log")"; then
  echo "G-20 not decided: ${note#NOTE: }"
fi
