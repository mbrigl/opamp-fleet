#!/bin/bash

# Fail on any error, an unset variable, or a failure anywhere in a pipeline.
set -euo pipefail

# It reads its own repository, or another one only as --root <dir>, and takes no other argument.
# shellcheck source-path=SCRIPTDIR source=../.agents/lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/../.agents/lib/root.sh"
usage="scripts/install_tools.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

# The pinned version and the SHA-256 of each archive live in scripts/lib/otelcol.sh, the one place
# that names them (API-protocol-held-by-two-oracles §18). Each archive is verified against its
# digest before it is extracted, as the current user into a directory of its own; only the verified
# binary is then installed to /usr/local/bin as root, so a compromised release asset, a poisoned
# mirror, or a moved tag cannot slip an attacker's bytes onto the host.
# shellcheck source-path=SCRIPTDIR source=lib/otelcol.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/otelcol.sh"

echo "Starting installation of the OpenTelemetry Collectors ${OTELCOL_VERSION}..."
staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT

# 1. OpenTelemetry Collector (Contrib) and 2. (Core): download, verify, extract, install.
echo "Downloading OpenTelemetry Collector Contrib..."
otelcol_fetch otelcol-contrib "$OTELCOL_CONTRIB_SHA256" "$staging"
echo "Downloading OpenTelemetry Collector Core..."
otelcol_fetch otelcol "$OTELCOL_CORE_SHA256" "$staging"
echo "Installing otelcol-contrib and otelcol to /usr/local/bin..."
sudo install -m 0755 "$staging/otelcol-contrib" "$staging/otelcol" /usr/local/bin/

# 3. Stage the minimal example Configurations (SRV-configurations-compose-one-map) for the two Collectors into
# fleet-data/configurations/, so the Server offers them from its next start (see the seed script for
# the Selector mapping and usage notes).
echo "Staging example test Configurations..."
"$(dirname "$0")/seed_test_configs.sh" --offline

echo "Installation completed successfully!"
