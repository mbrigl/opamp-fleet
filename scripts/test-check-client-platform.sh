#!/usr/bin/env bash
#
# Self-test of the crates scripts/check-client-platform.sh tests on macOS and Windows.
# Verifies: DEV-post-quantum-in-tls-pki
#
# Each case writes a Cargo workspace of empty library crates under a temporary directory and runs
# the check with --list against it, which prints the crates it would test and runs nothing. The
# Client's crate is fleet-agent; it reaches the others by normal, build, target-specific and
# dev-dependencies, and the Server's crate by a dev-dependency only. A last case lists this
# repository's own workspace. Only Cargo is needed. The fixture cases need no network, since every
# dependency is a path; the last case reads this repository's resolve, which a cold cache fetches.
#
# Inputs: scripts/check-client-platform.sh scripts/lib/
#
# Usage:
#     scripts/test-check-client-platform.sh
# Exit code 0 when every case passes, 1 otherwise.

set -uo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/selftest.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/selftest.sh"

CHECK="$ROOT/scripts/check-client-platform.sh"

# member <workspace> <name> [<section> <dependency>]... — a crate <name> of the workspace, with each
# dependency, a sibling crate by path, in the manifest section named before it.
member() {
  local d="$1/$2" name="$2"
  shift 2
  mkdir -p "$d/src"
  : > "$d/src/lib.rs"
  printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n' "$name" > "$d/Cargo.toml"
  while (($# >= 2)); do
    printf '\n[%s.%s]\npath = "../%s"\n' "$1" "$2" "$2" >> "$d/Cargo.toml"
    shift 2
  done
}

# workspace <name> — the Client's and the Server's crates as this repository has them, printed as
# the workspace's path. A case adds its own crates and edges before it calls close.
workspace() {
  local w="$work/$1"
  mkdir -p "$w"
  member "$w" opamp
  member "$w" fleet-core
  member "$w" fleet-util dependencies fleet-core
  member "$w" fleet-store
  member "$w" fleet-server dependencies fleet-core dependencies opamp dependencies fleet-store
  member "$w" fleet-agent dependencies opamp dependencies fleet-core dependencies fleet-util \
    dev-dependencies fleet-server
  member "$w" fleet-tools dependencies fleet-util dependencies fleet-core \
    dev-dependencies fleet-agent
  echo "$w"
}

# close <workspace> — the root manifest naming every crate under it, its lockfile, and this
# repository's toolchain file, so Cargo in the fixture is the pinned one and not rustup's default.
close() {
  local w="$1" d members=""
  for d in "$w"/*/; do
    d="${d%/}"
    members+="${members:+, }\"${d##*/}\""
  done
  printf '[workspace]\nresolver = "2"\nmembers = [%s]\n' "$members" > "$w/Cargo.toml"
  cp "$ROOT/rust-toolchain.toml" "$w/"
  cargo generate-lockfile --offline --quiet --manifest-path "$w/Cargo.toml"
}

# listed <name> <workspace> <crate>... — the check lists exactly these crates for the workspace.
listed() {
  local name="$1" w="$2" out want
  shift 2
  want="$(printf '%s\n' "$@" | sort)"
  # Only what it prints on stdout is the list: Cargo writes its notes, such as a wait for the lock
  # of its package cache, to stderr, and they are shown only when the case fails.
  out="$(bash "$CHECK" --root "$w" --list 2> "$work/stderr")"
  check "$name" test "$out" = "$want"
  [[ "$out" == "$want" ]] || {
    printf '    want %s, got: %s\n' "${want//$'\n'/ }" "${out//$'\n'/ }"
    sed 's/^/    /' "$work/stderr"
  } >&2
}

w="$(workspace plain)"
close "$w"
listed "the Client's crates, without the Server's or what fleet-agent only tests with" "$w" \
  fleet-agent fleet-core fleet-util opamp

w="$(workspace gained)"
member "$w" fleet-new
member "$w" fleet-util dependencies fleet-core dependencies fleet-new
close "$w"
listed "a crate the Client gains through another of its crates is tested" "$w" \
  fleet-agent fleet-core fleet-new fleet-util opamp

w="$(workspace windows)"
member "$w" fleet-win
member "$w" fleet-agent dependencies opamp dependencies fleet-core dependencies fleet-util \
  "target.'cfg(windows)'.dependencies" fleet-win
close "$w"
listed "a crate the Client builds on one target only is tested" "$w" \
  fleet-agent fleet-core fleet-util fleet-win opamp

w="$(workspace build)"
member "$w" fleet-build
member "$w" opamp build-dependencies fleet-build
close "$w"
listed "a crate a Client crate's build script needs is tested" "$w" \
  fleet-agent fleet-build fleet-core fleet-util opamp

w="$(workspace dev)"
member "$w" fleet-fixture
member "$w" fleet-util dependencies fleet-core dev-dependencies fleet-fixture
close "$w"
listed "a crate a Client crate only tests with is not" "$w" fleet-agent fleet-core fleet-util opamp

# This repository: the four crates the Client builds from today, not the Server's, and no crate
# from a registry.
out="$(bash "$CHECK" --list 2> "$work/stderr")" || sed 's/^/    /' "$work/stderr" >&2
for c in fleet-agent fleet-util opamp fleet-core; do
  check "this workspace's list holds $c" grep -qx "$c" <<< "$out"
done
check "this workspace's list holds fleet-pki, which the Client reads certificates with" \
  grep -qx fleet-pki <<< "$out"
check "this workspace's list holds fleet-tls, which the Client builds its TLS with" \
  grep -qx fleet-tls <<< "$out"
check "this workspace's list holds fleet-transport, which the Client's connections share" \
  grep -qx fleet-transport <<< "$out"
check "this workspace's list holds no fleet-server" test -z "$(grep -x fleet-server <<< "$out")"
outside=""
while IFS= read -r c; do [[ -d "$ROOT/crates/$c" ]] || outside+=" $c"; done <<< "$out"
check "this workspace's list holds only crates under crates/" test -z "$outside"
[[ -z "$outside" ]] || echo "    outside crates/:$outside" >&2

# The check names the post-quantum feature of no crate: the products' development dependencies
# turn it on in fleet-pki and fleet-tls in every build of all targets (DEV-post-quantum-in-tls-pki
# §6).
check "the check names no crate's post-quantum feature" \
  test "$(grep -c '/post-quantum' "$CHECK")" -eq 0

summary "Client platform check self-test"
