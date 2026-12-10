#!/usr/bin/env bash
#
# Lints and tests the Client on the platform it runs on: the 'client-windows' and 'client-macos'
# jobs of .github/workflows/checks.yml run it on Windows and macOS. The Client carries
# platform-specific service paths, the Windows SCM shim and launchd's semantics, that a lint on
# Linux never compiles (CLT-installed-service-capped-log).
#
# The crates it tests are not named here but read from Cargo's resolve: fleet-agent and every
# workspace crate it reaches through a normal or a build dependency, on any target. A crate the
# Client gains is tested without an edit here, and one only the Server builds stays out, as does
# one fleet-agent reaches only through a dev-dependency. Each of them runs on every platform the
# Client runs on: fleet-util's no-follow file operations and unpackers have a Unix and a Windows
# path, fleet-core is what the Client shares with the Server, fleet-pki reads the certificates of
# both, fleet-tls builds the TLS and the HTTPS clients of both, and fleet-transport holds the
# connections both share, whose listener wakes its writers differently on each platform
# (SEC-writes-held-to-pace-floor, DEV-ten-crates-drivers-apart).
# opamp-connect is built with both of its features, as a Gateway serves its downstreams with its
# endpoint on fleet-transport's listener, which fleet-agent names with `server`; opamp has no
# feature (DEV-ten-crates-drivers-apart §3).
# fleet-tools is linted with them: every Client archive carries `opamp-fleetctl`, Windows
# included (OPS-operator-program-fleetctl). fleet-pki and fleet-tls are built with the
# post-quantum feature, as every release artifact is (PKG-signatures-hybrid-ml-dsa §14,
# DEV-post-quantum-in-tls-pki §3); the default build is scripts/check-rust.sh's, on Linux. --list prints the crates it tests and runs nothing.
#
# On Linux, scripts/check-rust.sh lints and tests the Client for Linux, so this one lints it for
# Windows through cargo-xwin, as README.md → "Build, Test & Run" writes it, and a Windows-only
# compile error shows before a push rather than in CI. Without cargo-xwin or its target it says
# so and skips; no CI job runs it on Linux.
#
# Needs the Rust toolchain of rust-toolchain.toml; on Linux, cargo-xwin and the target
# x86_64-pc-windows-msvc as well. A macOS runner runs it under bash 3.2.
#
# Usage:
#     scripts/check-client-platform.sh [--root <dir>] [--list]
# Exit code 0 when everything passes; the first failing command ends the run.
# It exits 2 on an argument it does not read or a root that is no directory.

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
# A macOS runner runs this under its bash 3.2, where an empty "${ARGS[@]}" under 'set -u' is an
# unbound variable: ${ARGS[@]+"${ARGS[@]}"} expands to nothing instead.
usage="scripts/check-client-platform.sh [--root <dir>] [--list]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
list=0
if [[ "${ARGS[0]-}" == --list ]]; then
  list=1
  ARGS=("${ARGS[@]:1}")
fi
rest_args "${BASH_SOURCE[0]}" "$usage" 0 ${ARGS[@]+"${ARGS[@]}"}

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
# The post-quantum feature of fleet-pki and fleet-tls, the two crates whose code changes with it
# (DEV-post-quantum-in-tls-pki §1), and of fleet-tools, linted beside them.
features=opamp-connect/client,opamp-connect/server
for c in $crates; do
  case "$c" in
    fleet-pki | fleet-tls) features+=",$c/post-quantum" ;;
  esac
done

if [[ "$(uname -s)" == Linux ]]; then
  if ! command -v cargo-xwin >/dev/null \
    || ! grep -qx x86_64-pc-windows-msvc <<< "$(rustup target list --installed 2>/dev/null)"; then
    echo "Skipped: linting the Client for Windows needs cargo-xwin and its target" \
      "(cargo install cargo-xwin; rustup target add x86_64-pc-windows-msvc)."
    exit 0
  fi
  cargo xwin clippy "${packs[@]}" -p fleet-tools \
    --features "$features,fleet-tools/post-quantum" --all-targets --locked \
    --target x86_64-pc-windows-msvc -- -D warnings
  exit 0
fi

cargo clippy "${packs[@]}" -p fleet-tools \
  --features "$features,fleet-tools/post-quantum" --all-targets --locked -- -D warnings
cargo test "${packs[@]}" --features "$features" --locked
