#!/usr/bin/env bash
#
# Builds, tests and lints the Cargo workspace: the commands of README.md → "Build, Test & Run",
# with the lockfile held as it is (DEV-six-crates-tokio-axum-socket2 §15). scripts/check-all.sh runs it as the local
# gate, and the 'rust' job of .github/workflows/checks.yml runs it in CI, so the build and the
# tests are part of what a push and a merge wait for (AGENTS.md §5).
#
# The opamp crate is linted once per feature as well: inside the workspace Cargo builds it with
# every feature any crate asks for, so only a build of each feature on its own shows that it
# stands alone (DEV-six-crates-tokio-axum-socket2).
#
# fleet-agent is linted without any wrapped Supervisor kind and with each one alone, and tested
# without any: the default build carries every kind, so only these show that a build leaving one
# out still compiles and refuses the kind as unknown (CLT-plugins-act-through-the-core §14).
#
# ML-DSA-65 and the ML-KEM-768 of the hybrid TLS key exchange are only in a build with the
# `post-quantum` feature, off by default (PKG-signatures-hybrid-ml-dsa §14,
# SEC-key-exchange-hybrid-ml-kem §7). So the dependency graph of the default build is held to name
# neither `ml-dsa` nor `libcrux-ml-kem`, and that of the build with the feature to name both; and
# the workspace is built, tested and linted both ways: once as it stands, and once with the feature
# of each crate that has it.
#
# The fuzz targets of fuzz/ are a workspace of their own, so --workspace never compiles them. They
# are checked here on the stable toolchain, into the workspace's target directory, so a change to a
# function a target calls fails the required checks and not only the Fuzz workflow (specification
# Q-2, DEV-six-crates-tokio-axum-socket2 §15). The check compiles libFuzzer's C++ sources, which needs a C++ compiler;
# the fuzzing itself needs nightly and runs in .github/workflows/fuzz.yml.
#
# The structural tests run first, so a change they refuse fails before the workspace's build. A
# structural test is a file of crates/*/tests/ whose first line begins `//! Structural:`. A test
# file there that names "CARGO_MANIFEST_DIR" reads the tree, so it carries that mark or a line
# `//! Not structural: <reason>`; one with neither fails the run before any build.
#
# Needs the Rust toolchain of rust-toolchain.toml, and SoftHSM2 for the tests of the keys on a
# token; the Dev Container provides both.
#
# Usage:
#     scripts/check-rust.sh [--root <dir>]
# Exit code 0 when everything passes; the first failing command ends the run.
# It exits 2 on an argument it does not read or a root that is no directory.

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
usage="scripts/check-rust.sh [--root <dir>]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
rest_args "${BASH_SOURCE[0]}" "$usage" 0 "${ARGS[@]}"

command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }

# The tests of the keys on a PKCS#11 token run against SoftHSM2 where it is installed, a token
# directory of their own in a temporary directory; a CI run without it fails, and so does a run
# that names a module and still skips one of them.
# shellcheck source-path=SCRIPTDIR source=lib/softhsm.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/softhsm.sh"
softhsm_env
log="$(mktemp)"
trap 'rm -rf "$log" ${SOFTHSM_DIR:+"$SOFTHSM_DIR"}' EXIT

# The structural tests, one run each, so the first refusal ends the run after the build of its
# crate. The crates come in the order of the workspace's members, which lists a crate after those
# it depends on. Each run resolves features for the whole workspace, as the build below does, so
# the two share every artifact. The workspace's tests below run them again, in a few seconds.
mapfile -t members < <(sed -n 's/^members *= *\[\(.*\)\]/\1/p' Cargo.toml \
  | tr -d '" ' | tr ',' '\n')
(( ${#members[@]} )) || { echo "Cargo.toml names no workspace members on one line" >&2; exit 1; }
# A test that reads the tree through "CARGO_MANIFEST_DIR" and carries neither the mark nor the
# reason it is left out is named, so a structural test cannot miss the early run unseen.
structural=() unmarked=()
for member in "${members[@]}"; do
  for file in "$member"/tests/*.rs; do
    [[ -f "$file" ]] || continue
    first=""
    IFS= read -r first < "$file" || true
    if [[ "$first" == "//! Structural:"* ]]; then
      structural+=("$file")
    elif grep -qF '"CARGO_MANIFEST_DIR"' "$file" \
      && ! grep -qE '^//! Not structural:[[:space:]]*[^[:space:]]' "$file"; then
      unmarked+=("$file")
    fi
  done
done
if (( ${#unmarked[@]} )); then
  for file in "${unmarked[@]}"; do
    echo "$file reads the tree through CARGO_MANIFEST_DIR: its first line must begin" \
      "'//! Structural:', or a line '//! Not structural: <reason>' must say why not" >&2
  done
  exit 1
fi
for file in ${structural[@]+"${structural[@]}"}; do
  cargo test --workspace --locked --test "$(basename "$file" .rs)"
done
# The crates with the feature, and the feature of each, as Cargo takes them at the workspace root.
pq_crates=(opamp fleet-core fleet-agent fleet-server fleet-tools)
pq_features="$(printf '%s/post-quantum,' "${pq_crates[@]}")"
pq_features="${pq_features%,}"
pq_packs=()
for c in "${pq_crates[@]}"; do pq_packs+=(-p "$c"); done
cargo build --workspace --locked
# What every target of the workspace links, build scripts included, development dependencies not.
# Read whole, not piped into 'grep -q': under pipefail a match that ends grep early can fail the
# pipe and read as no match.
linked() {
  cargo tree --workspace --locked -e normal,build --target all --prefix none "$@" | awk '{ print $1 }'
}
default_graph="$(linked)"
pq_graph="$(linked --features "$pq_features")"
for pq in "ml-dsa PKG-signatures-hybrid-ml-dsa §14" \
  "libcrux-ml-kem SEC-key-exchange-hybrid-ml-kem §7"; do
  read -r crate clause <<< "$pq"
  if grep -qx "$crate" <<< "$default_graph"; then
    echo "the default build links $crate: it is only for the post-quantum feature" \
      "($clause); 'cargo tree -e normal -i $crate' shows the path" >&2
    exit 1
  fi
  # A graph that names no crate at all is no resolve, as a stub cargo gives in the self-test.
  if [[ -n "$pq_graph" ]] && ! grep -qx "$crate" <<< "$pq_graph"; then
    echo "the build with the post-quantum feature does not link $crate ($clause)" >&2
    exit 1
  fi
done
cargo build --workspace --locked --features "$pq_features"
# The tests on the stores run in scripts/check-store.sh, which runs the whole library and the
# integration tests that open them, and the G-20 tests in scripts/check-g20.sh. Run here as well,
# they would run twice, and two test processes on one database open twice the schemas each caps
# itself at. So the workspace's tests run without the variables that name a store or the G-20
# stack, and their tests on them skip. A store's variables are dropped by their prefix, so one
# added later is dropped too.
unnamed=(-u FLEET_G20_STACK)
for name in "${!FLEET_TEST_POSTGRES_@}" "${!FLEET_TEST_S3_@}"; do unnamed+=(-u "$name"); done
env "${unnamed[@]}" cargo test --workspace --locked
env "${unnamed[@]}" cargo test "${pq_packs[@]}" --locked --features "$pq_features"
# The test harness keeps a passing test's output to itself, so the tests of the keys on a token
# run again with theirs shown, for the skip they would say aloud.
if [[ -n "${FLEET_TEST_PKCS11_MODULE:-}" ]]; then
  cargo test -p fleet-server --test pkcs11 --locked -- --nocapture 2>&1 | tee "$log"
  cargo test -p fleet-tools --locked -- --nocapture token 2>&1 | tee -a "$log"
  if softhsm_skipped "$log"; then
    exit 1
  fi
fi
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --locked --features "$pq_features" -- -D warnings
for feature in "" client server post-quantum client,post-quantum server,post-quantum; do
  cargo clippy -p opamp --all-targets --locked --no-default-features --features "$feature" -- -D warnings
done
# The wrapped kinds are the features of fleet-agent's [features] table other than `default` and
# `post-quantum`, read from there so that a kind adds its feature and nothing here.
mapfile -t kinds < <(sed -n '/^\[features\]/,/^\[/{/^[a-z0-9_-]* *=/p;}' crates/fleet-agent/Cargo.toml \
  | cut -d= -f1 | tr -d ' ' | grep -vx -e default -e post-quantum || true)
for feature in "" "${kinds[@]}"; do
  cargo clippy -p fleet-agent --all-targets --locked --no-default-features --features "$feature" -- -D warnings
done
cargo test -p fleet-agent --locked --no-default-features
cargo check --manifest-path fuzz/Cargo.toml --locked --target-dir "${CARGO_TARGET_DIR:-target}"
