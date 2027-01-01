#!/usr/bin/env bash
#
# Builds, tests and lints the Cargo workspace: the commands of README.md → "Build, Test & Run",
# with the lockfile held as it is (DEV-programs-run-on-tokio-axum §4). nuc gate runs it as
# the local gate, and the 'rust' job of .github/workflows/ci.yml runs it in CI, so the build
# and the tests are part of what a push and a merge wait for (AGENTS.md §5).
#
# The hivevm-opamp-connect crate is linted once per feature as well: inside the workspace Cargo
# builds it with every feature any crate asks for, so only a build of each feature on its own shows
# that it stands alone (DEV-communication-libraries-count-senders §2); hivevm-opamp has no feature,
# and
# the workspace's lint is its lint. So is hivevm-pki, with no feature, with `issue`, with
# `post-quantum`, with both, with `ending`, with `pkcs11` and with `pkcs12`, hivevm-tls, with no
# feature, with `client`, with `post-quantum` and with both, and hivevm-transport, with no feature,
# with `response`, with `client` and with `server` (DEV-communication-libraries-count-senders §2),
# and hivevm-archive, with no feature and with `pack`. hivevm-opamp-connect and hivevm-transport
# have no `post-quantum` feature (SEC-post-quantum-hybrid §2).
#
# The Client links no issuing code (DEV-libraries-packaged-before-published §7): the normal
# dependency
# graph of fleet-agent, read for that package alone with every feature of it on, must not turn on
# `issue` of hivevm-pki. A build of several packages unifies their features, and the Client's tests
# turn `issue` on, so only the graph of the one package shows what its release build links. Nor
# does it link a packer: the same graph must not turn on `pack` of hivevm-archive, which only the
# operator tool turns on (DEV-libraries-packaged-before-published §4), nor `pkcs11` of hivevm-pki
# and
# the `cryptoki` it brings, which only the Server and the operator tool turn on
# (DEV-libraries-packaged-before-published §7). The checks run in every scope.
#
# hivevm-opamp-connect links no certificate code (DEV-communication-libraries-count-senders §10,
# DEV-libraries-packaged-before-published §8): the normal dependency graph of hivevm-opamp-connect,
# read
# for that
# package alone with `client` and `server`, must not name hivevm-pki, which hivevm-tls names only
# behind its own `post-quantum`, a feature no crate of that graph turns on. The graph must name its
# root, or the check fails as one that cannot run. The check runs in every scope.
#
# A build of hivevm-transport without a feature has no dependency
# (DEV-communication-libraries-count-senders §11): the normal and build dependency graph of
# hivevm-transport alone, with its default features, none, must name hivevm-transport and nothing
# else. The graph is read on its own, so a failing 'cargo tree' fails the run, and a graph that does
# not name hivevm-transport fails as one that cannot run. The check runs in every scope.
#
# fleet-agent is linted without any wrapped Supervisor kind and with each one alone, and tested
# without any: the default build carries every kind, so only these show that a build leaving one
# out still compiles and refuses the kind as unknown (CLT-plugins-act-through-the-core §14). Where
# fleet-agent declares no kind, the build without any is the workspace pass's, so neither runs
# (DEV-local-gate-scopes-affected-crates §6).
#
# ML-DSA-65 and the ML-KEM-768 of the hybrid TLS key exchange are only in a build with the
# `post-quantum` feature, off by default (SEC-post-quantum-hybrid §29,
# SEC-post-quantum-hybrid §13). Only hivevm-pki and hivevm-tls carry that code, and the
# programs fleet-agent, fleet-server, fleet-server-ha and fleet-tools have a feature that only
# forwards to theirs (SEC-post-quantum-hybrid §1 to §3). So the dependency graph of the default
# build is held to name neither `ml-dsa` nor `libcrux-ml-kem`, and that of the build with the four
# programs' feature to name both. In the default graph hivevm-pki has no edge to `x509-cert`
# (SEC-post-quantum-hybrid §1): the `p12-keystore` of its `pkcs12` brings the same version, so the
# check reads the inverted tree of each `x509-cert` the graph names, not the name alone.
#
# The products' development dependencies turn on `post-quantum` of hivevm-pki and of hivevm-tls, so
# every test build of the workspace carries the feature, and the workspace is built, tested and
# linted once (SEC-post-quantum-hybrid §6). Where hivevm-pki is in scope, its tests and
# doctests run once more without the feature, with `issue`, and where hivevm-tls is, its own with
# `client`, so their default code is tested too. The plain build of the selection takes no
# development dependency, so it compiles each program in scope without `post-quantum`.
#
# The version a program states is stamped by hivevm-release's `build`, which reads the repository
# through git2, and only a build script's table turns it on (OPS-each-program-stamps-its-version
# §4). So the normal graph of the four programs, with their feature, is held to name no git2, and
# where hivevm-release is in scope its tests, doctests and lint run once more with `build`, which
# no run of the workspace turns on. The graph check runs in every scope.
#
# The fuzz targets of fuzz/ are a workspace of their own, so --workspace never compiles them. They
# are checked here on the stable toolchain, into the workspace's target directory, so a change to a
# function a target calls fails the required checks and not only the Fuzz workflow (specification
# Q-2, DEV-programs-run-on-tokio-axum §4). The check compiles libFuzzer's C++ sources, which needs a
# C++ compiler; the fuzzing itself needs nightly and runs in .github/workflows/fuzz.yml.
#
# The structural tests run first, so a change they refuse fails before the workspace's build. A
# structural test is a file of crates/*/tests/ whose first line begins `//! Structural:`. A test
# file there that names "CARGO_MANIFEST_DIR" reads the tree, so it carries that mark or a line
# `//! Not structural: <reason>`; one with neither fails the run before any build.
#
# With --changed, which nuc.toml passes, so nuc gate always does, the run covers the affected
# crates only (DEV-local-gate-scopes-affected-crates): the crates the branch
# changed, against the merge base with origin/main, else main, untracked files included, and every
# workspace crate that depends on one of them by a normal, build or development dependency,
# transitively, read from 'cargo tree'. A crate is changed by a path in its directory, or by a file
# outside it that one of its sources compiles in through include_str! or include_bytes!. The pass
# builds, tests and lints the affected crates. The lints of hivevm-opamp-connect per feature, the
# lints of fleet-agent per kind with its test without any, the lints of hivevm-pki, of hivevm-tls
# and of hivevm-transport per feature, the tests of hivevm-pki and of hivevm-tls without
# `post-quantum`, the check of each program without it, and the token tests of fleet-server and of
# fleet-tools run where that crate is affected. The fuzz targets are checked where fuzz/ changed or
# an affected crate is one fuzz/Cargo.toml depends on. The structural tests, the other tests that
# read the tree where their crate is not affected (the workspace pass runs them where it is), the
# refusal of an unmarked one, the dependency-graph checks of the post-quantum feature, the checks of
# the Client's link to issuing code, of hivevm-opamp-connect's link to hivevm-pki and of
# hivevm-transport's dependencies, and the format check run in every scope. A change to the root
# Cargo.toml, Cargo.lock, rust-toolchain.toml, a file under .cargo/, this script or a library it
# sources runs the whole workspace, as does a run on main or without a merge base. The first line
# names the affected crates, or why the run is whole. CI runs the script without --changed, so the
# whole workspace, on every pull request. scripts/lib/scope.sh reads the changed paths, the graph
# and the changed crates, as scripts/check-release-build.sh reads them.
#
# The tests run under cargo-nextest, without a retry, and their doctests under
# 'cargo test --doc'; .config/nextest.toml declares the serial group
# DEV-tests-nextest-sensor-chromium names, empty while no test needs it. The other runs of 'cargo
# test' stay as they are.
#
# Needs the Rust toolchain of rust-toolchain.toml, cargo-nextest at the version the Dev Container
# pins, and SoftHSM2 for the tests of the keys on a token; the Dev Container provides all three.
#
# Usage:
#     scripts/check-rust.sh [--root <dir>] [--changed]
# Exit code 0 when everything passes; the first failing command ends the run.
# It exits 2 on an argument it does not read or a root that is no directory.

# The checks job of checks.yml runs the gate with FLEET_GATE_SKIPS_PRODUCT set, and a job of its
# own runs this check (OPS-product-checks-in-ci-workflow §2).
if [[ -n "${FLEET_GATE_SKIPS_PRODUCT:-}" ]]; then
  echo "skipped — a job of its own runs it in CI"
  exit 0
fi

set -euo pipefail

# shellcheck source-path=SCRIPTDIR source=lib/root.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/root.sh"
# shellcheck source-path=SCRIPTDIR source=lib/build.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/build.sh"
# shellcheck source-path=SCRIPTDIR source=lib/git.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/git.sh"
# shellcheck source-path=SCRIPTDIR source=lib/scope.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/scope.sh"
# The libraries this script sources, by the directives above each 'source': a change to one runs
# the whole workspace in changed mode. Read before enter_root changes the directory.
mapfile -t own_inputs < <(scope_own_inputs "${BASH_SOURCE[0]}")
usage="scripts/check-rust.sh [--root <dir>] [--changed]"
enter_root "${BASH_SOURCE[0]}" "$usage" "$@"
changed_mode=0
if [[ "${ARGS[0]-}" == --changed ]]; then
  changed_mode=1
  ARGS=("${ARGS[@]:1}")
fi
rest_args "${BASH_SOURCE[0]}" "$usage" 0 ${ARGS[@]+"${ARGS[@]}"}

command -v cargo >/dev/null || { echo "cargo is required (rust-toolchain.toml names the toolchain)" >&2; exit 1; }
# The workspace's tests run under cargo-nextest, with no fallback to 'cargo test'
# (DEV-tests-nextest-sensor-chromium §6). The version is the one the Dev Container and the 'rust'
# job pin.
if ! cargo nextest --version >/dev/null 2>&1; then
  echo "cargo-nextest is required (DEV-tests-nextest-sensor-chromium):" \
    "cargo install --locked cargo-nextest@0.9.152" >&2
  exit 1
fi

scope_members
members=("${MEMBERS[@]}")

# The scope of a run in changed mode. WHOLE says why a run covers the whole workspace; empty, the
# run covers the crates of AFFECTED, in the order of the members.
WHOLE="" AFFECTED=() CHANGED=()
fuzz_changed=0
if ((changed_mode)); then
  scope_paths "${own_inputs[@]}"
  for path in ${CHANGED[@]+"${CHANGED[@]}"}; do
    if [[ "$path" == fuzz/* ]]; then fuzz_changed=1; fi
  done
fi
if ((changed_mode)) && [[ -z "$WHOLE" ]]; then
  # The graph by every kind of dependency: a test of a crate runs the crates it develops against.
  scope_graph normal,build,dev
  scope_changed_crates
  declare -A affected=()
  for crate in "${!CHANGED_CRATE[@]}"; do affected[$crate]=1; done
  # The crates that depend on an affected one, until none is added.
  grown=1
  while ((grown)); do
    grown=0
    for crate in "${!DEPS_OF[@]}"; do
      [[ -v "affected[$crate]" ]] && continue
      for dep in ${DEPS_OF[$crate]}; do
        if [[ -v "affected[$dep]" ]]; then affected[$crate]=1; grown=1; break; fi
      done
    done
  done
  for member in "${members[@]}"; do
    if [[ -v "affected[${NAME_OF[$member]}]" ]]; then AFFECTED+=("${NAME_OF[$member]}"); fi
  done
  if ((${#AFFECTED[@]} == ${#members[@]})); then
    WHOLE="every crate is affected"
    AFFECTED=()
  fi
fi
if ((changed_mode)) && [[ -n "$WHOLE" ]]; then
  echo "check-rust: the whole workspace, as $WHOLE."
elif ((changed_mode)); then
  echo "check-rust: affected crates: ${AFFECTED[*]:-none}; CI runs the whole workspace."
fi
scoped=0
if ((changed_mode)) && [[ -z "$WHOLE" ]]; then scoped=1; fi
# in_scope <crate> — whether the run covers the crate: the whole workspace, or an affected crate.
in_scope() { ((!scoped)) || [[ " ${AFFECTED[*]-} " == *" $1 "* ]]; }
enter_build beside

# The tests of the keys on a PKCS#11 token run against SoftHSM2 where it is installed, each test
# process with a token directory of its own in a temporary directory; a CI run without it fails,
# and so does a run that names a module and still skips one of them.
# shellcheck source-path=SCRIPTDIR source=lib/softhsm.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/softhsm.sh"
softhsm_env
# The tests on a store that skip record themselves, and the run prints how many did.
# shellcheck source-path=SCRIPTDIR source=lib/store-skips.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib/store-skips.sh"
store_skips_file
log="$(mktemp)"
trap 'rm -rf "$log" "$FLEET_TEST_SKIPPED" ${SOFTHSM_DIR:+"$SOFTHSM_DIR"}' EXIT

# The structural tests, one run each, so the first refusal ends the run after the build of its
# crate. The crates come in the order of the workspace's members, which lists a crate after those
# it depends on. Each run resolves features for the whole workspace, as the build below does, so
# the two share every artifact. The workspace's tests below run them again, in a few seconds.
# A test that reads the tree through "CARGO_MANIFEST_DIR" and carries neither the mark nor the
# reason it is left out is named, so a structural test cannot miss the early run unseen.
structural=() readers=() unmarked=()
for member in "${members[@]}"; do
  for file in "$member"/tests/*.rs; do
    [[ -f "$file" ]] || continue
    first=""
    IFS= read -r first < "$file" || true
    if [[ "$first" == "//! Structural:"* ]]; then
      structural+=("$file")
    elif grep -qF '"CARGO_MANIFEST_DIR"' "$file"; then
      if grep -qE '^//! Not structural:[[:space:]]*[^[:space:]]' "$file"; then
        readers+=("$file")
      else
        unmarked+=("$file")
      fi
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
# The tests on the stores run in scripts/check-store.sh, which runs those of fleet-server-ha,
# where each of them stands, and the G-20 tests in scripts/check-g20.sh. Run here as well,
# they would run twice, and two test processes on one database open twice the schemas each caps
# itself at. So the workspace's tests run without the variables that name a store or the G-20
# stack, and their tests on them skip. A store's variables are dropped by their prefix, so one
# added later is dropped too.
unnamed=(-u FLEET_G20_STACK)
for name in "${!FLEET_TEST_POSTGRES_@}" "${!FLEET_TEST_S3_@}"; do unnamed+=(-u "$name"); done
# In a scope, the other tests that read the tree run too, one run each with the workspace's
# features as the structural ones: a change outside every crate may break them. One whose crate is
# affected runs in the test run of the workspace pass below, so not here as well
# (DEV-local-gate-scopes-affected-crates §7).
if ((scoped)); then
  for file in ${readers[@]+"${readers[@]}"}; do
    in_scope "${NAME_OF[${file%/tests/*}]}" && continue
    env "${unnamed[@]}" cargo test --workspace --locked --test "$(basename "$file" .rs)"
  done
fi
# The crates of the workspace pass: the workspace, or in a scope the affected crates, which may be
# none.
sel=(--workspace)
if ((scoped)); then
  sel=()
  for c in ${AFFECTED[@]+"${AFFECTED[@]}"}; do sel+=(-p "$c"); done
fi
# The programs, whose `post-quantum` feature forwards to hivevm-pki and hivevm-tls alone
# (SEC-post-quantum-hybrid §3): the graph with their feature is the release's.
programs=(fleet-agent fleet-server fleet-server-ha fleet-tools)
graph_features="$(printf '%s/post-quantum,' "${programs[@]}")"
graph_features="${graph_features%,}"
if ((${#sel[@]})); then cargo build "${sel[@]}" --locked; fi
# What every target of the workspace links, build scripts included, development dependencies not,
# each line a package's name and version. Read whole, not piped into 'grep -q': under pipefail a
# match that ends grep early can fail the pipe and read as no match.
linked() {
  cargo tree --workspace --locked -e normal,build --target all --prefix none "$@" \
    | awk '{ print $1, $2 }'
}
default_graph="$(linked)"
pq_graph="$(linked --features "$graph_features")"
for pq in "ml-dsa SEC-post-quantum-hybrid §29" \
  "libcrux-ml-kem SEC-post-quantum-hybrid §13"; do
  read -r crate clause <<< "$pq"
  if grep -q "^$crate " <<< "$default_graph"; then
    echo "the default build links $crate: it is only for the post-quantum feature" \
      "($clause); 'cargo tree -e normal -i $crate' shows the path" >&2
    exit 1
  fi
  # A graph that names no crate at all is no resolve, as a stub cargo gives in the self-test.
  if [[ -n "$pq_graph" ]] && ! grep -q "^$crate " <<< "$pq_graph"; then
    echo "the build with the post-quantum feature does not link $crate ($clause)" >&2
    exit 1
  fi
done
# hivevm-pki brings x509-cert only with `post-quantum` (SEC-post-quantum-hybrid §1). The same
# version reaches the default graph through the p12-keystore of its `pkcs12`, so for each
# x509-cert that graph names, the crates that depend on it directly are read, and hivevm-pki must
# not be one. Each is read on its own, so a failing 'cargo tree' fails the run instead of reading as
# no hivevm-pki.
while read -r version; do
  [[ -n "$version" ]] || continue
  spec="x509-cert@${version#v}"
  if ! dependents="$(cargo tree --workspace --locked -e normal,build --target all -i "$spec" \
    --depth 1 --prefix none --format '{p}')"; then
    echo "'cargo tree -i $spec' failed, so the check that hivevm-pki links x509-cert only with" \
      "post-quantum (SEC-post-quantum-hybrid §1) cannot run" >&2
    exit 1
  fi
  # A tree that does not name its root is no inverted tree of x509-cert, and proves nothing.
  if ! awk -v v="$version" '$1 == "x509-cert" && $2 == v { found = 1 } END { exit !found }' \
    <<< "$dependents"; then
    echo "'cargo tree -i $spec' printed no tree of x509-cert, so the check that hivevm-pki links" \
      "x509-cert only with post-quantum (SEC-post-quantum-hybrid §1) cannot run" >&2
    exit 1
  fi
  if grep -qE '^hivevm-pki ' <<< "$dependents"; then
    echo "the default build links x509-cert through hivevm-pki, which takes it only with" \
      "post-quantum (SEC-post-quantum-hybrid §1); 'cargo tree -e normal,features -i $spec'" \
      "shows the path" >&2
    exit 1
  fi
done < <(awk '$1 == "x509-cert" { print $2 }' <<< "$default_graph" | sort -u)
# The Client's normal graph, each line a package and the features Cargo resolved for it there.
# Read on its own, so a failing 'cargo tree' fails the run instead of reading as no hivevm-pki.
if ! client_graph="$(cargo tree -p fleet-agent --locked -e normal --target all --all-features \
  --prefix none --format '{p} [{f}]')"; then
  echo "'cargo tree -p fleet-agent' failed, so the check that the Client links no issuing code" \
    "(DEV-libraries-packaged-before-published §7) cannot run" >&2
  exit 1
fi
# A graph that does not name its root is no graph of the Client, and proves nothing.
if ! grep -qE '^fleet-agent ' <<< "$client_graph"; then
  echo "'cargo tree -p fleet-agent' printed no graph of fleet-agent, so the check that the Client" \
    "links no issuing code (DEV-libraries-packaged-before-published §7) cannot run" >&2
  exit 1
fi
client_pki="$(grep -E '^hivevm-pki ' <<< "$client_graph" || true)"
if grep -qE '\[([^]]*,)?issue(,[^]]*)?\]' <<< "$client_pki"; then
  echo "the Client links issuing code: the normal dependency graph of fleet-agent turns on" \
    "'issue' of hivevm-pki, which only its tests may (DEV-libraries-packaged-before-published §7);" \
    "'cargo tree -p fleet-agent -e normal,features -i hivevm-pki' shows the path" >&2
  exit 1
fi
client_archive="$(grep -E '^hivevm-archive ' <<< "$client_graph" || true)"
if grep -qE '\[([^]]*,)?pack(,[^]]*)?\]' <<< "$client_archive"; then
  echo "the Client links a packer: the normal dependency graph of fleet-agent turns on 'pack' of" \
    "hivevm-archive, which only the operator tool may (DEV-libraries-packaged-before-published §4);" \
    "'cargo tree -p fleet-agent -e normal,features -i hivevm-archive' shows the path" >&2
  exit 1
fi
if grep -qE '\[([^]]*,)?pkcs11(,[^]]*)?\]' <<< "$client_pki" ||
  grep -qE '^cryptoki ' <<< "$client_graph"; then
  echo "the Client links a PKCS#11 module loader: the normal dependency graph of fleet-agent" \
    "turns on 'pkcs11' of hivevm-pki or names cryptoki, which only the Server and the operator" \
    "tool may (DEV-libraries-packaged-before-published §7);" \
    "'cargo tree -p fleet-agent -e normal,features -i cryptoki' shows the path" >&2
  exit 1
fi
# The Client reads no proxy setting of the platform: reqwest's 'system-proxy', and the
# 'client-proxy-system' of hyper-util it turns on, stay off
# (CLT-proxy-tunnel-in-fleet-transport §8).
if ! grep -qE '^reqwest ' <<< "$client_graph"; then
  echo "'cargo tree -p fleet-agent' printed no reqwest, so the check that the Client reads no" \
    "proxy setting of the platform (CLT-proxy-tunnel-in-fleet-transport §8) cannot run" >&2
  exit 1
fi
client_http="$(grep -E '^(reqwest|hyper-util) ' <<< "$client_graph" || true)"
proxy_on="$(grep -E '\[([^]]*,)?(system-proxy|client-proxy-system)(,[^]]*)?\]' <<< "$client_http" || true)"
if [[ -n "$proxy_on" ]]; then
  echo "the Client reads the platform's proxy settings: the normal dependency graph of" \
    "fleet-agent turns on 'system-proxy' of reqwest or 'client-proxy-system' of hyper-util" \
    "(CLT-proxy-tunnel-in-fleet-transport §8), in: $(tr '\n' ';' <<< "$proxy_on" | sed 's/;$//;s/;/; /g');" \
    "'cargo tree -p fleet-agent -e normal,features -i reqwest' shows the path" >&2
  exit 1
fi
# hivevm-opamp-connect's normal graph with both sides, each line a package.
# Read on its own, so a failing 'cargo tree' fails the run instead of reading as no hivevm-pki.
if ! opamp_graph="$(cargo tree -p hivevm-opamp-connect --locked -e normal --target all --no-default-features \
  --features client,server --prefix none --format '{p}')"; then
  echo "'cargo tree -p hivevm-opamp-connect' failed, so the check that hivevm-opamp-connect links no hivevm-pki" \
    "(DEV-communication-libraries-count-senders §10) cannot run" >&2
  exit 1
fi
# A graph that names neither hivevm-opamp-connect nor its hivevm-tls is no graph of
# hivevm-opamp-connect, and proves nothing.
if ! grep -qE '^hivevm-opamp-connect ' <<< "$opamp_graph" || ! grep -qE '^hivevm-tls ' <<< "$opamp_graph"; then
  echo "'cargo tree -p hivevm-opamp-connect' printed no graph that names hivevm-opamp-connect and hivevm-tls, so" \
    "the check that hivevm-opamp-connect links no hivevm-pki (DEV-communication-libraries-count-senders §10)" \
    "cannot run" >&2
  exit 1
fi
if grep -qE '^hivevm-pki ' <<< "$opamp_graph"; then
  echo "hivevm-opamp-connect links hivevm-pki: the normal dependency graph of hivevm-opamp-connect with client" \
    "and server names it, which hivevm-tls takes only behind its own post-quantum" \
    "(DEV-communication-libraries-count-senders §10, DEV-libraries-packaged-before-published §8); 'cargo tree -p hivevm-opamp-connect" \
    "-e normal,features --no-default-features --features client,server -i hivevm-pki' shows the" \
    "path" >&2
  exit 1
fi
# hivevm-transport's graph without a feature, each line a package. Read on its own, so a failing
# 'cargo tree' fails the run instead of reading as a graph without a dependency.
if ! transport_graph="$(cargo tree -p hivevm-transport --locked -e normal,build --target all \
  --prefix none --format '{p}')"; then
  echo "'cargo tree -p hivevm-transport' failed, so the check that a build of hivevm-transport" \
    "without a feature has no dependency (DEV-communication-libraries-count-senders §11) cannot run" >&2
  exit 1
fi
# A graph that does not name its root is no graph of hivevm-transport, and proves nothing.
if ! grep -qE '^hivevm-transport ' <<< "$transport_graph"; then
  echo "'cargo tree -p hivevm-transport' printed no graph of hivevm-transport, so the check that a" \
    "build of it without a feature has no dependency (DEV-communication-libraries-count-senders §11)" \
    "cannot run" >&2
  exit 1
fi
transport_deps="$(grep -vE '^hivevm-transport ' <<< "$transport_graph" || true)"
if [[ -n "$transport_deps" ]]; then
  echo "a build of hivevm-transport without a feature has a dependency, which" \
    "DEV-communication-libraries-count-senders §11 forbids: $(tr '\n' ' ' <<< "$transport_deps");" \
    "'cargo tree -p hivevm-transport -e normal,build,features' shows why" >&2
  exit 1
fi
# The programs' normal graph with the release's feature, each line a package. Read on its own, so a
# failing 'cargo tree' fails the run instead of reading as no git2.
program_selection=()
for program in "${programs[@]}"; do program_selection+=(-p "$program"); done
if ! programs_graph="$(cargo tree "${program_selection[@]}" --locked -e normal --target all \
  --features "$graph_features" --prefix none --format '{p}')"; then
  echo "'cargo tree' of the programs failed, so the check that no program links git2" \
    "(OPS-each-program-stamps-its-version §4) cannot run" >&2
  exit 1
fi
# A graph that does not name each program is no graph of the programs, and proves nothing.
for program in "${programs[@]}"; do
  if ! grep -qE "^$program " <<< "$programs_graph"; then
    echo "'cargo tree' of the programs printed no graph of $program, so the check that no program" \
      "links git2 (OPS-each-program-stamps-its-version §4) cannot run" >&2
    exit 1
  fi
done
if grep -qE '^git2 ' <<< "$programs_graph"; then
  echo "a program links git2, which only a build script may, through hivevm-release's 'build'" \
    "(OPS-each-program-stamps-its-version §4); 'cargo tree -e normal -i git2' shows the path" >&2
  exit 1
fi
# The tests run under cargo-nextest, a process per test, without a retry, and the
# doctests, which it does not run, under 'cargo test --doc' on the same selection
# (DEV-tests-nextest-sensor-chromium §1 to §3). .config/nextest.toml declares the serial group of
# §4, empty while no test needs it. 'cargo test --doc' refuses a selection without a library, such
# as fleet-tools alone, which has no doctest to run.
# with_library <cargo selection...> — whether the selection names a crate with a library target.
with_library() {
  local arg member
  for arg in "$@"; do
    [[ "$arg" == --workspace ]] && return 0
    for member in "${members[@]}"; do
      # The package's name is the manifest's first 'name', that of [package].
      if [[ "$(sed -n 's/^name *= *"\(.*\)"/\1/p' "$member/Cargo.toml" | head -n 1)" == "$arg" ]] \
        && { [[ -f "$member/src/lib.rs" ]] || grep -qx '\[lib\]' "$member/Cargo.toml"; }; then
        return 0
      fi
    done
  done
  return 1
}
if ((${#sel[@]})); then
  env "${unnamed[@]}" cargo nextest run "${sel[@]}" --locked --retries 0
  store_skips_count "$FLEET_TEST_SKIPPED"
  if with_library "${sel[@]}"; then env "${unnamed[@]}" cargo test "${sel[@]}" --locked --doc; fi
fi
# hivevm-pki and hivevm-tls without `post-quantum`, which the products' development dependencies
# turn on in every test build of the workspace: each package alone, so nothing unifies the feature
# on (SEC-post-quantum-hybrid §6).
if in_scope hivevm-pki; then
  env "${unnamed[@]}" cargo nextest run -p hivevm-pki --locked --no-default-features \
    --features ending,issue,pkcs11,pkcs12 --retries 0
  env "${unnamed[@]}" cargo test -p hivevm-pki --locked --no-default-features \
    --features ending,issue,pkcs11,pkcs12 --doc
fi
if in_scope hivevm-tls; then
  env "${unnamed[@]}" cargo nextest run -p hivevm-tls --locked --no-default-features --features client \
    --retries 0
  env "${unnamed[@]}" cargo test -p hivevm-tls --locked --no-default-features --features client --doc
fi
# hivevm-release with `build`, which only a build script's table turns on
# (OPS-each-program-stamps-its-version, Enforcement).
if in_scope hivevm-release; then
  env "${unnamed[@]}" cargo nextest run -p hivevm-release --locked --features build --retries 0
  env "${unnamed[@]}" cargo test -p hivevm-release --locked --features build --doc
fi
# The test harness keeps a passing test's output to itself, so the tests of the keys on a token
# run again with theirs shown, for the skip they would say aloud.
if [[ -n "${FLEET_TEST_PKCS11_MODULE:-}" ]]; then
  if in_scope fleet-server; then
    cargo test -p fleet-server --test pkcs11 --locked -- --nocapture 2>&1 | tee "$log"
  fi
  if in_scope fleet-tools; then
    cargo test -p fleet-tools --locked -- --nocapture token 2>&1 | tee -a "$log"
  fi
  if softhsm_skipped "$log"; then
    exit 1
  fi
fi
cargo fmt --all --check
if ((${#sel[@]})); then cargo clippy "${sel[@]}" --all-targets --locked -- -D warnings; fi
if in_scope hivevm-opamp-connect; then
  for feature in "" client server; do
    cargo clippy -p hivevm-opamp-connect --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope hivevm-pki; then
  for feature in "" ending issue post-quantum issue,post-quantum pkcs11 pkcs12; do
    cargo clippy -p hivevm-pki --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope hivevm-tls; then
  for feature in "" client post-quantum client,post-quantum; do
    cargo clippy -p hivevm-tls --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope hivevm-release; then
  cargo clippy -p hivevm-release --all-targets --locked --features build -- -D warnings
fi
if in_scope hivevm-archive; then
  for feature in "" pack; do
    cargo clippy -p hivevm-archive --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
if in_scope hivevm-transport; then
  for feature in "" response client server; do
    cargo clippy -p hivevm-transport --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
fi
# The wrapped kinds are the features of fleet-agent's [features] table other than `default` and
# `post-quantum`, read from there so that a kind adds its feature and nothing here.
mapfile -t kinds < <(sed -n '/^\[features\]/,/^\[/{/^[a-z0-9_-]* *=/p;}' crates/fleet-agent/Cargo.toml \
  | cut -d= -f1 | tr -d ' ' | grep -vx -e default -e post-quantum || true)
# Without a kind, the build without any is the workspace pass's, which lints and tests it already
# (DEV-local-gate-scopes-affected-crates §6).
if in_scope fleet-agent && ((${#kinds[@]})); then
  for feature in "" "${kinds[@]}"; do
    cargo clippy -p fleet-agent --all-targets --locked --no-default-features --features "$feature" -- -D warnings
  done
  cargo test -p fleet-agent --locked --no-default-features
fi
# In a scope, the fuzz targets are checked when a path under fuzz/ changed or an affected crate is
# one that fuzz/Cargo.toml depends on by its path.
fuzz=1
if ((scoped)); then
  fuzz="$fuzz_changed"
  while read -r dir; do
    if [[ -n "${NAME_OF[$dir]-}" ]] && in_scope "${NAME_OF[$dir]}"; then fuzz=1; fi
  done < <(sed -n 's|^[A-Za-z0-9_-]* *= *{.*path *= *"\.\./\([^"]*\)".*|\1|p' fuzz/Cargo.toml 2>/dev/null)
fi
if ((fuzz)); then
  cargo check --manifest-path fuzz/Cargo.toml --locked --target-dir "${CARGO_TARGET_DIR:-target}"
fi
