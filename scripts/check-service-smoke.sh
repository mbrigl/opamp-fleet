#!/usr/bin/env bash
#
# Installs, starts, kills, restarts, updates, stops, and uninstalls the Client as a real service on the
# platform it runs on, with the process account of CLT-service-accounts-sysusers-network and the
# enrolment of the install
# (SEC-enrolment-bootstrap-or-token §30); .github/workflows/service-smoke.yml says per platform what that asserts.
# The 'smoke' job runs it on Windows, Linux, and macOS. It registers services and accounts on the
# machine, so it runs on a throwaway one only: in a CI run (CI=true), or where
# FLEET_SMOKE_THROWAWAY=1 says the machine is one. Elsewhere it says so and skips.
#
# On Linux and macOS the test runs as root through `sudo -E`, the toolchain's PATH kept; on
# Windows the runner's shell is already elevated. On Linux two tests run as root besides: no link
# of root's beneath the Client's directories is followed
# (CLT-service-accounts-sysusers-network §21), and the second
# service follows the Client's links above the Supervisors' root, not its own
# (CLT-service-accounts-sysusers-network §20).
#
# Needs the Rust toolchain of rust-toolchain.toml, and passwordless sudo on Linux and macOS.
#
# Usage:
#     scripts/check-service-smoke.sh [--root <dir>]
# Exit code 0 when everything passes; the first failing command ends the run.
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
usage="scripts/check-service-smoke.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

if [[ "${CI:-}" != "true" && "${FLEET_SMOKE_THROWAWAY:-}" != "1" ]]; then
  echo "Skipped: it registers services and accounts; set FLEET_SMOKE_THROWAWAY=1 on a throwaway machine."
  exit 0
fi

command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

as_root=(sudo -E env "PATH=$PATH")
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) os=windows as_root=() ;;
  Linux) os=linux ;;
  Darwin) os=macos ;;
  *) echo "check-service-smoke: no service smoke test for $(uname -s)" >&2; exit 1 ;;
esac

# The tests run as root, and the self-update test builds two Clients beneath the target directory
# besides: hand it back to the invoking user however the run ends, so that a cache saved after
# this step, or the next build, does not meet files of root's.
if [[ "${#as_root[@]}" -gt 0 ]]; then
  owner="$(id -u):$(id -g)"
  target_dir="${CARGO_TARGET_DIR:-target}"
  trap 'sudo chown -R "$owner" "$target_dir" || true' EXIT
fi

enter_build beside
echo "Building the smoke test"
cargo test -p fleet-agent --test service_smoke --locked --no-run
echo "Install, start, kill, restart, update, roll back, stop, uninstall ($os)"
"${as_root[@]}" cargo test -p fleet-agent --test service_smoke --locked -- --ignored --nocapture --test-threads=1
if [[ "$os" == linux ]]; then
  "${as_root[@]}" cargo test -p fleet-agent --lib --locked -- --exact \
    storage::tests::no_link_beneath_the_root_is_followed_whoever_owns_it
  "${as_root[@]}" cargo test -p fleet-agent --lib --locked -- --exact \
    supervisor::channel::tests::a_purge_follows_the_clients_links_above_the_root_and_not_the_services
fi
