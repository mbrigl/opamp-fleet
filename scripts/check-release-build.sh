#!/usr/bin/env bash
#
# Builds one shipped program in its release profile: the 'release-build' job of
# .github/workflows/ci.yml runs it for the Client on Linux, Windows, and macOS and for both Servers
# on Linux, the platforms each ships on (docs/SPECIFICATION.md). It shows on every pull request that
# a release would build; the release itself builds in .github/workflows/release.yml. It builds with
# the post-quantum feature, as the release does (SEC-post-quantum-hybrid §29); the default build is
# scripts/check-rust.sh's.
# scripts/check-all.sh runs it for each of them on the local platform.
#
# With --changed, which scripts/check-all.sh passes in its own changed mode, it builds the program
# only when the program's crate changed, or a workspace crate the program depends on by a normal or
# build dependency, transitively, read from 'cargo tree'; a development dependency never enters a
# release build. A crate is changed as scripts/check-rust.sh reads it, through scripts/lib/scope.sh:
# a path in its directory against the merge base with origin/main, else main, untracked files
# included, or a file one of its sources compiles in. A change to the root Cargo.toml, Cargo.lock,
# rust-toolchain.toml, a file under .cargo/, this script or a library it sources builds it, as does
# a run on main or without a merge base. The first line says whether it builds, and why; a skip
# says that CI builds it (DEV-local-pq-tests-what-differs §8, §9). The 'release-build' job runs
# it without --changed, so CI builds every program on every pull request. The changed mode needs
# bash 4, which only the local gate runs it under.
#
# Needs the Rust toolchain of rust-toolchain.toml.
#
# Usage:
#     scripts/check-release-build.sh [--root <dir>] [--changed] \
#         fleet-agent|fleet-server|fleet-server-ha
# Exit code 0 when the build succeeds, 2 on a wrong argument or a root that is no directory.

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
# shellcheck source-path=SCRIPTDIR source=lib/build.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/build.sh"
# A macOS runner runs this under its bash 3.2, where an empty "${ARGS[@]}" under 'set -u' is an
# unbound variable: ${ARGS[@]+"${ARGS[@]}"} expands to nothing instead.
usage="scripts/check-release-build.sh [--root <dir>] [--changed] fleet-agent|fleet-server|fleet-server-ha"
# The script by its absolute path, read in changed mode after enter_root changes the directory.
script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
changed_mode=0
if [[ "${ARGS[0]-}" == --changed ]]; then
  changed_mode=1
  ARGS=(${ARGS[@]+"${ARGS[@]:1}"})
fi
set -- ${ARGS[@]+"${ARGS[@]}"}
rest_args "${BASH_SOURCE[0]}" "$usage" 1 ${ARGS[@]+"${ARGS[@]}"}

case "${1:-}" in
  fleet-agent | fleet-server | fleet-server-ha) ;;
  *) echo "check-release-build.sh: name fleet-agent, fleet-server or fleet-server-ha — usage: $usage" >&2; exit 2 ;;
esac
command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

# In changed mode, the scope. The libraries are sourced only here, and the scope is their
# function: the text of this script holds bash 3.2 syntax only, as the macOS runner parses all of
# it, the branch not taken included, and a test of the self-test holds that.
if ((changed_mode)); then
  # shellcheck source-path=SCRIPTDIR source=lib/git.sh
  source "$(dirname "$script")/lib/git.sh"
  # shellcheck source-path=SCRIPTDIR source=lib/scope.sh
  source "$(dirname "$script")/lib/scope.sh"
  scope_release "$script" "$1" || exit 0
fi
enter_build beside
cargo build -p "$1" --release --locked --features post-quantum
