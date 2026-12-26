#!/usr/bin/env bash
#
# Checks the supply chain with cargo-deny: advisories, licences, sources and banned crates, as
# deny.toml sets them, for the workspace and for the fuzz targets, which have a lockfile of their
# own (fuzz/Cargo.lock). The 'audit' job of .github/workflows/audit.yml runs it on every change
# and on a schedule, since an advisory can appear without one. Without cargo-deny the check says
# so and skips, except in a CI run (CI=true), where it fails.
#
# Needs cargo-deny, which the Dev Container installs at the version CI installs.
#
# Usage:
#     scripts/check-deny.sh [--root <dir>]
# Exit code 0 when both pass; the first failing command ends the run.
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
usage="scripts/check-deny.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

if ! command -v cargo-deny >/dev/null; then
  if [[ "${CI:-}" == "true" ]]; then
    echo "ERROR: cargo-deny not found in a CI run: cargo install cargo-deny" >&2
    exit 1
  fi
  echo "Skipped: cargo-deny is not installed (cargo install cargo-deny)."
  exit 0
fi

# A container created before a bump of the pin keeps its old binary, which reads the advisory
# database other than CI; the pin is the one .devcontainer/devcontainer.json installs, which CI
# installs too, as check-build-hardening.sh of the GitHub adapter holds.
pinned="$(grep -oE 'cargo-deny@[0-9][^[:space:],"'\'']*' .devcontainer/devcontainer.json 2>/dev/null | head -n 1)"
installed="$(cargo deny --version 2>/dev/null | awk '{ print $2 }')"
if [[ -n "$pinned" && "${pinned#cargo-deny@}" != "$installed" ]]; then
  echo "WARNING: cargo-deny $installed is installed, CI installs ${pinned#cargo-deny@}: cargo install --locked $pinned" >&2
fi

cargo deny check
# The fuzz targets build on a part of the workspace, so an ignore deny.toml needs for the workspace
# may match nothing here. The run above is the one that refuses an ignore nothing needs.
cargo deny --manifest-path fuzz/Cargo.toml check -A advisory-not-detected
