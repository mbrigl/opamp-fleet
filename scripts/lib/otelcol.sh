# shellcheck shell=bash disable=SC2034 # the variables are the sourcing script's
# The one pin of the OpenTelemetry Collector (API-protocol-checked-by-two-oracles §18): its version,
# and the SHA-256 of every archive the project downloads. No other file names a digest, and no
# other script names the version; the Collector row of docs/CONFORMANCE.md repeats it as its
# record. Sourced by scripts/install_tools.sh, which installs both distributions into the Dev
# Container, and by the interop workflow, which installs otelcol-contrib for
# crates/fleet-agent/tests/interop_collector.rs.
#
# To move the pin: change the version, download each archive, put its digest here
# (`sha256sum <file>`), and update the Collector row of docs/CONFORMANCE.md in the same change
# (API-protocol-checked-by-two-oracles §19). Never widen this by skipping the check.

OTELCOL_VERSION="0.157.0"
OTELCOL_CONTRIB_SHA256="d33177515a244a2393f03ffd66ab3e68a8fc11a56bc145ec4d0ca2644ee95504"
OTELCOL_CORE_SHA256="2937cf24892af55b143c072fddece17862239cf78280620029276493eb81beae"

# otelcol_fetch <distribution> <sha256> <dir> — downloads the linux/amd64 archive of
# <distribution> (otelcol-contrib or otelcol) at OTELCOL_VERSION over verified TLS, never following
# a redirect into plaintext, verifies it against <sha256> before anything reads it, and extracts the
# one binary of that name into <dir>. Fails on any mismatch, and leaves no archive behind.
otelcol_fetch() {
  local name="$1" sha256="$2" dir="$3"
  local base="https://github.com/open-telemetry/opentelemetry-collector-releases/releases/download"
  local archive
  archive="$(mktemp)"
  if ! curl --proto '=https' --tlsv1.2 -fsSL \
    "$base/v${OTELCOL_VERSION}/${name}_${OTELCOL_VERSION}_linux_amd64.tar.gz" -o "$archive"; then
    rm -f "$archive"
    echo "otelcol_fetch: the download of $name $OTELCOL_VERSION failed" >&2
    return 1
  fi
  if ! echo "${sha256}  ${archive}" | sha256sum -c - >/dev/null; then
    rm -f "$archive"
    echo "otelcol_fetch: $name $OTELCOL_VERSION does not have the pinned SHA-256" >&2
    return 1
  fi
  if ! tar -xzf "$archive" -C "$dir" "$name"; then
    rm -f "$archive"
    echo "otelcol_fetch: could not extract $name from the archive of $OTELCOL_VERSION" >&2
    return 1
  fi
  rm -f "$archive"
}
