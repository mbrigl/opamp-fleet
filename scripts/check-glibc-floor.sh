#!/usr/bin/env bash
#
# Checks that a Linux binary asks for no glibc newer than 2.28, the floor the release builds the
# Client and opamp-fleetctl against (docs/adr/OPS-releases-glibc-floor-installers.md, clause 1).
# Named binaries are only checked: the Linux rows of .github/workflows/release.yml pass the two
# they built. With none named, it first builds the Client with cargo-zigbuild for
# x86_64-unknown-linux-gnu.2.28, with the post-quantum feature the release builds with
# (SEC-post-quantum-hybrid §29), as the 'release-build-glibc-floor' job of
# .github/workflows/ci.yml does on every pull request. Without cargo-zigbuild or Zig, or off
# x86_64 Linux, that build says so and skips, except in a CI run (CI=true), where it fails.
#
# Needs objdump (binutils); the build also needs Zig and cargo-zigbuild.
#
# Usage:
#     scripts/check-glibc-floor.sh [--root <dir>] [<binary>...]
# Exit code 0 when every binary keeps to the floor, 1 when one does not or the build fails.
# It exits 2 on an option it does not read or a root that is no directory.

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
usage="scripts/check-glibc-floor.sh [--root <dir>] [<binary>...]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
set -- ${ARGS[@]+"${ARGS[@]}"}
# Any number of binaries, and no option of its own.
rest_args "${BASH_SOURCE[0]}" "$usage" "$#" "$@"

floor=GLIBC_2.28

skip() {
  if [[ "${CI:-}" == "true" ]]; then
    echo "ERROR: $1 in a CI run" >&2
    exit 1
  fi
  echo "Skipped: $1."
  exit 0
}

if (($# == 0)); then
  [[ "$(uname -s)-$(uname -m)" == Linux-x86_64 ]] || skip "the build runs on x86_64 Linux only"
  command -v cargo-zigbuild >/dev/null || skip "cargo-zigbuild is not installed"
  command -v zig >/dev/null || skip "Zig is not installed"
  target=x86_64-unknown-linux-gnu
  enter_build beside
  cargo zigbuild --release -p fleet-agent --bin supervisor --target "$target.2.28" --locked \
    --features post-quantum
  set -- "target/$target/release/supervisor"
fi

command -v objdump >/dev/null || { echo "objdump is required (binutils)" >&2; exit 1; }
for bin in "$@"; do
  # Read whole, not piped into 'grep -q': under pipefail a match that ends grep early can fail
  # the pipe and read as no match.
  syms=$(objdump -T "$bin")
  newest=$(grep -o 'GLIBC_[0-9.]*' <<<"$syms" | sort -uV | tail -n1 || true)
  highest=$(printf '%s\n' "$newest" "$floor" | sort -V | tail -n1)
  if [[ -z "$newest" || "$highest" != "$floor" ]]; then
    echo "ERROR: $bin asks for ${newest:-no glibc}, the floor is $floor" >&2
    exit 1
  fi
  echo "$bin: newest glibc symbol $newest"
done
