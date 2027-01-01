#!/usr/bin/env bash
#
# Lints and tests the Client on the platform it runs on: the 'client-windows' and 'client-macos'
# jobs of .github/workflows/ci.yml run it on Windows and macOS. The Client carries
# platform-specific service paths, the Windows SCM shim and launchd's semantics, that a lint on
# Linux never compiles (CLT-installed-service-and-layout).
#
# The crates it tests are not named here but read from Cargo's resolve: fleet-agent and every
# workspace crate it reaches through a normal or a build dependency, on any target. A crate the
# Client gains is tested without an edit here, and one only the Server builds stays out, as does one
# fleet-agent reaches only through a dev-dependency. Each of them runs on every platform the Client
# runs on: hivevm-nofollow's no-follow file operations and hivevm-archive's unpackers have a Unix
# and a Windows path, fleet-protocol is the contract the Client shares with the Server, hivevm-pki
# reads the certificates of both, hivevm-tls builds the TLS and the HTTPS clients of both, and
# hivevm-transport holds the connections both share, whose listener wakes its writers differently on
# each platform (SEC-tls13-transports-bounded, DEV-communication-libraries-count-senders).
# hivevm-opamp-connect is built with both of its features, as a Gateway serves its downstreams with
# its endpoint on hivevm-transport's listener, which fleet-agent names with `server`; hivevm-opamp
# has no feature (DEV-communication-libraries-count-senders §2). fleet-tools is linted with them:
# every
# Client archive carries `opamp-fleetctl`, Windows included (OPS-operator-program-fleetctl). The
# development dependencies of the products turn on the post-quantum feature of hivevm-pki and
# hivevm-tls, as every release artifact carries it (SEC-post-quantum-hybrid §29), so the lint of
# every target and the tests build once, with it, and name it for no crate
# (SEC-post-quantum-hybrid §6). --list prints the crates it tests and runs nothing.
#
# The default build of hivevm-pki and hivevm-tls, without `post-quantum`, runs after them, where the
# Client reaches the crate: each package on its own, so no development dependency of another
# crate unifies the feature on. Each is linted with no feature and with the one feature its tests
# need, `issue` for hivevm-pki and `client` for hivevm-tls, and tested with that feature, as
# scripts/check-rust.sh lints and tests them on Linux. The tests run under cargo-nextest without a
# retry, and the doctests under 'cargo test --doc', as scripts/check-rust.sh runs them; the
# Client's own tests stay on 'cargo test'.
#
# On Linux, scripts/check-rust.sh lints and tests the Client for Linux, so this one lints it for
# Windows through cargo-xwin, as README.md → "Build, Test & Run" writes it, and a Windows-only
# compile error shows before a push rather than in CI. It runs no build of hivevm-pki or hivevm-tls
# on its own: scripts/check-rust.sh lints and tests their default build on Linux, and neither
# crate has code of its own for one platform. Without cargo-xwin or its target it says so and
# skips; no CI job runs it on Linux.
#
# Needs the Rust toolchain of rust-toolchain.toml; on Windows and macOS, cargo-nextest at the
# version the Dev Container pins, and it fails without it; on Linux, cargo-xwin and the target
# x86_64-pc-windows-msvc.
#
# Usage:
#     scripts/check-client-platform.sh [--root <dir>] [--list]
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
usage="scripts/check-client-platform.sh [--root <dir>] [--list]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
list=0
if [[ "${ARGS[0]-}" == --list ]]; then
  list=1
  ARGS=("${ARGS[@]:1}")
fi
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

# packages <cargo tree args...> — the packages 'cargo tree' prints, one per line as name, version
# and source, without the marks it puts after a package it printed before or a proc-macro.
packages() {
  cargo tree --locked --prefix none --format '{p}' "$@" | tr -d '\r' \
    | sed -E 's/( \((\*|proc-macro)\))+$//' | sort -u
}

# client_crates — fleet-agent and every workspace crate it reaches through normal and build
# dependencies on any target, by name, one a line. A member is matched with its source, so a
# registry crate of a member's name is none.
client_crates() {
  local members reached
  members="$(packages --workspace --depth 0 -e normal)" || return 1
  reached="$(packages -p fleet-agent -e normal,build --target all)" || return 1
  awk 'NR == FNR { if (NF) member[$0]; next } ($0 in member) { print $1 }' \
    <(printf '%s\n' "$members") <(printf '%s\n' "$reached")
}

crates="$(client_crates)"
[[ -n "$crates" ]] || { echo "Cargo's resolve names no crate fleet-agent builds from" >&2; exit 1; }
if ((list)); then
  printf '%s\n' "$crates"
  exit 0
fi
packs=()
for c in $crates; do packs+=(-p "$c"); done
features=hivevm-opamp-connect/client,hivevm-opamp-connect/server
# Each crate whose default build runs on its own, with the feature its tests need, as
# <crate>:<feature>, where the Client reaches it.
defaults=()
for c in hivevm-pki:issue hivevm-tls:client; do
  if grep -qx "${c%%:*}" <<< "$crates"; then defaults+=("$c"); fi
done

if [[ "$(uname -s)" == Linux ]]; then
  if ! command -v cargo-xwin >/dev/null \
    || ! grep -qx x86_64-pc-windows-msvc <<< "$(rustup target list --installed 2>/dev/null)"; then
    echo "Skipped: linting the Client for Windows needs cargo-xwin and its target" \
      "(cargo install cargo-xwin; rustup target add x86_64-pc-windows-msvc)."
    exit 0
  fi
  enter_build beside
  cargo xwin clippy "${packs[@]}" -p fleet-tools \
    --features "$features" --all-targets --locked \
    --target x86_64-pc-windows-msvc -- -D warnings
  exit 0
fi

if ! cargo nextest --version >/dev/null 2>&1; then
  echo "cargo-nextest is required for the tests of hivevm-pki and hivevm-tls:" \
    "cargo install --locked cargo-nextest@0.9.152" >&2
  exit 1
fi
enter_build beside
cargo clippy "${packs[@]}" -p fleet-tools \
  --features "$features" --all-targets --locked -- -D warnings
cargo test "${packs[@]}" --features "$features" --locked
for d in ${defaults[@]+"${defaults[@]}"}; do
  crate="${d%%:*}" own="${d#*:}"
  for f in "" "$own"; do
    cargo clippy -p "$crate" --all-targets --locked --no-default-features --features "$f" -- -D warnings
  done
  cargo nextest run -p "$crate" --locked --no-default-features --features "$own" --retries 0
  cargo test -p "$crate" --locked --no-default-features --features "$own" --doc
done
